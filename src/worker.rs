//! Performs the orders of the state, on threads: servers and drives are slow.

use std::collections::HashSet;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use tracing::{error, warn};

use crate::copier::{Copier, Step};
use crate::copies::Copies;
use crate::drive::Place;
use crate::files;
use crate::marks::{Marks, Owed};
use crate::notes::Notes;
use crate::reading::Habit;
use crate::server::{self, Account};
use crate::shelf::{self, Book, Inside, Pages, Progress, ShelfId};
use crate::shelves::Shelves;
use crate::state::{DRIVES, HomeRows, News, Order, Preferences};

/// How many orders are performed at once.
const WORKERS: usize = 3;

const ACCOUNT: &str = "account.json";
const PREFERENCES: &str = "preferences.json";
const PLACES: &str = "places.json";
/// Of the books of a catalogue.
const READ: &str = "read.json";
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

    /// The file that tells where those of a server were, if it cannot.
    pub fn read(&self) -> PathBuf {
        self.0.join(READ)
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
    desk: Arc<Desk>,
    /// What is written, in its order; `None` once it closes.
    writer: Option<Sender<Order>>,
    /// Closed once all is written, and told to the server.
    written: Receiver<()>,
}

struct Desk {
    shelves: Arc<Shelves>,
    kept: Kept,
    habits: Mutex<Notes<Habit>>,
    owed: Arc<Owed>,
    copier: Copier,
    /// The books that the reader reads, or waits for.
    opened: Mutex<HashSet<shelf::Key>>,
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
        let owed = Arc::new(Owed::new(kept.marks()?));
        let marks = Marks::open(
            Arc::clone(&owed),
            Arc::clone(&shelves),
            Box::new(move || {
                heard(News::Settled);
            }),
            writes,
        )?;
        let hears = Arc::clone(&tell);
        let copier = Copier::start(
            Arc::clone(&shelves),
            Box::new(move |copies, step| {
                hears(match step {
                    Step::UnderWay => News::Copying(copies.shelf(), copies.states()),
                    Step::Book => News::Copies(copies.shelf(), copies.copied()),
                })
            }),
        )?;
        let desk = Arc::new(Desk {
            owed,
            copier,
            shelves,
            kept,
            habits: Mutex::new(habits),
            opened: Mutex::default(),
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
        thread::Builder::new().name("writer".to_owned()).spawn({
            let desk = Arc::clone(&desk);
            move || desk.write(&orders, &marks)
        })?;
        Ok(Self {
            slow,
            desk,
            writer: Some(writer),
            written,
        })
    }

    pub fn send(&self, order: Order) {
        if let Order::Close(book) = &order {
            self.desk.opened().remove(book);
        }
        let to = match order {
            Order::Mark(..)
            | Order::Settle
            | Order::Close(_)
            | Order::Habit(..)
            | Order::Keep(_)
            | Order::Copy(..)
            | Order::Uncopy(..)
            | Order::UncopySeries(_)
            | Order::Link(_)
            | Order::SignOut => self.writer.as_ref(),
            // A book may take long to come, and the reader may give it up for
            // another.
            Order::Pages { book, series } => return self.open(book, series),
            _ => Some(&self.slow),
        };
        if let Some(to) = to {
            // The threads last as long as this.
            let _ = to.send(order);
        }
    }

    fn open(&self, book: shelf::Key, series: shelf::Key) {
        {
            // The writer closes none in between.
            let mut opened = self.desk.opened();
            opened.insert(book.clone());
            if let Ok(shelf) = self.desk.shelves.of(book.shelf) {
                shelf.hold(&book.id);
            }
        }
        let desk = Arc::clone(&self.desk);
        let opening = thread::Builder::new().name("opening".to_owned());
        let opening = opening.spawn(move || {
            let pages = desk.pages(&book, &series);
            (desk.tell)(News::Pages(book, pages))
        });
        if let Err(error) = opening {
            error!(%error, "no book can be opened");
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

    fn opened(&self) -> MutexGuard<'_, HashSet<shelf::Key>> {
        self.opened.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn perform(&self, order: Order) -> Option<News> {
        let shelf = |id: ShelfId| self.shelves.of(id);
        Some(match order {
            Order::Home(request, id) => {
                // Here before the server answers, if it does.
                self.tell_copies(id);
                News::Home(request, id, self.home(id))
            }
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
                let (found, failure) = self.shelves.search(&words);
                News::Search(words, found, failure)
            }
            Order::Details(request, key) => {
                let mut inside = shelf(key.shelf).and_then(|it| it.open(&key.id));
                if let Ok(Inside::Books(details)) = &mut inside {
                    self.recall(&mut details.books);
                }
                News::Details(request, inside)
            }
            Order::Find { request, address } => News::Found(request, server::find(&address)),
            Order::SignIn {
                request,
                found,
                name,
                password,
            } => News::SignedIn(request, server::sign_in(&found, &name, &password.0)),
            _ => return None,
        })
    }

    /// The pages of a book, and how its series was read last.
    fn pages(&self, book: &shelf::Key, series: &shelf::Key) -> shelf::Result<(Pages, Habit)> {
        let pages = self.shelves.of(book.shelf)?.pages(&book.id)?;
        let name = self.shelves.lasting_name(series);
        let habit = name.and_then(|name| self.habits().of(&name));
        Ok((pages, habit.unwrap_or_default()))
    }

    fn link(&self, account: Account) -> shelf::Result<()> {
        self.keep(ACCOUNT, &Some(&account));
        let id = self.shelves.link(&account)?;
        self.copier.wake();
        (self.tell)(News::Linked(id, account));
        Ok(())
    }

    /// The server may not know yet where the reader is; and the copies are to know
    /// what it does.
    fn recall(&self, books: &mut [Book]) {
        for book in &mut *books {
            let name = self.shelves.lasting_name(&book.key);
            let newer = name.and_then(|name| self.owed.newer(&name, book.progress));
            book.progress = newer.unwrap_or(book.progress);
        }
        let shelf = books.first().map(|book| book.key.shelf);
        if let Some(copies) = shelf.and_then(|shelf| self.shelves.copies(shelf))
            && let Err(error) = copies.refresh(books)
        {
            warn!(%error, "the copies do not know where the reader is");
        }
    }

    fn tell_copies(&self, id: ShelfId) {
        if let Some(copies) = self.shelves.copies(id) {
            (self.tell)(News::Copies(id, copies.copied()));
        }
    }

    /// Changes what is kept of a server on this device.
    fn change_copies(
        &self,
        id: ShelfId,
        change: impl FnOnce(&Copies) -> shelf::Result<()>,
    ) -> shelf::Result<()> {
        let copies = self.shelves.copies(id).ok_or(shelf::Error::Gone)?;
        let changed = change(&copies);
        self.shelves.stop_unwanted();
        self.tell_copies(id);
        self.copier.wake();
        changed
    }

    fn home(&self, id: ShelfId) -> shelf::Result<HomeRows> {
        let shelf = self.shelves.of(id)?;
        let mut started = shelf.started()?;
        self.recall(&mut started);
        started.retain(|book| !book.progress.finished);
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
                    let is_away =
                        matches!(error, shelf::Error::Server(server::Error::Unreachable(_)));
                    failure = Some(error);
                    // Each of the others would be waited for in vain.
                    if is_away {
                        break;
                    }
                }
            }
        }
        match failure {
            Some(error) if latest.is_empty() => Err(error),
            _ => Ok(HomeRows { started, latest }),
        }
    }

    fn sign_out(&self) -> shelf::Result<()> {
        self.keep(ACCOUNT, &None::<Account>);
        let catalogue = self.shelves.catalogue();
        let unlinked = self.shelves.unlink();
        // The server does not know them, and their names may hold its key.
        let forgotten = catalogue.map_or(Ok(()), |catalogue| {
            let owed = self.owed.forget_all(&catalogue);
            owed.and(self.habits().forget_all(&catalogue))
        });
        Ok(unlinked.and(forgotten)?)
    }

    fn keep(&self, file: &str, content: &impl serde::Serialize) {
        if let Err(error) = files::keep(&self.kept.0.join(file), content) {
            warn!(%error, file, "this will have to be chosen again");
        }
    }

    fn mark(&self, marks: &Marks, book: &shelf::Key, progress: Progress) -> shelf::Result<()> {
        let name = self.shelves.lasting_name(book).ok_or(shelf::Error::Gone)?;
        marks.keep(&name, progress)?;
        match self.shelves.copies(book.shelf) {
            Some(copies) => copies.mark(&book.id, progress),
            None => Ok(()),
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
                Order::Mark(book, progress) => self.mark(marks, &book, progress),
                Order::Copy(details, books) => {
                    self.change_copies(details.series.key.shelf, |it| it.want(&details, &books))
                }
                Order::Uncopy(series, books) => {
                    self.change_copies(series.shelf, |it| it.drop_books(&series.id, &books))
                }
                Order::UncopySeries(series) => {
                    self.change_copies(series.shelf, |it| it.drop_series(&series.id))
                }
                Order::Link(account) => self.link(account),
                Order::SignOut => self.sign_out(),
                Order::Habit(series, habit) => self
                    .shelves
                    .lasting_name(&series)
                    .ok_or(shelf::Error::Gone)
                    .and_then(|name| Ok(self.habits().keep(&name, habit)?)),
                Order::Keep(preferences) => {
                    self.keep(PREFERENCES, &preferences);
                    Ok(())
                }
                Order::Close(book) => {
                    let shelf = self.shelves.of(book.shelf);
                    let opened = self.opened();
                    // The reader may have opened it again in the meantime.
                    if let Ok(shelf) = shelf
                        && !opened.contains(&book)
                    {
                        shelf.close(&book.id);
                    }
                    Ok(())
                }
                Order::Settle => {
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
