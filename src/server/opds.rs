//! The catalogues that follow OPDS 1.2 (<https://specs.opds.io/opds-1.2>), page
//! by page where the server streams them
//! (<https://anansi-project.github.io/docs/opds-pse/intro>), or else from the
//! file of the book.
//!
//! A catalogue is a tree of feeds. Nothing tells what a feed holds before it is
//! read, nor what anything is called for good: an id holds the address of the
//! feed where a series or a book was found. A catalogue is never told where the
//! reader is, which is kept here.

mod feed;

use std::collections::{HashMap, HashSet};
use std::io::{self, Read};
use std::os::unix::fs::FileExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use ureq::http::Response;
use ureq::http::header::{
    AUTHORIZATION, CONTENT_RANGE, ETAG, HeaderName, IF_RANGE, LAST_MODIFIED, RANGE,
    WWW_AUTHENTICATE,
};
use ureq::{Agent, Body, ResponseExt};
use url::Url;

use super::{
    ANSWER_WITHIN, Account, Error, Found, Kind, LARGEST_ANSWER, MOST_REDIRECTS, Result, agent,
    answered, bytes,
};
use crate::archive::Archive;
use crate::files;
use crate::naming::Name;
use crate::notes::Notes;
use crate::shelf::{
    self, Book, Category, CategoryKind, Cover, Details, Inside, Key, Pages, Part, Progress, Series,
    Shelf, ShelfId,
};
use feed::{Entry, Feed, Search};

/// Where most servers have their catalogue.
const USUAL: &str = "opds";
/// How many books or series a row of the home screen shows at most.
const ROW: usize = 20;
/// With more entries, the first feed is a list to choose from, and not a row
/// for each.
const MOST_LIBRARIES: usize = 15;
/// How many series under way the home screen asks the server for.
const MOST_STARTED: usize = 10;
/// How many parts of a feed are read: one could lead to itself.
const MOST_PARTS: usize = 100;
/// In bytes: thousands of books.
const LARGEST_FEED: u64 = 8 << 20;
/// How far below a feed its cover is looked for.
const DEEPEST_COVER: usize = 3;
/// Wider than any screen, in pixels.
const WIDEST: &str = "3840";
/// The largest file of a book, in bytes.
const LARGEST_FILE: u64 = 4 << 30;
/// How much of a file is asked for at once, in bytes.
const PIECE: u64 = 1 << 20;
/// How long a file may take from a server that does not give it by pieces.
const FILE_WITHIN: Duration = Duration::from_hours(1);

/// Reads the feeds of a catalogue. Its calls block.
struct Client {
    agent: Agent,
    root: Url,
    /// The name and the password, as they are sent.
    key: Option<String>,
}

impl Client {
    fn new(address: &str, key: &str) -> Result<Self> {
        Ok(Self {
            agent: agent(0),
            root: Url::parse(address).map_err(|_| Error::Unknown)?,
            key: (!key.is_empty()).then(|| key.to_owned()),
        })
    }

    fn ask(
        &self,
        url: &Url,
        within: Duration,
        headers: &[(HeaderName, String)],
    ) -> Result<Response<Body>> {
        let request = self.agent.get(url.as_str());
        let mut request = request.config().timeout_global(Some(within)).build();
        for (name, value) in headers {
            request = request.header(name, value);
        }
        // A feed may lead to other servers, which are not told the password.
        let answer = match &self.key {
            Some(key) if url.origin() == self.root.origin() => {
                request.header(AUTHORIZATION, format!("Basic {key}")).call()
            }
            _ => request.call(),
        };
        answered(answer)
    }

    fn bytes(&self, url: &Url) -> Result<Vec<u8>> {
        bytes(self.ask(url, ANSWER_WITHIN, &[])?, LARGEST_ANSWER)
    }

    fn feed(&self, url: &Url) -> Result<Feed> {
        let answer = self.ask(url, ANSWER_WITHIN, &[])?;
        Feed::read(&bytes(answer, LARGEST_FEED)?, url).ok_or(Error::Unknown)
    }

