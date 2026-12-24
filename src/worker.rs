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
use crate::marks::Marks;
use crate::notes::Notes;
use crate::reading::Habit;
use crate::server::{self, Account};
use crate::shelf::{self, Progress, ShelfId};
use crate::shelves::Shelves;
use crate::state::{DRIVES, HomeRows, News, Order, Preferences};

/// How many orders are performed at once.
const WORKERS: usize = 3;

const ACCOUNT: &str = "account.json";
const PREFERENCES: &str = "preferences.json";
const PLACES: &str = "places.json";
const HABITS: &str = "habits.json";
const MARKS: &str = "marks.json";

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

    /// What the server has not heard yet.
    fn marks(&self) -> io::Result<Notes<Progress>> {
        Notes::open(self.0.join(MARKS))
    }
}

/// How long the application waits for the last marks before it closes.
const CLOSE_WITHIN: Duration = Duration::from_secs(3);

/// The threads end with it.
pub struct Workers {
    slow: Sender<Order>,
    /// What is written, in its order; `None` once it closes.
    writer: Option<Sender<Order>>,
    /// Closed once all is written, and told to the server.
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
        let (writes, written) = mpsc::channel();
        let heard = Arc::clone(&tell);
        let marks = Marks::open(
            kept.marks()?,
            Arc::clone(&shelves),
            Box::new(move || {
                heard(News::Settled);
            }),
            writes,
        )?;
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
        thread::Builder::new()
            .name("writer".to_owned())
            .spawn(move || desk.write(&orders, &marks))?;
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
            warn!("the server will be told at the next start where the reader is");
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
            Order::Home(request, id) => News::Home(request, id, self.home(id)),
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
            Order::Details(request, key) => {
                let details = shelf(key.shelf).and_then(|it| it.details(&key.id));
                News::Details(request, details)
            }
            Order::Pages { book, series } => {
                let pages = shelf(book.shelf).and_then(|it| it.pages(&book.id));
                let name = self.shelves.lasting_name(&series);
                let habit = name.and_then(|name| self.habits().of(&name));
                News::Pages(book, pages.map(|pages| (pages, habit.unwrap_or_default())))
            }
            Order::Find { request, address } => News::Found(request, server::find(&address)),
            Order::SignIn {
                request,
                found,
                name,
                password,
            } => News::SignedIn(request, server::sign_in(&found, &name, &password.0)),
            Order::Link(account) => {
                self.keep(ACCOUNT, &Some(&account));
                News::Linked(self.shelves.link(&account), account)
            }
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
        if id == DRIVES {
            let latest = vec![(None, shelf.latest(None)?)];
            return Ok(HomeRows { started, latest });
        }
        let mut latest = Vec::new();
        let mut failure = None;
        for library in shelf.libraries()? {
            match shelf.latest(Some(&library.id)) {
                Ok(series) => latest.push((Some(library), series)),
                Err(error) => {
                    warn!(%error, "a library of the server is not shown");
                    failure = Some(error);
                }
            }
        }
        match failure {
            Some(error) if latest.is_empty() => Err(error),
            _ => Ok(HomeRows { started, latest }),
        }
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

    /// Writes where the reader is, and what they chose.
    fn write(&self, orders: &Receiver<Order>, marks: &Marks) {
        for order in orders {
            let written = match order {
                Order::Mark(book, progress) if book.shelf == DRIVES => {
                    let drives = self.shelves.of(DRIVES);
                    drives.and_then(|drives| drives.mark(&book.id, progress))
                }
                Order::Mark(book, progress) => self
                    .shelves
                    .lasting_name(&book)
                    .ok_or(shelf::Error::Gone)
                    .and_then(|name| Ok(marks.keep(&name, progress)?)),
                Order::Habit(series, habit) => self
                    .shelves
                    .lasting_name(&series)
                    .ok_or(shelf::Error::Gone)
                    .and_then(|name| Ok(self.habits().keep(&name, habit)?)),
                Order::Keep(preferences) => {
                    self.keep(PREFERENCES, &preferences);
                    Ok(())
                }
                Order::Settle => {
                    self.shelves.close_books();
                    (self.tell)(News::Settled);
                    Ok(())
                }
                _ => Ok(()),
            };
            if let Err(error) = written {
                warn!(%error, "what the reader did last is not kept");
            }
        }
    }
}
