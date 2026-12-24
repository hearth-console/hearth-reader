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

use std::collections::{HashMap, VecDeque};
use std::io::{self, Seek, SeekFrom};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};
use ureq::http::Response;
use ureq::http::header::{AUTHORIZATION, WWW_AUTHENTICATE};
use ureq::{Agent, Body, ResponseExt};
use url::Url;

use super::{ANSWER_WITHIN, Account, Error, Found, Kind, Result, Site, agent, answered, bytes};
use crate::archive::Archive;
use crate::files;
use crate::naming::Name;
use crate::notes::Notes;
use crate::shelf::{
    self, Book, Cover, Details, Inside, Key, Library, Pages, Part, Progress, Series, Shelf, ShelfId,
};
use feed::{Entry, Feed, Search};

/// Where most servers have their catalogue.
const USUAL: &str = "opds";
/// How many books or series a row of the home screen shows at most.
const ROW: usize = 20;
/// How many of the series under way the home screen asks for.
const MOST_STARTED: usize = 10;
/// How many parts of a feed are read for one series: a feed could lead to
/// itself.
const MOST_PARTS: usize = 100;
/// How far below a feed its cover is looked for.
const DEEPEST_COVER: usize = 3;
/// Wider than any screen, in pixels.
const WIDEST: &str = "3840";
/// How many books are held in their files: that which is read, and that which is
/// copied.
const MOST_FILES: usize = 2;
/// The largest file of a book, in bytes.
const LARGEST_FILE: u64 = 4 << 30;
/// How long such a file may take.
const FILE_WITHIN: Duration = Duration::from_secs(60 * 60);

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

    fn ask(&self, url: &Url, within: Duration) -> Result<Response<Body>> {
        let request = self.agent.get(url.as_str());
        let request = request.config().timeout_global(Some(within)).build();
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
        bytes(self.ask(url, ANSWER_WITHIN)?)
    }

    fn feed(&self, url: &Url) -> Result<Feed> {
        Feed::read(&self.bytes(url)?, url).ok_or(Error::Unknown)
    }
}

fn places_to_look(address: &str) -> [String; 2] {
    [address.to_owned(), format!("{address}/{USUAL}")]
}

/// What is there if it is a catalogue, or may be one behind a password.
pub(super) fn answers(site: &Site) -> Result<Option<Found>> {
    let mut is_closed = false;
    for address in places_to_look(&site.address) {
        let request = site.agent.get(&address);
        let request = request.config().http_status_as_error(false).build();
        let answer = request.call()?;
        let end = answer.get_uri().to_string();
        // The password must not leave a safe address for one that is not.
        if site.address.starts_with("https:") && !end.starts_with("https:") {
            continue;
        }
        if answer.status() == 401 {
            let mut asked = answer.headers().get_all(WWW_AUTHENTICATE).iter();
            is_closed |= asked.any(|it| it.as_bytes().to_ascii_lowercase().starts_with(b"basic"));
        } else if answer.status().is_success()
            && let Ok(url) = Url::parse(&end)
            && Feed::read(&bytes(answer)?, &url).is_some()
        {
            return Ok(Some(Found {
                kind: Kind::Opds,
                address: end,
                is_open: true,
            }));
        }
    }
    Ok(is_closed.then(|| Found {
        kind: Kind::Opds,
        address: site.address.clone(),
        is_open: false,
    }))
}

/// Where the catalogue is, and what opens it.
pub(super) fn sign_in(address: &str, name: &str, password: &str) -> Result<(String, String)> {
    let key = if name.is_empty() {
        String::new()
    } else {
        STANDARD.encode(format!("{name}:{password}"))
    };
    for address in places_to_look(address) {
        let client = Client::new(&address, &key)?;
        match client.feed(&client.root) {
            Ok(_) => return Ok((address, key)),
            Err(Error::Unknown | Error::Failed(_)) => {}
            Err(error) => return Err(error),
        }
    }
    Err(Error::Unknown)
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
}

/// A book in its file, once it is there.
type File = Arc<Mutex<Option<Archive>>>;