    /// What comes after this part of a file; `None` when the server only gives the
    /// whole, or has another one now.
    fn piece(&self, url: &Url, part: &Partial) -> Result<Option<Piece>> {
        let range = format!("bytes={}-{}", part.there, part.there + PIECE - 1);
        let mut headers = vec![(RANGE, range)];
        headers.extend(part.version.clone().map(|version| (IF_RANGE, version)));
        let answer = match self.ask(url, ANSWER_WITHIN, &headers) {
            // There is nothing after the last piece.
            Err(Error::Failed(ureq::Error::StatusCode(416))) if part.there > 0 => {
                return Ok(Some(Piece::default()));
            }
            answer => answer?,
        };
        if answer.status() != 206 {
            return Ok(None);
        }
        let header = |name| Some(answer.headers().get(name)?.to_str().ok()?.to_owned());
        let range = header(CONTENT_RANGE);
        let length = range.and_then(|range| range.rsplit_once('/')?.1.parse().ok());
        // Only a strong one tells one file from another.
        let version = header(ETAG).filter(|tag| !tag.starts_with("W/"));
        Ok(Some(Piece {
            version: version.or_else(|| header(LAST_MODIFIED)),
            length,
            bytes: bytes(answer, PIECE)?,
        }))
    }
}

/// Some bytes of a file on a server.
#[derive(Default)]
struct Piece {
    bytes: Vec<u8>,
    /// That of the whole file.
    length: Option<u64>,
    /// What tells this file from the one that may take its place.
    version: Option<String>,
}

/// The start of a file, on this device.
struct Partial {
    /// It has no name, and goes away with the application.
    file: std::fs::File,
    directory: PathBuf,
    there: u64,
    version: Option<String>,
}

impl Partial {
    fn new() -> io::Result<Self> {
        let directory = files::cache().ok_or(io::ErrorKind::NotFound)?;
        std::fs::create_dir_all(&directory)?;
        Ok(Self {
            file: tempfile::tempfile_in(&directory)?,
            directory,
            there: 0,
            version: None,
        })
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        let there = self.there + bytes.len() as u64;
        if there > LARGEST_FILE {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.file.write_all_at(bytes, self.there)?;
        self.there = there;
        Ok(())
    }

    fn restart(&mut self) -> io::Result<()> {
        self.file.set_len(0)?;
        (self.there, self.version) = (0, None);
        Ok(())
    }
}

/// What an address leads to.
enum Way {
    Feed(String),
    /// It asks for a name and a password there.
    Closed(String),
}

/// Looks at the address that the reader typed, and where most servers have their
/// catalogue below it.
fn ways(typed: &str) -> impl Iterator<Item = Result<Way>> {
    let places = [typed.to_owned(), format!("{typed}/{USUAL}")];
    let is_safe = typed.starts_with("https:");
    places
        .into_iter()
        .filter_map(move |place| look(&place, is_safe).transpose())
}

/// Only leads to a safe address if it `is_safe` itself: a password could follow.
fn look(address: &str, is_safe: bool) -> Result<Option<Way>> {
    let request = agent(MOST_REDIRECTS).get(address);
    let request = request.config().http_status_as_error(false).build();
    let answer = request.call()?;
    let end = answer.get_uri().to_string();
    if is_safe && !end.starts_with("https:") {
        return Ok(None);
    }
    if answer.status() == 401 {
        let mut asked = answer.headers().get_all(WWW_AUTHENTICATE).iter();
        let is_basic = asked.any(|it| it.as_bytes().to_ascii_lowercase().starts_with(b"basic"));
        return Ok(is_basic.then_some(Way::Closed(end)));
    }
    if !answer.status().is_success() {
        return Ok(None);
    }
    let Ok(url) = Url::parse(&end) else {
        return Ok(None);
    };
    let feed = Feed::read(&bytes(answer, LARGEST_FEED)?, &url);
    Ok(feed.map(|_| Way::Feed(end)))
}

/// What is there if it is a catalogue, or may be one behind a password.
pub(super) fn answers(typed: &str) -> Result<Option<Found>> {
    let mut closed = None;
    for way in ways(typed) {
        match way? {
            Way::Feed(address) => {
                return Ok(Some(Found {
                    kind: Kind::Opds,
                    address,
                    is_open: true,
                }));
            }
            // Which one is the catalogue is only known with the password.
            Way::Closed(_) => {
                closed = Some(Found {
                    kind: Kind::Opds,
                    address: typed.to_owned(),
                    is_open: false,
                });
            }
        }
    }
    Ok(closed)
}

/// Where the catalogue is, and what opens it. The password only goes where it is
/// asked for, and not to what leads there.
pub(super) fn sign_in(found: &Found, name: &str, password: &str) -> Result<(String, String)> {
    if found.is_open {
        return Ok((found.address.clone(), String::new()));
    }
    let key = STANDARD.encode(format!("{name}:{password}"));
    let mut failure = Error::Unknown;
    for way in ways(&found.address) {
        let Way::Closed(address) = way? else {
            continue;
        };
        let client = Client::new(&address, &key)?;
        match client.feed(&client.root) {
            Ok(_) => return Ok((address, key)),
            Err(error @ Error::Refused) => failure = error,
            Err(Error::Unknown | Error::Failed(_)) => {}
            Err(error) => return Err(error),
        }
    }
    Err(failure)
}

/// Where a series or a book was found: a feed, or one of its entries.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Spot {
    feed: Url,
    entry: Option<String>,
}

