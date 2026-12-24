//! Performs the orders of the state, on threads: servers and drives are slow.

use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use tracing::warn;

use crate::drive::Place;
use crate::files;
use crate::notes::Notes;
use crate::reading::Habit;
use crate::server::{self, Account};
use crate::shelf::{self, Key, Progress, ShelfId};
use crate::shelves::Shelves;
use crate::state::{HomeRows, News, Order, Preferences};

/// How many orders are performed at once.
const WORKERS: usize = 3;
/// When to tell a server again what it did not hear.
const RETRY_AFTER: Duration = Duration::from_secs(15);

const ACCOUNT: &str = "account.json";
const PREFERENCES: &str = "preferences.json";
const PLACES: &str = "places.json";
const HABITS: &str = "habits.json";

/// Passes the news to the window; false once it has closed.
pub type Tell = Arc<dyn Fn(News) -> bool + Send + Sync>;

/// The directory where the application keeps things, and what is there.
pub struct Kept(PathBuf);

impl Kept {
    pub fn new(directory: PathBuf) -> Self {
        Self(directory)
    }

    /// The reader who is signed in, if any.
    pub fn account(&self) -> io::Result<Option<Account>> {
        files::read(&self.0.join(ACCOUNT))
    }

    pub fn preferences(&self) -> io::Result<Option<Preferences>> {
        files::read(&self.0.join(PREFERENCES))
    }

    /// Where the books of the drives were left.
    pub fn places(&self) -> io::Result<Notes<Place>> {
        Notes::open(self.0.join(PLACES))
    }

    pub fn habits(&self) -> io::Result<Notes<Habit>> {
        Notes::open(self.0.join(HABITS))
    }
}

/// How long the application waits for the last marks before it closes.
const CLOSE_WITHIN: Duration = Duration::from_secs(3);

/// The threads end with it.
pub struct Workers {
    slow: Sender<Order>,
    /// What is written, in its order; `None` once it closes.
    writer: Option<Sender<Order>>,
    /// Closed once all is written.
    written: Receiver<()>,
}

struct Desk {
    shelves: Arc<Shelves>,
    kept: Kept,
    habits: Mutex<Notes<Habit>>,
    tell: Tell,
}

impl Workers {
    pub fn start(
        shelves: Arc<Shelves>,
        kept: Kept,
        habits: Notes<Habit>,
        tell: Tell,
    ) -> io::Result<Self> {
        let desk = Arc::new(Desk {
            shelves,
            kept,
            habits: Mutex::new(habits),
            tell,
        });
        let (slow, orders) = mpsc::channel();
        let orders = Arc::new(Mutex::new(orders));
        for _ in 0..WORKERS {
            let (desk, orders) = (Arc::clone(&desk), Arc::clone(&orders));
            thread::Builder::new()
                .name("worker".to_owned())
                .spawn(move || {
                    while let Some(order) = next(&orders) {
                        if desk.perform(order).is_some_and(|news| !(desk.tell)(news)) {
                            return;
                        }
                    }
                })?;
        }
        let (writer, orders) = mpsc::channel();
        let (writes, written) = mpsc::channel();
        thread::Builder::new()
            .name("writer".to_owned())
            .spawn(move || {
                desk.write(&orders);
                drop(writes);
            })?;
        Ok(Self {
            slow,
            writer: Some(writer),
            written,
        })
    }

    pub fn send(&self, order: Order) {
        let to = match order {
            Order::Mark(..) | Order::Settle | Order::Habit(..) | Order::Keep(_) => {
                self.writer.as_ref()
            }
            _ => Some(&self.slow),
        };
        if let Some(to) = to {
            // The threads last as long as this.
            let _ = to.send(order);
        }
    }
}

impl Drop for Workers {
    fn drop(&mut self) {
        self.writer = None;
        if self.written.recv_timeout(CLOSE_WITHIN) == Err(RecvTimeoutError::Timeout) {
            warn!("the last page read may not be kept");
        }
    }
}

fn next(orders: &Mutex<Receiver<Order>>) -> Option<Order> {
    let orders = orders.lock().unwrap_or_else(PoisonError::into_inner);
    orders.recv().ok()
}

