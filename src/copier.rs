//! Copies the books that the reader wants on this device, one after the other.

use std::io;
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::{Duration, Instant};

use tracing::warn;

use crate::copies::Copies;
use crate::server;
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
    Error(Error),
}

impl From<Error> for Stop {
    fn from(error: Error) -> Self {
        Self::Error(error)
    }
}

struct Work {
    shelves: Arc<Shelves>,
    tell: Tell,
}

impl Copier {
    pub fn start(shelves: Arc<Shelves>, tell: Tell) -> io::Result<Self> {
        let work = Work { shelves, tell };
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
    fn copy_all(&self) -> bool {
        while let Some((server, copies)) = self.shelves.copied()
            && let Some((series, book)) = copies.next()
        {
            match self.copy(&*server, &copies, &series, &book) {
                Ok(()) | Err(Stop::Unwanted) => {}
                Err(Stop::Closed) => return true,
                Err(Stop::Error(error)) => {
                    warn!(%error, "a book is not copied");
                    if is_for_later(&error) {
                        return false;
                    }
                    copies.fail(&book);
                }
            }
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
        for cover in [
            Cover::Series(series.to_owned()),
            Cover::Book(book.to_owned()),
        ] {
            if !copies.has_cover(&cover)? {
                copies.put_cover(&cover, &server.cover(&cover)?)?;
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
            if !copies.has_page(book, index)? {
                copies.put_page(book, index, &server.page(book, index)?)?;
            }
        }
        Ok(copies.finish(series, book, pages)?)
    }
}

fn pages(server: &dyn Shelf, book: &str) -> Result<Pages> {
    let pages = server.pages(book)?;
    if pages.sizes.is_empty() {
        return Err(Error::Damaged("there is no page in it".to_owned()));
    }
    Ok(pages)
}

/// Whether nothing is wrong with the book: the server does not answer, or does
/// not know the reader any more.
fn is_for_later(error: &Error) -> bool {
    matches!(
        error,
        Error::Server(server::Error::Unreachable(_) | server::Error::Refused)
    )
}