impl Spot {
    fn feed(feed: &Url) -> Self {
        Self {
            feed: feed.clone(),
            entry: None,
        }
    }

    /// Only letters, digits, hyphens and underscores.
    fn id(&self) -> String {
        // An address has no space.
        let text = match &self.entry {
            Some(entry) => format!("{} {entry}", self.feed),
            None => self.feed.to_string(),
        };
        URL_SAFE_NO_PAD.encode(text)
    }

    fn of(id: &str) -> Option<Self> {
        let text = String::from_utf8(URL_SAFE_NO_PAD.decode(id).ok()?).ok()?;
        let (feed, entry) = match text.split_once(' ') {
            Some((feed, entry)) => (feed, Some(entry.to_owned())),
            None => (text.as_str(), None),
        };
        Some(Self {
            feed: Url::parse(feed).ok()?,
            entry,
        })
    }
}

/// Where the reader is in a book, and what it takes to find it again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Place {
    /// The ids of its series and its own, as they were when it was read.
    series: String,
    book: String,
    entry: Entry,
    progress: Progress,
    /// How many pages its file has.
    length: Option<usize>,
}

/// The file of a book, as far as it is there.
enum File {
    Part(Partial),
    Whole(Archive),
}

type Held = Arc<Mutex<Option<File>>>;

pub struct Opds {
    client: Client,
    shelf: ShelfId,
    /// What tells the places of this reader from those of another.
    reader: String,
    /// `None` once nobody reads from it.
    places: Mutex<Option<Notes<Place>>>,
    /// The books that were seen, by their ids, and the series of each.
    seen: Mutex<HashMap<String, (String, Entry)>>,
    /// How many pages the books have that were opened from their files.
    lengths: Mutex<HashMap<String, usize>>,
    /// Where the later parts of a feed are.
    parts: Mutex<HashMap<(Url, usize), Url>>,
    /// Those of the books that are held; `None` once nobody reads from it.
    files: Mutex<Option<HashMap<String, Held>>>,
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The address that a book keeps, whichever feed it is found in.
fn lasting(entry: &Entry) -> Option<String> {
    let stream = entry.stream.as_ref();
    let first = stream.and_then(|stream| stream.pages.fill(|_| "0".to_owned()));
    first.or_else(|| entry.file.clone()).map(String::from)
}

impl Opds {
    pub(super) fn new(account: &Account, shelf: ShelfId, places: Notes<Place>) -> Result<Self> {
        Ok(Self {
            client: Client::new(&account.address, &account.key)?,
            shelf,
            reader: account.reader(),
            places: Mutex::new(Some(places)),
            seen: Mutex::default(),
            lengths: Mutex::default(),
            parts: Mutex::default(),
            files: Mutex::new(Some(HashMap::new())),
        })
    }