impl Desk {
    fn habits(&self) -> MutexGuard<'_, Notes<Habit>> {
        self.habits.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn perform(&self, order: Order) -> Option<News> {
        let shelf = |id: ShelfId| self.shelves.of(id);
        Some(match order {
            Order::Home(id) => News::Home(id, self.home(id)),
            Order::Part {
                shelf: id,
                library,
                part,
            } => {
                let result = shelf(id).and_then(|it| it.all(library.as_deref(), part));
                News::Part {
                    shelf: id,
                    library,
                    part,
                    result,
                }
            }
            Order::Search(words) => {
                let found = self.search(&words);
                News::Search(words, found)
            }
            Order::Details(key) => {
                let details = shelf(key.shelf).and_then(|it| it.details(&key.id));
                News::Details(key, details)
            }
            Order::Pages { book, series } => {
                let pages = shelf(book.shelf).and_then(|it| it.pages(&book.id));
                let habit = self.habits().of(&self.shelves.lasting_name(&series));
                News::Pages(book, pages.map(|pages| (pages, habit.unwrap_or_default())))
            }
            Order::Find(address) => News::Found(server::find(&address)),
            Order::SignIn {
                found,
                name,
                password,
            } => News::SignedIn(server::sign_in(&found, &name, &password).map(|account| {
                self.keep(ACCOUNT, &Some(&account));
                (self.shelves.link(&account), account)
            })),
            Order::SignOut => {
                self.shelves.unlink();
                self.keep(ACCOUNT, &None::<Account>);
                return None;
            }
            Order::Mark(..) | Order::Settle | Order::Habit(..) | Order::Keep(_) => return None,
        })
    }

    fn home(&self, id: ShelfId) -> shelf::Result<HomeRows> {
        let shelf = self.shelves.of(id)?;
        let started = shelf.started()?;
        let libraries = shelf.libraries()?;
        let latest = if libraries.is_empty() {
            vec![(None, shelf.latest(None)?)]
        } else {
            let latest = libraries.into_iter().map(|library| {
                let series = shelf.latest(Some(&library.id))?;
                Ok((Some(library), series))
            });
            latest.collect::<shelf::Result<_>>()?
        };
        Ok(HomeRows { started, latest })
    }

    /// What all the shelves have; a failure only when none answers.
    fn search(&self, words: &str) -> shelf::Result<Vec<shelf::Series>> {
        let mut found = Vec::new();
        let mut failure = None;
        for shelf in self.shelves.all() {
            match shelf.search(words) {
                Ok(series) => found.extend(series),
                Err(error) => failure = Some(error),
            }
        }
        match failure {
            Some(error) if found.is_empty() => Err(error),
            _ => Ok(found),
        }
    }

    fn keep(&self, file: &str, content: &impl serde::Serialize) {
        if let Err(error) = files::keep(&self.kept.0.join(file), content) {
            warn!(%error, file, "this will have to be chosen again");
        }
    }

    /// Tells the shelves where the reader is, and writes the choices. Pages are
    /// turned faster than a server answers: only the last mark of a book counts.
    fn write(&self, orders: &Receiver<Order>) {
        let mut marks: Vec<(Key, Progress)> = Vec::new();
        loop {
            let first = if marks.is_empty() {
                orders.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                orders.recv_timeout(RETRY_AFTER)
            };
            let first = match first {
                Ok(order) => Some(order),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            let mut is_settled = false;
            for order in first.into_iter().chain(orders.try_iter()) {
                match order {
                    Order::Mark(book, progress) => {
                        marks.retain(|(marked, _)| *marked != book);
                        marks.push((book, progress));
                    }
                    Order::Habit(series, habit) => {
                        let name = self.shelves.lasting_name(&series);
                        if let Err(error) = self.habits().keep(&name, habit) {
                            warn!(%error, "this will have to be chosen again");
                        }
                    }
                    Order::Keep(kept) => self.keep(PREFERENCES, &kept),
                    Order::Settle => is_settled = true,
                    _ => {}
                }
            }
            marks.retain(|(book, progress)| self.is_unheard(book, *progress));
            if is_settled {
                (self.tell)(News::Settled);
            }
        }
    }

    /// Marks a book, and tells whether to try again later.
    fn is_unheard(&self, book: &Key, progress: Progress) -> bool {
        let shelf = self.shelves.of(book.shelf);
        match shelf.and_then(|shelf| shelf.mark(&book.id, progress)) {
            Ok(()) => false,
            Err(error) => {
                warn!(%error, "the place in a book is not kept");
                matches!(error, shelf::Error::Server(server::Error::Unreachable(_)))
            }
        }
    }
}
