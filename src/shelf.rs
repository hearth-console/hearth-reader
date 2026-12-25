//! What there is to read, in the application's own words, and where it comes
//! from: a server, or the drives.

use jiff::Timestamp;

use crate::naming::Name;
use crate::server;

/// Where something comes from: an index in the list of the shelves.
pub type ShelfId = usize;

/// What tells one series or book from the others. The `id` only has letters,
/// digits, hyphens and underscores.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Key {
    pub shelf: ShelfId,
    pub id: String,
}

/// Some of the series of a shelf, that a server puts together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Category {
    pub kind: CategoryKind,
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CategoryKind {
    Library,
    Genre,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Series {
    pub key: Key,
    pub title: String,
    /// How many books the reader has not finished, where it is known.
    pub unread: Option<usize>,
}

/// A volume, an issue or a chapter: what is opened at once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Book {
    pub key: Key,
    pub series: Key,
    pub series_title: String,
    pub name: Name,
    /// How many there are.
    pub pages: usize,
    pub progress: Progress,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Progress {
    /// The page to come back to, from 0.
    pub page: usize,
    pub finished: bool,
    pub at: Option<Timestamp>,
}

impl Progress {
    pub fn is_started(&self) -> bool {
        self.page > 0 && !self.finished
    }
}

/// Which way the pages go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Flow {
    LeftToRight,
    /// As manga is read.
    RightToLeft,
    /// One long strip, as webtoons are.
    Down,
}

/// Those who made a book, or its genres, once each: one who both wrote and drew
/// it is told twice.
pub fn once_each(names: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut once = Vec::new();
    for name in names {
        if !name.is_empty() && !once.contains(&name) {
            once.push(name);
        }
    }
    once
}

/// A series, and what is in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Details {
    pub series: Series,
    pub authors: Vec<String>,
    pub genres: Vec<String>,
    pub summary: String,
    /// `None` when nothing tells.
    pub flow: Option<Flow>,
    pub books: Vec<Book>,
}

impl Details {
    /// The book to go on with, and `None` when there is none at all: the one
    /// that was read last if it is not finished, or else the first that is not
    /// finished after the last one that is.
    pub fn next(&self) -> Option<usize> {
        let started = self.books.iter().enumerate();
        let started = started
            .filter(|(_, book)| book.progress.is_started())
            .max_by_key(|(_, book)| book.progress.at)
            .map(|(index, _)| index);
        let after = self.books.iter().rposition(|book| book.progress.finished);
        let after = after.map_or(0, |last| last + 1);
        started
            .or_else(|| (after < self.books.len()).then_some(after))
            .or_else(|| self.books.iter().position(|book| !book.progress.finished))
            .or_else(|| (!self.books.is_empty()).then_some(0))
    }
}

/// What is found when a series is opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inside {
    Books(Details),
    /// It has this title, and holds other series, as a library does.
    Series(String),
}

/// The book to go on with in each series under way, the last read first.
pub fn started(all: impl IntoIterator<Item = Details>) -> Vec<Book> {
    let is_under_way = |details: &Details| {
        let mut books = details.books.iter();
        books.any(|book| book.progress != Progress::default())
    };
    let all = all.into_iter().filter(is_under_way);
    let next = all.filter_map(|details| {
        let next = details.next()?;
        details.books.into_iter().nth(next)
    });
    let mut started: Vec<Book> = next.filter(|book| !book.progress.finished).collect();
    started.sort_by_key(|book| std::cmp::Reverse(book.progress.at));
    started
}

/// Those whose title has all these words.
pub fn with_words(all: impl IntoIterator<Item = Series>, words: &str) -> Vec<Series> {
    let words = words.to_lowercase();
    let has_all = |series: &Series| {
        let title = series.title.to_lowercase();
        words.split_whitespace().all(|word| title.contains(word))
    };
    all.into_iter().filter(has_all).collect()
}

/// The width and the height of a page, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

impl Size {
    /// In pixels: more than the strip of any webtoon, and than a page scanned
    /// for printing.
    const LONGEST_SIDE: u32 = 1 << 16;
    const LARGEST: u64 = 120_000_000;

    /// `None` when no page is like that, whatever a file or a server tells.
    pub fn new(width: u32, height: u32) -> Option<Self> {
        let sides = 1..=Self::LONGEST_SIDE;
        let is_page = sides.contains(&width)
            && sides.contains(&height)
            && u64::from(width) * u64::from(height) <= Self::LARGEST;
        is_page.then_some(Self { width, height })
    }

    /// The height of a page as wide as 1.
    pub fn ratio(self) -> f64 {
        f64::from(self.height) / f64::from(self.width)
    }
}