    fn key(&self, id: String) -> Key {
        Key {
            shelf: self.shelf,
            id,
        }
    }

    /// What the place of the reader in a book is kept under.
    fn note(&self, entry: &Entry) -> Option<String> {
        Some(format!("{} {}", self.reader, lasting(entry)?))
    }

    /// The feed, with all its parts.
    fn whole(&self, url: &Url) -> Result<Feed> {
        self.complete(self.client.feed(url)?)
    }

    /// Adds its other parts to the first one.
    fn complete(&self, mut feed: Feed) -> Result<Feed> {
        for _ in 1..MOST_PARTS {
            let Some(next) = feed.next.take() else {
                break;
            };
            let part = self.client.feed(&next)?;
            feed.entries.extend(part.entries);
            feed.next = part.next;
        }
        Ok(feed)
    }

    /// What the entries of a feed that lists series are: a book among them is a
    /// series by itself.
    fn series(&self, feed: &Url, entries: Vec<Entry>) -> Vec<Series> {
        let entries = entries.into_iter().map(|entry| {
            let spot = match &entry.feed {
                Some(feed) if !entry.is_book() => Spot::feed(feed),
                _ => Spot {
                    feed: feed.clone(),
                    entry: Some(entry.id.clone()),
                },
            };
            let id = spot.id();
            let title = entry.title.clone();
            if entry.is_book() {
                lock(&self.seen).insert(id.clone(), (id.clone(), entry));
            }
            Series {
                key: self.key(id),
                title,
                unread: None,
            }
        });
        entries.collect()
    }

    /// A book of a series, where the reader left it.
    fn book(&self, series: &Series, id: String, entry: Entry) -> Book {
        let place = self.note(&entry);
        let place = place.and_then(|note| lock(&self.places).as_ref()?.of(&note));
        let known = lock(&self.lengths).get(&id).copied();
        let length = known.or_else(|| place.as_ref()?.length);
        let stream = entry.stream.as_ref();
        let told = stream.and_then(|stream| {
            let read = stream.last_read.filter(|read| *read > 0)?;
            Some(Progress {
                page: read.min(stream.count) - 1,
                finished: read >= stream.count,
                at: None,
            })
        });
        let progress = place.map(|place| place.progress).or(told);
        let book = Book {
            key: self.key(id.clone()),
            series: series.key.clone(),
            series_title: series.title.clone(),
            name: Name::read(&entry.title, &series.title),
            pages: stream.map_or(length.unwrap_or(0), |stream| stream.count),
            progress: progress.unwrap_or_default(),
        };
        lock(&self.seen).insert(id, (series.key.id.clone(), entry));
        book
    }

    /// A book that is not among others.
    fn alone(&self, id: &str, entry: Entry) -> Details {
        let series = Series {
            key: self.key(id.to_owned()),
            title: entry.title.clone(),
            unread: None,
        };
        Details {
            authors: shelf::once_each(entry.authors.iter().cloned()),
            genres: Vec::new(),
            summary: String::new(),
            flow: None,
            books: vec![self.book(&series, id.to_owned(), entry)],
            series,
        }
    }

    /// The books of a feed, as those of a series.
    fn describe(&self, id: &str, url: &Url, feed: Feed) -> Details {
        let authors = feed.authors();
        let series = Series {
            key: self.key(id.to_owned()),
            title: feed.title,
            unread: None,
        };
        let books = feed.entries.into_iter().filter(Entry::is_book);
        let books = books.map(|entry| {
            let spot = Spot {
                feed: url.clone(),
                entry: Some(entry.id.clone()),
            };
            self.book(&series, spot.id(), entry)
        });
        Details {
            books: books.collect(),
            series,
            authors,
            genres: Vec::new(),
            summary: String::new(),
            flow: None,
        }
    }

