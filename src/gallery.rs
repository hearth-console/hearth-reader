//! Reads the covers and the pages that the view shows, on threads of its own,
//! and the pages that come next before they are asked for.

use std::collections::VecDeque;
use std::io;
use std::num::NonZero;
use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

use image::DynamicImage;
use tracing::warn;

use crate::memo::Memo;
use crate::picture::{self, Picture};
use crate::room::Room;
use crate::shelf::{self, Cover, Key, ShelfId, Size};
use crate::shelves::Shelves;

/// How many pictures are read at once: most of the time goes in waiting for the
/// server.
const READERS: usize = 6;
/// How many of them read covers at most: the others are left to the pages.
const COVER_READERS: usize = 4;
/// In bytes: the pages that are seen, as their files hold them, to enlarge them
/// at once.
const MOST_PAGES: usize = 64 << 20;
/// In bytes: the pictures at their size on the screen.
const MOST_FITTED: usize = 64 << 20;
/// In bytes: what is decoded at once.
const MOST_DECODED: u64 = 128 << 20;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Subject {
    Cover(ShelfId, Cover),
    Page(Key, usize),
}

/// A picture at a width in pixels, or some rows of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub subject: Subject,
    pub width: u32,
    /// The first row and how many there are; all of them without.
    pub rows: Option<(u32, u32)>,
}

/// The address of a picture in the view, without its width.
pub fn address(subject: &Subject) -> String {
    match subject {
        Subject::Cover(shelf, Cover::Series(id)) => format!("series/{shelf}/{id}/0/"),
        Subject::Cover(shelf, Cover::Book(id)) => format!("book/{shelf}/{id}/0/"),
        Subject::Page(key, page) => format!("page/{}/{}/{page}/", key.shelf, key.id),
    }
}

/// Something else than [`address`] made it.
#[derive(Debug, thiserror::Error)]
#[error("this is not the address of a picture")]
pub struct NotAddress;

impl FromStr for Asked {
    type Err = NotAddress;

    /// Reads an [`address`], with the width after it, and then the rows if any.
    fn from_str(address: &str) -> Result<Self, NotAddress> {
        let parts: Vec<&str> = address.split('/').collect();
        let number = |text: &str| text.parse::<u32>().map_err(|_| NotAddress);
        let (&[kind, shelf, id, page, width], rows) =
            parts.split_first_chunk().ok_or(NotAddress)?;
        let shelf = shelf.parse().map_err(|_| NotAddress)?;
        let id = id.to_owned();
        Ok(Self {
            subject: match kind {
                "series" => Subject::Cover(shelf, Cover::Series(id)),
                "book" => Subject::Cover(shelf, Cover::Book(id)),
                "page" => Subject::Page(Key { shelf, id }, page.parse().map_err(|_| NotAddress)?),
                _ => return Err(NotAddress),
            },
            width: number(width)?,
            rows: match rows {
                [] => None,
                [top, height] => Some((number(top)?, number(height)?)),
                _ => return Err(NotAddress),
            },
        })
    }
}