pub struct Opds {
    client: Client,
    shelf: ShelfId,
    /// What tells the places of this reader from those of another.
    reader: String,
    places: Mutex<Notes<Place>>,
    /// The books that were seen, by their ids, and the series of each.
    seen: Mutex<HashMap<String, (String, Entry)>>,
    /// Where the later parts of a feed are.
    parts: Mutex<HashMap<(Url, usize), Url>>,
    /// The last that was opened comes last.
    files: Mutex<VecDeque<(String, File)>>,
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
            reader: format!("{} {}", account.address, account.name),
            places: Mutex::new(places),
            seen: Mutex::default(),
            parts: Mutex::default(),
            files: Mutex::default(),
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
        let mut feed = self.client.feed(url)?;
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
        let place = self.note(&entry).and_then(|it| lock(&self.places).of(&it));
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
            pages: stream.map_or(0, |stream| stream.count),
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
            authors: shelf::authors(entry.authors.iter().cloned()),
            summary: String::new(),
            flow: None,
            books: vec![self.book(&series, id.to_owned(), entry)],
            series,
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
            let mut kept = places.values().filter(|place| place.book == id);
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
        let file = {
            let mut files = lock(&self.files);
            let known = files.iter().position(|(book, _)| book == id);
            let opened = known.and_then(|index| files.remove(index));
            let opened = opened.unwrap_or_else(|| (id.to_owned(), File::default()));
            let file = Arc::clone(&opened.1);
            files.push_back(opened);
            if files.len() > MOST_FILES {
                files.pop_front();
            }
            file
        };
        // The others that ask for it wait until it is there.
        let mut file = lock(&file);
        if let Some(archive) = &mut *file {
            return act(archive);
        }
        act(file.insert(self.download(url)?))
    }

    fn download(&self, url: &Url) -> shelf::Result<Archive> {
        let directory = files::cache().ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        std::fs::create_dir_all(&directory)?;
        // It has no name, and goes away with the application.
        let mut file = tempfile::tempfile_in(directory)?;
        let mut answer = self.client.ask(url, FILE_WITHIN)?;
        let body = answer.body_mut().with_config().limit(LARGEST_FILE);
        io::copy(&mut body.reader(), &mut file)
            .map_err(|error| Error::from(ureq::Error::from(error)))?;
        file.seek(SeekFrom::Start(0))?;
        Archive::of(file)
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
    fn libraries(&self) -> shelf::Result<Vec<Library>> {
        let root = &self.client.root;
        let feed = self.whole(root)?;
        let mut libraries = Vec::new();
        if feed.entries.iter().any(Entry::is_book) {
            libraries.push(Library {
                id: Spot::feed(root).id(),
                name: feed.title,
            });
        }
        let feeds = feed.entries.into_iter().filter(|entry| !entry.is_book());
        libraries.extend(feeds.filter_map(|entry| {
            Some(Library {
                id: Spot::feed(&entry.feed?).id(),
                name: entry.title,
            })
        }));
        Ok(libraries)
    }

    fn started(&self) -> shelf::Result<Vec<Book>> {
        let mut places: Vec<Place> = {
            let places = lock(&self.places);
            let own = places.all().into_iter();
            let own = own.filter(|(note, _)| note.starts_with(&format!("{} ", self.reader)));
            let own = own.map(|(_, place)| place);
            own.filter(|place| place.progress != Progress::default())
                .collect()
        };
        places.sort_by_key(|place| std::cmp::Reverse(place.progress.at));
        let mut all: Vec<Details> = Vec::new();
        for place in places {
            if all.len() == MOST_STARTED {
                break;
            }
            if all.iter().any(|it| it.series.key.id == place.series) {
                continue;
            }
            all.push(match self.details(&place.series) {
                Err(error @ shelf::Error::Server(Error::Unreachable(_) | Error::Refused)) => {
                    return Err(error);
                }
                Ok(details) if details.books.iter().any(|it| it.key.id == place.book) => details,
                _ => self.alone(&place.book, place.entry),
            });
        }
        Ok(shelf::started(all))
    }

    fn latest(&self, library: Option<&str>) -> shelf::Result<Part> {
        let mut part = self.all(library, 0)?;
        part.more |= part.series.len() > ROW;
        part.series.truncate(ROW);
        Ok(part)
    }

    fn all(&self, library: Option<&str>, part: usize) -> shelf::Result<Part> {
        let feed = match library {
            Some(id) => Spot::of(id).ok_or(shelf::Error::Gone)?.feed,
            None => self.client.root.clone(),
        };
        let url = if part == 0 {
            feed.clone()
        } else {
            let known = lock(&self.parts).get(&(feed.clone(), part)).cloned();
            known.ok_or(shelf::Error::Gone)?
        };
        let listed = self.client.feed(&url)?;
        let more = listed.next.is_some();
        if let Some(next) = listed.next {
            lock(&self.parts).insert((feed, part + 1), next);
        }
        Ok(Part {
            series: self.series(&url, listed.entries),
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
        self.details(id).map(Inside::Books)
    }

    fn details(&self, id: &str) -> shelf::Result<Details> {
        let spot = Spot::of(id).ok_or(shelf::Error::Gone)?;
        if spot.entry.is_some() {
            return Ok(self.alone(id, self.find(id)?.1));
        }
        let feed = self.whole(&spot.feed)?;
        let authors = feed.authors();
        let series = Series {
            key: self.key(id.to_owned()),
            title: feed.title,
            unread: None,
        };
        let books = feed.entries.into_iter().filter(Entry::is_book);
        let books = books.map(|entry| {
            let spot = Spot {
                feed: spot.feed.clone(),
                entry: Some(entry.id.clone()),
            };
            self.book(&series, spot.id(), entry)
        });
        Ok(Details {
            books: books.collect(),
            series,
            authors,
            summary: String::new(),
            flow: None,
        })
    }

    fn pages(&self, book: &str) -> shelf::Result<Pages> {
        let (_, entry) = self.find(book)?;
        match (&entry.stream, &entry.file) {
            (Some(stream), _) => Ok(Pages {
                sizes: vec![None; stream.count],
                flow: None,
            }),
            (None, Some(url)) => self.with_file(book, url, Archive::describe),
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
        let place = Place {
            series,
            book: book.to_owned(),
            entry,
            progress,
        };
        Ok(lock(&self.places).keep(&note, place)?)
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