    /// The book that has this id, and the id of its series.
    fn find(&self, id: &str) -> shelf::Result<(String, Entry)> {
        if let Some(seen) = lock(&self.seen).get(id) {
            return Ok(seen.clone());
        }
        let spot = Spot::of(id).ok_or(shelf::Error::Gone)?;
        let feed = self.whole(&spot.feed)?;
        let mut entries = feed.entries.into_iter();
        let found = entries.find(|it| it.is_book() && spot.entry.as_ref() == Some(&it.id));
        // A feed of what is new does not hold it for long.
        let kept = || {
            let places = lock(&self.places);
            let mut kept = places.iter().flat_map(Notes::values);
            let mut kept = kept.by_ref().filter(|place| place.book == id);
            kept.next().map(|place| place.entry.clone())
        };
        let entry = found.or_else(kept).ok_or(shelf::Error::Gone)?;
        let found = (id.to_owned(), entry);
        lock(&self.seen).insert(id.to_owned(), found.clone());
        Ok(found)
    }

    /// Does something with a book that is only there as a file.
    fn with_file<T>(
        &self,
        id: &str,
        url: &Url,
        act: impl FnOnce(&mut Archive) -> shelf::Result<T>,
    ) -> shelf::Result<T> {
        let held = {
            let files = lock(&self.files);
            let held = files.as_ref().and_then(|files| files.get(id));
            Arc::clone(held.ok_or(shelf::Error::Unwanted)?)
        };
        // The others that ask for it wait until it is there.
        let mut file = lock(&held);
        if let Some(File::Whole(archive)) = &mut *file {
            return act(archive);
        }
        let mut part = match file.take() {
            Some(File::Part(part)) => part,
            _ => Partial::new()?,
        };
        if let Err(error) = self.download(&held, url, &mut part) {
            *file = Some(File::Part(part));
            return Err(error);
        }
        let mut archive = Archive::of(part.file)?;
        let done = act(&mut archive);
        *file = Some(File::Whole(archive));
        done
    }

    /// Fetches what is not there yet.
    fn download(&self, held: &Held, url: &Url, part: &mut Partial) -> shelf::Result<()> {
        while let Some(piece) = self.client.piece(url, part)? {
            self.make_sure_it_is_awaited(held)?;
            part.version = piece.version;
            if let Some(length) = piece.length {
                files::make_sure_of_room(&part.directory, length.saturating_sub(part.there))?;
            }
            part.write(&piece.bytes)?;
            if piece.bytes.is_empty() || piece.length.is_some_and(|it| part.there >= it) {
                return Ok(());
            }
        }
        part.restart()?;
        let mut answer = self.client.ask(url, FILE_WITHIN, &[])?;
        let length = answer.body().content_length().unwrap_or_default();
        files::make_sure_of_room(&part.directory, length)?;
        let body = answer.body_mut().with_config().limit(LARGEST_FILE);
        let mut body = body.reader();
        let mut some = vec![0; 1 << 16];
        loop {
            self.make_sure_it_is_awaited(held)?;
            let count = body.read(&mut some).map_err(ureq::Error::from);
            match count.map_err(Error::from)? {
                0 => return Ok(()),
                count => part.write(&some[..count])?,
            }
        }
    }

    /// Fails once nobody waits for this file any more.
    fn make_sure_it_is_awaited(&self, held: &Held) -> shelf::Result<()> {
        let files = lock(&self.files);
        let mut files = files.iter().flat_map(HashMap::values);
        let is_awaited = files.any(|file| Arc::ptr_eq(file, held));
        is_awaited.then_some(()).ok_or(shelf::Error::Unwanted)
    }

