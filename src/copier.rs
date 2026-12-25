//! Copies the books that the reader wants on this device, one after the other.

use std::io;
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::{Duration, Instant};

use tracing::{debug, warn};

use crate::copies::Copies;
use crate::shelf::{Cover, Error, Pages, Result, Shelf};
use crate::shelves::Shelves;

/// Told now and then while a book is copied, and each time that one is there, on
/// the thread that copies; false once nobody listens.
type Tell = Box<dyn Fn(&Copies, Step) -> bool + Send>;

/// Often enough to be seen to go on, and no more: the view draws it each time.
const TELL_EVERY: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    UnderWay,
    Book,
}

/// The thread ends with it, after the page that it copies.
pub struct Copier(Sender<()>);

/// Why a book is not copied to its end.
enum Stop {
    /// The reader does not want it any more.
    Unwanted,
    /// Nobody listens.
    Closed,
    /// The device has no more room.
    Full,
    Error(Error),
}

impl From<Error> for Stop {
    fn from(error: Error) -> Self {
        match error {
            Error::File(error) if error.kind() == io::ErrorKind::StorageFull => Self::Full,
            Error::Unwanted => Self::Unwanted,
            error => Self::Error(error),
        }
    }
}

struct Work {
    shelves: Arc<Shelves>,
    tell: Tell,
    /// A book that was put off: what is there of its file is kept until it is
    /// copied. One is, for the room that it takes.
    begun: Option<String>,
}

impl Copier {
    pub fn start(shelves: Arc<Shelves>, tell: Tell) -> io::Result<Self> {
        let mut work = Work {
            shelves,
            tell,
            begun: None,
        };
        let (more, asked) = mpsc::channel();
        thread::Builder::new()
            .name("copier".to_owned())
            .spawn(move || crate::retry::until_done(&asked, || work.copy_all()))?;
        Ok(Self(more))
    }

    /// There are other books to copy, or another server.
    pub fn wake(&self) {
        // The thread lasts as long as this.
        let _ = self.0.send(());
    }
}

impl Work {
    /// False when something is left for later.
    fn copy_all(&mut self) -> bool {
        // The server that does not give two books in a row gives none.
        let mut has_failed = false;
        let mut put_off = None;
        while let Some((server, copies)) = self.shelves.copied() {
            if let Some(book) = self.begun.take_if(|book| !copies.wants(book)) {
                server.close(&book);
            }
            let Some((series, book)) = copies.next() else {
                break;
            };
            if copies.is_full() || put_off.as_ref() == Some(&book) {
                return false;
            }
            let copied = self.copy(&*server, &copies, &series, &book);
            let is_later = matches!(&copied, Err(Stop::Error(error)) if error.is_passing(&*server));
            if is_later && self.begun.is_none() {
                self.begun = Some(book.clone());
            }
            let is_begun = self.begun.as_ref() == Some(&book);
            if !is_later || !is_begun {
                server.close(&book);
            }
            if !is_later && is_begun {
                self.begun = None;
            }
            match copied {
                Ok(()) | Err(Stop::Unwanted) => {}
                Err(Stop::Closed) => return true,
                Err(Stop::Full) => {
                    if let Some(book) = self.begun.take() {
                        server.close(&book);
                    }
                    copies.stop_for_room();
                    (self.tell)(&copies, Step::Book);
                    return false;
                }
                Err(Stop::Error(error)) => {
                    warn!(%error, "a book is not copied");
                    if matches!(error, Error::Replaced)
                        && let Err(error) = copies.start_again(&book)
                    {
                        warn!(%error, "its first pages may be those of another file");
                    }
                    if is_later {
                        copies.put_off(&book);
                        put_off = Some(book);
                    } else if let Err(error) = copies.fail(&series, &book) {
                        warn!(%error, "this book will be tried again");
                    }
                }
            }
            if is_later && has_failed {
                return false;
            }
            has_failed = is_later;
            if !(self.tell)(&copies, Step::Book) {
                return true;
            }
        }
        true
    }

    fn copy(
        &self,
        server: &dyn Shelf,
        copies: &Copies,
        series: &str,
        book: &str,
    ) -> std::result::Result<(), Stop> {
        // Held first: one that is not wanted from now on is closed.
        server.hold(book);
        if !copies.reach(book, 0) {
            return Err(Stop::Unwanted);
        }
        for cover in [
            Cover::Series(series.to_owned()),
            Cover::Book(book.to_owned()),
        ] {
            if !copies.has_cover(&cover) {
                let picture = server.cover(&cover);
                match picture.and_then(checked) {
                    Ok(picture) => copies.put_cover(&cover, &picture)?,
                    Err(error) if error.is_passing(server) => return Err(error.into()),
                    // It is read as well without it.
                    Err(error) => debug!(%error, "a book has no cover"),
                }
            }
        }
        let pages = pages(server, book)?;
        let mut told: Option<Instant> = None;
        for index in 0..pages.sizes.len() {
            if !copies.reach(book, index) {
                return Err(Stop::Unwanted);
            }
            if told.is_none_or(|told| told.elapsed() > TELL_EVERY) {
                told = Some(Instant::now());
                if !(self.tell)(copies, Step::UnderWay) {
                    return Err(Stop::Closed);
                }
            }
            if !copies.has_page(book, index) {
                let page = checked(server.page(book, index)?)?;
                copies.put_page(book, index, &page)?;
            }
        }
        Ok(copies.finish(series, book, &pages)?)
    }
}

/// What is not a picture would be kept for good.
fn checked(picture: Vec<u8>) -> Result<Vec<u8>> {
    match image::guess_format(&picture) {
        Ok(_) => Ok(picture),
        Err(error) => Err(Error::Damaged(error.to_string())),
    }
}

fn pages(server: &dyn Shelf, book: &str) -> Result<Pages> {
    let pages = server.pages(book)?;
    if pages.sizes.is_empty() {
        return Err(Error::Damaged("there is no page in it".to_owned()));
    }
    Ok(pages)
}
