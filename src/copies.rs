//! The books of a server that are kept on this device, to be read without it.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::files;
use crate::naming::{self, Name};
use crate::notes::Notes;
use crate::shelf::{
    self, Book, Cover, Details, Error, Flow, Key, Pages, Progress, Result, Series, ShelfId, Size,
};

const NOTES: &str = "series.json";
const COVER: &str = "cover";

/// How far a book is copied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Copy {
    /// It will be, once the server answers or the others are there.
    Waiting,
    /// So many of its pages are there, and how many it has.
    Part(usize, usize),
    Whole,
    /// It cannot be, for as long as the application runs.
    Failed,
}

/// What there is to read without the server, and what is still to come.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Copied {
    pub series: Vec<Series>,
    pub started: Vec<Book>,
    pub states: HashMap<Key, Copy>,
    /// The device has no room for the rest.
    pub lacks_room: bool,
}

/// The copies that belong to one reader of one server.
pub struct Copies {
    shelf: ShelfId,
    directory: PathBuf,
    kept: Mutex<Kept>,
}

struct Kept {
    /// By the ids of the series.
    series: Notes<KeptSeries>,
    /// How many pages of the book that is being copied are there.
    under_way: Option<(String, usize)>,
    failed: HashSet<String>,
    /// Those that come after the others: the server did not give them.
    later: HashSet<String>,
    has_no_room: bool,
    is_closed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct KeptSeries {
    title: String,
    authors: Vec<String>,
    summary: String,
    flow: Option<Flow>,
    /// In the order in which they are read.
    books: Vec<KeptBook>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct KeptBook {
    id: String,
    name: Name,
    pages: usize,
    progress: Progress,
    /// Once all its pages are there.
    whole: Option<Whole>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Whole {
    sizes: Vec<Option<Size>>,
    flow: Option<Flow>,
}

/// Where the copies of all the readers are, each in a directory of their own.
#[derive(Debug, Clone)]
pub struct Store(PathBuf);

impl Store {
    pub fn new(directory: PathBuf) -> Self {
        Self(directory)
    }

    /// The copies of the reader who has this name, which holds the address of
    /// their server. Those of the others are removed: nobody could see them.
    pub fn open(&self, name: &str, shelf: ShelfId) -> io::Result<Copies> {
        let own = Uuid::new_v5(&Uuid::NAMESPACE_URL, name.as_bytes()).to_string();
        self.remove_others(Some(&own))?;
        let directory = self.0.join(own);
        Ok(Copies {
            shelf,
            kept: Mutex::new(Kept {
                series: Notes::open(directory.join(NOTES))?,
                under_way: None,
                failed: HashSet::new(),
                later: HashSet::new(),
                has_no_room: false,
                is_closed: false,
            }),
            directory,
        })
    }

    pub fn clear(&self) -> io::Result<()> {
        self.remove_others(None)
    }

    fn remove_others(&self, own: Option<&str>) -> io::Result<()> {
        let entries = match fs::read_dir(&self.0) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            entries => entries?,
        };
        for entry in entries {
            let entry = entry?;
            if own.is_some_and(|own| entry.file_name() == own) {
                continue;
            }
            // Something else than this may have left a file.
            if entry.file_type()?.is_dir() {
                fs::remove_dir_all(entry.path())?;
            } else {
                fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }
}

fn remove(directory: &Path) -> io::Result<()> {
    match fs::remove_dir_all(directory) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        removed => removed,
    }
}

impl Copies {
    pub fn shelf(&self) -> ShelfId {
        self.shelf
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn key(&self, id: &str) -> Key {
        Key {
            shelf: self.shelf,
            id: id.to_owned(),
        }
    }

    /// The directory of a book or a series, whatever its id holds.
    fn place(&self, id: &str) -> PathBuf {
        let name = Uuid::new_v5(&Uuid::NAMESPACE_URL, id.as_bytes());
        self.directory.join(name.to_string())
    }

    /// What is kept, to change it, unless the copies are closed.
    fn change(&self) -> Result<MutexGuard<'_, Kept>> {
        let kept = self.kept();
        if kept.is_closed {
            return Err(Error::Gone);
        }
        Ok(kept)
    }

    /// Nothing is written any more, by whoever still holds the copies.
    pub fn close(&self) {
        self.kept().is_closed = true;
    }

    // What the reader wants.

    /// Has these books of a series copied, beside those that are already.
    pub fn want(&self, details: &Details, books: &[Key]) -> Result<()> {
        let id = &details.series.key.id;
        let mut kept = self.change()?;
        let before = kept.series.of(id).map_or(Vec::new(), |series| series.books);
        let mut wanted = Vec::new();
        for book in &details.books {
            let known = before.iter().find(|known| known.id == book.key.id);
            if known.is_none() && !books.contains(&book.key) {
                continue;
            }
            wanted.push(KeptBook {
                id: book.key.id.clone(),
                name: book.name.clone(),
                pages: book.pages,
                progress: book.progress,
                whole: known.and_then(|known| known.whole.clone()),
            });
        }
        // Those that the server does not have any more are still there to read.
        let is_gone = |book: &KeptBook| wanted.iter().all(|it| it.id != book.id);
        let gone: Vec<KeptBook> = before.into_iter().filter(is_gone).collect();
        wanted.extend(gone);
        for book in books {
            kept.failed.remove(&book.id);
        }
        kept.has_no_room = false;
        let series = KeptSeries {
            title: details.series.title.clone(),
            authors: details.authors.clone(),
            summary: details.summary.clone(),
            flow: details.flow,
            books: wanted,
        };
        Ok(kept.series.keep(id, series)?)
    }

    /// Removes these books of a series from the device.
    pub fn drop_books(&self, series: &str, books: &[Key]) -> Result<()> {
        let mut kept = self.change()?;
        kept.has_no_room = false;
        let Some(mut note) = kept.series.of(series) else {
            return Ok(());
        };
        note.books
            .retain(|book| books.iter().all(|it| it.id != book.id));
        if note.books.is_empty() {
            kept.series.forget(series)?;
            remove(&self.place(series))?;
        } else {
            kept.series.keep(series, note)?;
        }
        for book in books {
            remove(&self.place(&book.id))?;
        }
        Ok(())
    }

    /// Removes a series from the device, with the books that are not there yet.
    pub fn drop_series(&self, series: &str) -> Result<()> {
        let books = self.kept().series.of(series).map(|it| it.books);
        let books = books.into_iter().flatten().map(|book| self.key(&book.id));
        self.drop_books(series, &books.collect::<Vec<_>>())
    }

    // What the copier does.

    /// The book to copy now, and its series.
    pub fn next(&self) -> Option<(String, String)> {
        let kept = self.kept();
        let all = kept.series.all().into_iter();
        let books = all.flat_map(|(id, series)| {
            let books = series.books.into_iter();
            books.map(move |book| (id.clone(), book))
        });
        let mut left: Vec<(String, String)> = books
            .filter(|(_, book)| book.whole.is_none() && !kept.failed.contains(&book.id))
            .map(|(series, book)| (series, book.id))
            .collect();
        left.sort_by_key(|(_, book)| kept.later.contains(book));
        left.into_iter().next()
    }

    /// The book that is being copied.
    pub fn under_way(&self) -> Option<String> {
        self.kept().under_way.as_ref().map(|(book, _)| book.clone())
    }

    /// The other books come before this one.
    pub fn put_off(&self, book: &str) {
        let mut kept = self.kept();
        kept.under_way = None;
        // Once they have all been, they start again in their order.
        if !kept.later.insert(book.to_owned()) {
            kept.later.clear();
            kept.later.insert(book.to_owned());
        }
    }

    pub fn stop_for_room(&self) {
        let mut kept = self.kept();
        kept.under_way = None;
        kept.has_no_room = true;
    }

    pub fn lacks_room(&self) -> bool {
        self.kept().has_no_room
    }

    pub fn wants(&self, book: &str) -> bool {
        Self::is_wanted(&self.kept(), book)
    }

    fn is_wanted(kept: &Kept, book: &str) -> bool {
        let mut all = kept.series.values().flat_map(|series| &series.books);
        !kept.is_closed && all.any(|it| it.id == book)
    }

    pub fn has_page(&self, book: &str, index: usize) -> bool {
        self.place(book).join(index.to_string()).is_file()
    }

    pub fn has_cover(&self, of: &Cover) -> bool {
        self.cover_place(of).is_file()
    }

    /// Says how many of the pages are there; false when the book is not wanted
    /// any more.
    pub fn reach(&self, book: &str, pages: usize) -> bool {
        let mut kept = self.kept();
        let is_wanted = Self::is_wanted(&kept, book);
        kept.under_way = is_wanted.then(|| (book.to_owned(), pages));
        kept.has_no_room = false;
        is_wanted
    }

    /// Keeps a page, unless the book is not wanted any more.
    pub fn put_page(&self, book: &str, index: usize, picture: &[u8]) -> Result<()> {
        // Held so that a book that is removed does not come back.
        let kept = self.kept();
        if Self::is_wanted(&kept, book) {
            files::make_sure_of_room(&self.directory, picture.len() as u64)?;
            files::write(&self.place(book).join(index.to_string()), picture)?;
        }
        Ok(())
    }

    pub fn put_cover(&self, of: &Cover, picture: &[u8]) -> Result<()> {
        let kept = self.kept();
        let is_wanted = match of {
            Cover::Series(id) => !kept.is_closed && kept.series.of(id).is_some(),
            Cover::Book(id) => Self::is_wanted(&kept, id),
        };
        if is_wanted {
            files::write(&self.cover_place(of), picture)?;
        }
        Ok(())
    }

    /// All the pages are there.
    pub fn finish(&self, series: &str, book: &str, pages: Pages) -> Result<()> {
        let mut kept = self.change()?;
        kept.under_way = None;
        kept.later.remove(book);
        let Some(mut note) = kept.series.of(series) else {
            return Ok(());
        };
        if let Some(book) = note.books.iter_mut().find(|it| it.id == book) {
            book.pages = pages.sizes.len();
            book.whole = Some(Whole {
                sizes: pages.sizes,
                flow: pages.flow,
            });
        }
        Ok(kept.series.keep(series, note)?)
    }

    pub fn fail(&self, book: &str) {
        let mut kept = self.kept();
        kept.under_way = None;
        kept.failed.insert(book.to_owned());
    }

    /// How far each book is copied, of those that are to be.
    pub fn states(&self) -> HashMap<Key, Copy> {
        let kept = self.kept();
        let books = kept.series.values().flat_map(|series| &series.books);
        let state = |book: &KeptBook| match &kept.under_way {
            _ if book.whole.is_some() => Copy::Whole,
            _ if kept.failed.contains(&book.id) => Copy::Failed,
            Some((id, there)) if *id == book.id => Copy::Part(*there, book.pages),
            _ => Copy::Waiting,
        };
        books
            .map(|book| (self.key(&book.id), state(book)))
            .collect()
    }

    // What there is to read without the server.

    fn describe(&self, id: &str, series: &KeptSeries) -> Details {
        let key = self.key(id);
        let whole = series.books.iter().filter(|book| book.whole.is_some());
        let books: Vec<Book> = whole
            .map(|book| Book {
                key: self.key(&book.id),
                series: key.clone(),
                series_title: series.title.clone(),
                name: book.name.clone(),
                pages: book.pages,
                progress: book.progress,
            })
            .collect();
        let unread = books.iter().filter(|book| !book.progress.finished).count();
        Details {
            series: Series {
                key,
                title: series.title.clone(),
                unread: Some(unread),
            },
            authors: series.authors.clone(),
            summary: series.summary.clone(),
            flow: series.flow,
            books,
        }
    }

    pub fn copied(&self) -> Copied {
        let all = self.all();
        Copied {
            series: all.iter().map(|details| details.series.clone()).collect(),
            started: shelf::started(all),
            states: self.states(),
            lacks_room: self.lacks_room(),
        }
    }

    /// The series that have a book that can be read, in alphabetical order.
    pub fn all(&self) -> Vec<Details> {
        let kept = self.kept();
        let all = kept.series.all();
        let mut all: Vec<Details> = all
            .iter()
            .map(|(id, series)| self.describe(id, series))
            .filter(|details| !details.books.is_empty())
            .collect();
        all.sort_by(|a, b| naming::order(&a.series.title, &b.series.title));
        all
    }

    pub fn search(&self, words: &str) -> Vec<Series> {
        shelf::with_words(self.all().into_iter().map(|it| it.series), words)
    }

    pub fn details(&self, series: &str) -> Option<Details> {
        let details = self.describe(series, &self.kept().series.of(series)?);
        (!details.books.is_empty()).then_some(details)
    }

    /// Adds the books that are here, and that the server does not list any more.
    pub fn complete(&self, mut details: Details) -> Details {
        let here = self.details(&details.series.key.id);
        let books = here.into_iter().flat_map(|here| here.books);
        for book in books {
            if details.books.iter().all(|it| it.key != book.key) {
                details.books.push(book);
            }
        }
        details
    }

    pub fn pages(&self, book: &str) -> Option<Pages> {
        let kept = self.kept();
        let mut all = kept.series.values().flat_map(|series| &series.books);
        let whole = all.find(|it| it.id == book)?.whole.clone()?;
        Some(Pages {
            sizes: whole.sizes,
            flow: whole.flow,
        })
    }

    /// The file of the picture of a page, if it is there already.
    pub fn page(&self, book: &str, index: usize) -> Option<Vec<u8>> {
        fs::read(self.place(book).join(index.to_string())).ok()
    }

    pub fn cover(&self, of: &Cover) -> Option<Vec<u8>> {
        fs::read(self.cover_place(of)).ok()
    }

    fn cover_place(&self, of: &Cover) -> PathBuf {
        let (Cover::Series(id) | Cover::Book(id)) = of;
        self.place(id).join(COVER)
    }

    /// Remembers where the reader is, for when the server cannot tell it.
    pub fn mark(&self, book: &str, progress: Progress) -> Result<()> {
        self.change_books(|it| {
            if it.id == book {
                it.progress = progress;
            }
        })
    }

    /// Remembers what the server tells of a series.
    pub fn refresh(&self, books: &[Book]) -> Result<()> {
        self.change_books(|it| {
            if let Some(book) = books.iter().find(|book| book.key.id == it.id) {
                it.progress = book.progress;
            }
        })
    }

    fn change_books(&self, change: impl Fn(&mut KeptBook)) -> Result<()> {
        let mut kept = self.change()?;
        for (id, mut series) in kept.series.all() {
            series.books.iter_mut().for_each(&change);
            kept.series.keep(&id, series)?;
        }
        Ok(())
    }
}