/// What a book shows before its first picture is read. A page whose size is not
/// known is taken for an upright one until it is there.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Pages {
    pub sizes: Vec<Option<Size>>,
    /// What the book itself tells, where the series does not.
    pub flow: Option<Flow>,
    /// What tells its file from another that may take its place, where the
    /// server says so.
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Cover {
    Series(String),
    Book(String),
}

/// Some of the series of a category.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub series: Vec<Series>,
    /// Whether there are more.
    pub more: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Server(#[from] server::Error),
    /// The drive may be gone.
    #[error("the file cannot be read: {0}")]
    File(#[from] std::io::Error),
    #[error("the file is damaged: {0}")]
    Damaged(String),
    #[error("the file is of a kind that cannot be read: {0}")]
    Unsupported(String),
    #[error("it is not there any more")]
    Gone,
    /// What was read of it before does not go with what is there now.
    #[error("another file took its place")]
    Replaced,
    #[error("nobody waits for it any more")]
    Unwanted,
}

impl Error {
    /// Whether nothing is wrong with what was asked: something else than the
    /// server may have answered, and what it said does not count then.
    pub fn is_passing(&self, shelf: &dyn Shelf) -> bool {
        match self {
            Self::Server(error) => error.is_passing() || shelf.libraries().is_err(),
            Self::Gone | Self::Damaged(_) | Self::Unsupported(_) => shelf.libraries().is_err(),
            Self::Replaced => true,
            Self::File(_) | Self::Unwanted => false,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Its calls block, and may be made from several threads.
pub trait Shelf: Send + Sync {
    fn libraries(&self) -> Result<Vec<Category>>;
    /// The genres that it knows of; none where it does not tell them.
    fn genres(&self) -> Result<Vec<Category>> {
        Ok(Vec::new())
    }
    /// The books under way, and those that come after one that is finished; the
    /// last read first.
    fn started(&self) -> Result<Vec<Book>>;
    /// The last series that changed in a category, or in all of them.
    fn latest(&self, category: Option<&Category>) -> Result<Part>;
    /// All the series of a category, in alphabetical order, by parts counted
    /// from 0.
    fn all(&self, category: Option<&Category>, part: usize) -> Result<Part>;
    fn search(&self, words: &str) -> Result<Vec<Series>>;
    fn details(&self, series: &str) -> Result<Details>;
    /// The same, for a series that may hold others.
    fn open(&self, series: &str) -> Result<Inside> {
        self.details(series).map(Inside::Books)
    }
    fn pages(&self, book: &str) -> Result<Pages>;
    /// The file of the picture of a page, from 0.
    fn page(&self, book: &str, index: usize) -> Result<Vec<u8>>;
    fn cover(&self, of: &Cover) -> Result<Vec<u8>>;
    fn mark(&self, book: &str, progress: Progress) -> Result<()>;
    /// Somebody will read this book: what takes long to come is only fetched
    /// between this and [`Self::close`].
    fn hold(&self, _book: &str) {}
    /// Nobody reads this book, nor waits for it any more.
    fn close(&self, _book: &str) {}
    /// Nobody reads from it any more: nothing is fetched nor written.
    fn retire(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn details(books: &[(usize, bool, i64)]) -> Details {
        let key = |id: &str| Key {
            shelf: 0,
            id: id.to_owned(),
        };
        let series = Series {
            key: key("series"),
            title: String::new(),
            unread: None,
        };
        let books = books.iter().map(|&(page, finished, at)| Book {
            key: key("book"),
            series: series.key.clone(),
            series_title: String::new(),
            name: Name::default(),
            pages: 10,
            progress: Progress {
                page,
                finished,
                at: Timestamp::from_second(at).ok(),
            },
        });
        Details {
            books: books.collect(),
            series,
            authors: Vec::new(),
            genres: Vec::new(),
            summary: String::new(),
            flow: None,
        }
    }

    #[test]
    fn the_next_book_is_the_one_under_way_or_the_one_after() {
        assert_eq!(details(&[]).next(), None);
        assert_eq!(details(&[(0, false, 0), (0, false, 0)]).next(), Some(0));
        assert_eq!(details(&[(9, true, 5), (0, false, 0)]).next(), Some(1));
        // Two are under way: the one that was read last.
        assert_eq!(details(&[(2, false, 9), (3, false, 4)]).next(), Some(0));
        // A chapter that was skipped is only offered once the rest is read.
        assert_eq!(
            details(&[(0, false, 0), (9, true, 5), (0, false, 0)]).next(),
            Some(2)
        );
        assert_eq!(details(&[(0, false, 0), (9, true, 5)]).next(), Some(0));
        assert_eq!(details(&[(9, true, 5)]).next(), Some(0));
    }
}