/// Who waits for a picture.
pub trait Reply: Send {
    /// Whether it still does.
    fn is_wanted(&self) -> bool;
    /// Takes the pixels, as [`Picture::rows`] gives them; none when the picture
    /// is missing.
    fn finish(self: Box<Self>, width: u32, height: u32, pixels: &[u8]);
}

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error(transparent)]
    Shelf(#[from] shelf::Error),
    #[error(transparent)]
    Picture(#[from] picture::Error),
}

type Learn = Box<dyn Fn(Key, usize, Size) + Send + Sync>;

/// The threads end with it.
pub struct Gallery(Arc<Inner>);

struct Inner {
    shelves: Arc<Shelves>,
    waiting: Mutex<Waiting>,
    more: Condvar,
    pages: Memo<(Key, usize), DynamicImage>,
    fitted: Memo<(Subject, u32), Picture>,
    room: Room,
    /// The width that a page was asked for last, for those that come next.
    width: AtomicU32,
    /// Told the size of each page that is read.
    learn: Learn,
}

#[derive(Default)]
struct Waiting {
    /// Read before all the others.
    pages: VecDeque<(Asked, Box<dyn Reply>)>,
    covers: VecDeque<(Asked, Box<dyn Reply>)>,
    /// How many covers are read now.
    covers_read: usize,
    next: VecDeque<(Key, usize)>,
    is_closed: bool,
}

enum Task {
    Show(Asked, Box<dyn Reply>),
    Prepare(Key, usize),
}

impl Gallery {
    pub fn open(shelves: Arc<Shelves>, learn: Learn) -> io::Result<Self> {
        let processors = thread::available_parallelism().map_or(1, NonZero::get);
        let gallery = Self(Arc::new(Inner {
            shelves,
            waiting: Mutex::default(),
            more: Condvar::new(),
            pages: Memo::new(MOST_PAGES, |page| page.as_bytes().len()),
            fitted: Memo::new(MOST_FITTED, |picture| picture.pixels.len()),
            // One of the processors is left to the view.
            room: Room::new(MOST_DECODED, processors.saturating_sub(1)),
            width: AtomicU32::new(0),
            learn,
        }));
        for _ in 0..READERS {
            let inner = Arc::clone(&gallery.0);
            thread::Builder::new()
                .name("pictures".to_owned())
                .spawn(move || {
                    while let Some(task) = inner.next() {
                        inner.perform(task);
                    }
                })?;
        }
        Ok(gallery)
    }

    pub fn show(&self, asked: Asked, reply: Box<dyn Reply>) {
        let mut waiting = self.0.lock();
        match asked.subject {
            Subject::Page(..) => {
                self.0.width.store(asked.width, Ordering::Relaxed);
                waiting.pages.push_back((asked, reply));
            }
            Subject::Cover(..) => waiting.covers.push_back((asked, reply)),
        }
        drop(waiting);
        self.0.more.notify_one();
    }

    /// Forgets the pictures of a shelf: others may have taken their places.
    pub fn forget(&self, shelf: ShelfId) {
        self.0.pages.forget(|(book, _)| book.shelf == shelf);
        self.0.fitted.forget(|(subject, _)| match subject {
            Subject::Cover(of, _) => *of == shelf,
            Subject::Page(book, _) => book.shelf == shelf,
        });
    }

    /// Reads these pages when there is nothing else to do, in place of those
    /// that were to be before.
    pub fn prepare(&self, book: &Key, pages: impl IntoIterator<Item = usize>) {
        let pages = pages.into_iter().map(|page| (book.clone(), page));
        self.0.lock().next = pages.collect();
        self.0.more.notify_all();
    }
}

impl Drop for Gallery {
    fn drop(&mut self) {
        self.0.lock().is_closed = true;
        self.0.more.notify_all();
    }
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What to do now; `None` once the gallery is closed.
    fn next(&self) -> Option<Task> {
        let mut waiting = self.lock();
        loop {
            if waiting.is_closed {
                return None;
            }
            if let Some((asked, reply)) = waiting.pages.pop_front() {
                if reply.is_wanted() {
                    return Some(Task::Show(asked, reply));
                }
            } else if waiting.covers_read < COVER_READERS
                && let Some((asked, reply)) = waiting.covers.pop_front()
            {
                if reply.is_wanted() {
                    waiting.covers_read += 1;
                    return Some(Task::Show(asked, reply));
                }
            } else if let Some((book, page)) = waiting.next.pop_front() {
                return Some(Task::Prepare(book, page));
            } else {
                waiting = self
                    .more
                    .wait(waiting)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        }
    }

    fn perform(&self, task: Task) {
        match task {
            Task::Prepare(book, page) => {
                let width = self.width.load(Ordering::Relaxed);
                let key = (Subject::Page(book.clone(), page), width);
                let ready = self.fitted.get(&key, || {
                    Ok::<_, Error>(picture::fit(&self.read(&book, page)?, width)?)
                });
                if let Err(error) = ready {
                    warn!(%error, page, "a page is not ready");
                }
            }
            Task::Show(asked, reply) => {
                match self.fitted(&asked) {
                    Ok(picture) => {
                        let (top, height) = asked.rows.unwrap_or((0, picture.height));
                        let height = height.min(picture.height.saturating_sub(top));
                        reply.finish(picture.width, height, &picture.rows(top, height));
                    }
                    Err(error) => {
                        warn!(%error, "a picture is missing");
                        reply.finish(0, 0, &[]);
                    }
                }
                if matches!(asked.subject, Subject::Cover(..)) {
                    self.lock().covers_read -= 1;
                    self.more.notify_one();
                }
            }
        }
    }

    fn read(&self, book: &Key, page: usize) -> Result<DynamicImage, Error> {
        let file = self.shelves.of(book.shelf)?.page(&book.id, page)?;
        let picture = picture::decode(&file, &self.room)?;
        let size = Size {
            width: picture.width(),
            height: picture.height(),
        };
        (self.learn)(book.clone(), page, size);
        Ok(picture)
    }

    fn fitted(&self, asked: &Asked) -> Result<Arc<Picture>, Error> {
        let key = (asked.subject.clone(), asked.width);
        self.fitted.get(&key, || match &asked.subject {
            Subject::Page(book, page) => {
                let key = (book.clone(), *page);
                let whole = self.pages.get(&key, || self.read(book, *page))?;
                Ok(picture::fit(&whole, asked.width)?)
            }
            Subject::Cover(shelf, cover) => {
                let file = self.shelves.of(*shelf)?.cover(cover)?;
                Ok(picture::fit(
                    &picture::decode(&file, &self.room)?,
                    asked.width,
                )?)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_leads_to_its_picture() -> Result<(), NotAddress> {
        let key = Key {
            shelf: 2,
            id: "1f-2".to_owned(),
        };
        let subjects = [
            Subject::Page(key, 12),
            Subject::Cover(0, Cover::Series("a".to_owned())),
            Subject::Cover(1, Cover::Book("b".to_owned())),
        ];
        for subject in subjects {
            let whole: Asked = format!("{}640", address(&subject)).parse()?;
            assert_eq!(
                (&whole.subject, whole.width, whole.rows),
                (&subject, 640, None)
            );
            let part: Asked = format!("{}640/2048/1024", address(&subject)).parse()?;
            assert_eq!(part.rows, Some((2048, 1024)));
        }
        assert!("page/0/a/1".parse::<Asked>().is_err());
        assert!("film/0/a/1/640".parse::<Asked>().is_err());
        Ok(())
    }
}