    /// The address of the cover of a feed: that of the first of its entries that
    /// has one, or leads to one.
    fn cover_below(&self, feed: &Url, depth: usize) -> Result<Option<Url>> {
        if depth == 0 {
            return Ok(None);
        }
        let entries = self.client.feed(feed)?.entries;
        if let Some(cover) = entries.iter().find_map(|entry| entry.cover.clone()) {
            return Ok(Some(cover));
        }
        match entries.iter().find_map(|entry| entry.feed.as_ref()) {
            Some(first) => self.cover_below(first, depth - 1),
            None => Ok(None),
        }
    }
}

impl Shelf for Opds {
    fn libraries(&self) -> shelf::Result<Vec<Category>> {
        let root = &self.client.root;
        let feed = self.whole(root)?;
        let is_list = feed.entries.len() > MOST_LIBRARIES;
        if is_list || feed.entries.iter().any(Entry::is_book) {
            return Ok(vec![Category {
                kind: CategoryKind::Library,
                id: Spot::feed(root).id(),
                name: feed.title,
            }]);
        }
        let mut libraries = Vec::new();
        libraries.extend(feed.entries.into_iter().filter_map(|entry| {
            Some(Category {
                kind: CategoryKind::Library,
                id: Spot::feed(&entry.feed?).id(),
                name: entry.title,
            })
        }));
        Ok(libraries)
    }

    fn started(&self) -> shelf::Result<Vec<Book>> {
        let mut places: Vec<Place> = {
            let places = lock(&self.places);
            let own = places.iter().flat_map(Notes::all);
            let own = own.filter(|(note, _)| note.starts_with(&format!("{} ", self.reader)));
            let own = own.map(|(_, place)| place);
            own.filter(|place| place.progress != Progress::default())
                .collect()
        };
        places.sort_by_key(|place| std::cmp::Reverse(place.progress.at));
        let mut all: Vec<Details> = Vec::new();
        let mut asked = HashSet::new();
        for place in places {
            // What is alone has nothing after it to go on with.
            if place.series == place.book {
                all.push(self.alone(&place.book, place.entry));
                continue;
            }
            if asked.contains(&place.series) || asked.len() == MOST_STARTED {
                continue;
            }
            asked.insert(place.series.clone());
            all.push(match self.details(&place.series) {
                Err(error) if error.is_passing(self) => return Err(error),
                Ok(details) if details.books.iter().any(|it| it.key.id == place.book) => details,
                _ => self.alone(&place.book, place.entry),
            });
        }
        Ok(shelf::started(all))
    }

    fn latest(&self, category: Option<&Category>) -> shelf::Result<Part> {
        let mut part = self.all(category, 0)?;
        part.more |= part.series.len() > ROW;
        part.series.truncate(ROW);
        Ok(part)
    }

    fn all(&self, category: Option<&Category>, part: usize) -> shelf::Result<Part> {
        let feed = match category {
            Some(it) => Spot::of(&it.id).ok_or(shelf::Error::Gone)?.feed,
            None => self.client.root.clone(),
        };
        let url = if part == 0 {
            feed.clone()
        } else {
            let known = lock(&self.parts).get(&(feed.clone(), part)).cloned();
            known.ok_or(shelf::Error::Gone)?
        };
        let listed = self.client.feed(&url)?;
        let next = listed.next.filter(|_| part + 1 < MOST_PARTS);
        let more = next.is_some();
        if let Some(next) = next {
            lock(&self.parts).insert((feed.clone(), part + 1), next);
        }
        Ok(Part {
            series: self.series(&feed, listed.entries),
            more,
        })
    }

    fn search(&self, words: &str) -> shelf::Result<Vec<Series>> {
        let template = match self.client.feed(&self.client.root)?.search {
            None => return Ok(Vec::new()),
            Some(Search::Here(template)) => Some(template),
            Some(Search::Told(url)) => feed::search(&self.client.bytes(&url)?, &url),
        };
        let words: String = url::form_urlencoded::byte_serialize(words.as_bytes()).collect();
        // A space is only a plus after the question mark.
        let words = words.replace('+', "%20");
        let url = template.and_then(|template| {
            template.fill(|name| match name {
                "searchTerms" => words.clone(),
                _ => String::new(),
            })
        });
        let url = url.ok_or(Error::Unknown)?;
        let found = self.client.feed(&url)?;
        Ok(self.series(&url, found.entries))
    }

