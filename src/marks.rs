//! Where the reader is in the books of a server, until the server knows it: it
//! may be off, or refuse the reader until they sign in again.

use std::io;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use tracing::warn;

use crate::notes::Notes;
use crate::server;
use crate::shelf::{self, Progress};
use crate::shelves::Shelves;

/// When to tell a server again what it did not hear; twice as long each time.
const RETRY_AFTER: Duration = Duration::from_secs(15);
const RETRY_AFTER_MOST: Duration = Duration::from_mins(5);

/// Told that the server heard something, on the thread that tells it.
type Heard = Box<dyn Fn() + Send>;

/// The thread that tells the server ends with it, once it has told the last.
pub struct Marks {
    /// By the lasting names of the books.
    owed: Arc<Mutex<Notes<Progress>>>,
    more: Sender<()>,
}

struct Teller {
    shelves: Arc<Shelves>,
    owed: Arc<Mutex<Notes<Progress>>>,
    heard: Heard,
    /// Dropped last.
    _done: Sender<()>,
}

fn lock(owed: &Mutex<Notes<Progress>>) -> MutexGuard<'_, Notes<Progress>> {
    owed.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Marks {
    /// `done` is closed once the thread has ended.
    pub fn open(
        owed: Notes<Progress>,
        shelves: Arc<Shelves>,
        heard: Heard,
        done: Sender<()>,
    ) -> io::Result<Self> {
        let owed = Arc::new(Mutex::new(owed));
        let teller = Teller {
            shelves,
            owed: Arc::clone(&owed),
            heard,
            _done: done,
        };
        let (more, asked) = mpsc::channel();
        thread::Builder::new()
            .name("marks".to_owned())
            .spawn(move || teller.run(&asked))?;
        Ok(Self { owed, more })
    }

    /// Keeps the mark of a book, and has the server told. Pages are turned
    /// faster than a server answers: only the last mark of a book counts.
    pub fn keep(&self, book: &str, progress: Progress) -> io::Result<()> {
        let kept = lock(&self.owed).keep(book, progress);
        // The thread lasts as long as this.
        let _ = self.more.send(());
        kept
    }
}

impl Teller {
    fn run(&self, asked: &Receiver<()>) {
        let mut pause = RETRY_AFTER;
        // Those of the last run.
        let mut is_all_told = self.tell();
        loop {
            let more = if is_all_told {
                asked.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                asked.recv_timeout(pause)
            };
            match more {
                Ok(()) => pause = RETRY_AFTER,
                Err(RecvTimeoutError::Timeout) => pause = (2 * pause).min(RETRY_AFTER_MOST),
                Err(RecvTimeoutError::Disconnected) => return,
            }
            for () in asked.try_iter() {}
            is_all_told = self.tell();
        }
    }

    /// Tells the server that is linked all that it has not heard; false when
    /// something is left for later.
    fn tell(&self) -> bool {
        let owed = lock(&self.owed).all();
        let mut is_all_told = true;
        let mut has_heard = false;
        for (name, progress) in owed {
            // It is for another server.
            let Some(book) = self.shelves.book(&name) else {
                is_all_told = false;
                continue;
            };
            let shelf = self.shelves.of(book.shelf);
            let told = shelf.and_then(|shelf| shelf.mark(&book.id, progress));
            if let Err(error) = &told {
                warn!(%error, "the server does not know where the reader is");
                if concerns_all(error) {
                    return self.end(has_heard, false);
                }
                if !is_final(error) {
                    is_all_told = false;
                    continue;
                }
            }
            has_heard = true;
            let mut owed = lock(&self.owed);
            // The reader may have turned a page in the meantime.
            if owed.of(&name) == Some(progress)
                && let Err(error) = owed.forget(&name)
            {
                warn!(%error, "the server will be told again where the reader is");
            }
        }
        self.end(has_heard, is_all_told)
    }

    fn end(&self, has_heard: bool, is_all_told: bool) -> bool {
        if has_heard {
            (self.heard)();
        }
        is_all_told
    }
}

/// Whether the server would say the same of any other book.
fn concerns_all(error: &shelf::Error) -> bool {
    matches!(
        error,
        shelf::Error::Server(server::Error::Unreachable(_) | server::Error::Refused)
    )
}

/// Whether the server would never answer otherwise: it does not have the book
/// any more.
fn is_final(error: &shelf::Error) -> bool {
    matches!(
        error,
        shelf::Error::Server(server::Error::Failed(ureq::Error::StatusCode(
            400 | 404 | 410
        )))
    )
}