    fn open(&self, id: &str) -> shelf::Result<Inside> {
        let spot = Spot::of(id).ok_or(shelf::Error::Gone)?;
        if spot.entry.is_some() {
            return Ok(Inside::Books(self.alone(id, self.find(id)?.1)));
        }
        let first = self.client.feed(&spot.feed)?;
        if first.entries.iter().any(|entry| !entry.is_book()) {
            return Ok(Inside::Series(first.title));
        }
        let whole = self.complete(first)?;
        Ok(Inside::Books(self.describe(id, &spot.feed, whole)))
    }

    fn details(&self, id: &str) -> shelf::Result<Details> {
        let spot = Spot::of(id).ok_or(shelf::Error::Gone)?;
        if spot.entry.is_some() {
            return Ok(self.alone(id, self.find(id)?.1));
        }
        let whole = self.whole(&spot.feed)?;
        Ok(self.describe(id, &spot.feed, whole))
    }

    fn pages(&self, book: &str) -> shelf::Result<Pages> {
        let (_, entry) = self.find(book)?;
        match (&entry.stream, &entry.file) {
            (Some(stream), _) => Ok(Pages {
                sizes: vec![None; stream.count],
                flow: None,
            }),
            (None, Some(url)) => {
                let pages = self.with_file(book, url, Archive::describe)?;
                lock(&self.lengths).insert(book.to_owned(), pages.sizes.len());
                Ok(pages)
            }
            (None, None) => Err(shelf::Error::Gone),
        }
    }

    fn page(&self, book: &str, index: usize) -> shelf::Result<Vec<u8>> {
        let (_, entry) = self.find(book)?;
        match (&entry.stream, &entry.file) {
            (Some(stream), _) => {
                let url = stream.pages.fill(|name| match name {
                    "pageNumber" => index.to_string(),
                    "maxWidth" => WIDEST.to_owned(),
                    _ => String::new(),
                });
                Ok(self.client.bytes(&url.ok_or(Error::Unknown)?)?)
            }
            (None, Some(url)) => self.with_file(book, url, |archive| archive.page(index)),
            (None, None) => Err(shelf::Error::Gone),
        }
    }

    fn cover(&self, of: &Cover) -> shelf::Result<Vec<u8>> {
        let (Cover::Series(id) | Cover::Book(id)) = of;
        let spot = Spot::of(id).ok_or(shelf::Error::Gone)?;
        let cover = match spot.entry {
            Some(_) => self.find(id)?.1.cover,
            None => self.cover_below(&spot.feed, DEEPEST_COVER)?,
        };
        Ok(self.client.bytes(&cover.ok_or(shelf::Error::Gone)?)?)
    }

    fn mark(&self, book: &str, progress: Progress) -> shelf::Result<()> {
        let (series, entry) = self.find(book)?;
        let note = self.note(&entry).ok_or(shelf::Error::Gone)?;
        let known = lock(&self.lengths).get(book).copied();
        let mut places = lock(&self.places);
        let places = places.as_mut().ok_or(shelf::Error::Unwanted)?;
        let place = Place {
            series,
            book: book.to_owned(),
            entry,
            progress,
            length: known.or_else(|| places.of(&note)?.length),
        };
        Ok(places.keep(&note, place)?)
    }

    fn hold(&self, book: &str) {
        if let Some(files) = &mut *lock(&self.files) {
            files.entry(book.to_owned()).or_default();
        }
    }

    fn close(&self, book: &str) {
        if let Some(files) = &mut *lock(&self.files) {
            files.remove(book);
        }
    }

    fn retire(&self) {
        *lock(&self.files) = None;
        *lock(&self.places) = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_tells_where_a_book_is() -> std::result::Result<(), url::ParseError> {
        for entry in [None, Some("urn: a book".to_owned())] {
            let feed = Url::parse("https://comics.home/opds?page=1&key=a b")?;
            let spot = Spot { feed, entry };
            assert_eq!(Spot::of(&spot.id()), Some(spot));
        }
        assert_eq!(Spot::of("0SMP2XFFJWDDA"), None);
        Ok(())
    }
}
