//! Performs the orders of the state, on threads: servers and drives are slow.

use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use jiff::Zoned;
use jiff::civil::Date;
use tracing::warn;
use uuid::Uuid;

use crate::copier::{Copier, Step};
use crate::copies::Copies;
use crate::drive::Place;
use crate::files;
use crate::marks::{Marks, Owed};
use crate::notes::Notes;
use crate::reading::Habit;
use crate::server::{self, Account};
use crate::shelf::{self, Book, Category, Inside, Pages, Part, Progress, Shelf, ShelfId};
use crate::shelves::Shelves;
use crate::state::{DRIVES, HomeRows, News, Order, Preferences, Request};

/// How many orders are performed at once.
const WORKERS: usize = 3;

/// How many genres have a row on the home screen, and how many are asked for: one
/// with fewer series is not worth its place.
const MOST_GENRES: usize = 5;
const MOST_GENRES_ASKED: usize = 12;
const FEWEST_OF_GENRE: usize = 4;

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
    genres: Mutex<Option<Genres>>,
    tell: Tell,
}

/// The genres of a server that have a row, which are others each day.
struct Genres {
    shelf: ShelfId,
    day: Date,
    chosen: Vec<Category>,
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
            genres: Mutex::default(),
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
            Order::Mark(..)
            | Order::Settle
            | Order::Pages { .. }
            | Order::Close(_)
            | Order::Habit(..)
            | Order::Keep(_)
            | Order::Copy(..)
            | Order::Uncopy(..)
            | Order::UncopySeries(_)
            | Order::Link(_)
            | Order::SignOut => self.writer.as_ref(),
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

/// The last series of each of these categories, and the last failure of the shelf,
/// which may leave some out.
fn latest(
    shelf: &dyn Shelf,
    categories: Vec<Category>,
    most: usize,
    fewest: usize,
) -> (Vec<(Category, Part)>, Option<shelf::Error>) {
    let mut rows = Vec::new();
    let mut failure = None;
    for category in categories {
        if rows.len() == most {
            break;
        }
        match shelf.latest(Some(&category)) {
            Ok(part) if part.series.len() < fewest => {}
            Ok(part) => rows.push((category, part)),
            Err(error) => {
                warn!(%error, "some series of the server are not shown");
                let is_away = matches!(error, shelf::Error::Server(server::Error::Unreachable(_)));
                failure = Some(error);
                // Each of the others would be waited for in vain.
                if is_away {
                    break;
                }
            }
        }
    }
    (rows, failure)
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
            Order::Home(request, id) => {
                // Here before the server answers, if it does.
                self.tell_copies(id);
                News::Home(request, id, self.home(id))
            }
            Order::Part {
                request,
                shelf: id,
                category,
                part,
            } => {
                let result = shelf(id).and_then(|it| it.all(category.as_ref(), part));
                News::Part(request, part, result)
            }
            Order::Genres(request, id) => match self.genres(id) {
                Ok(genres) => News::Genres(request, genres),
                Err(error) => {
                    warn!(%error, "the genres of the server are not shown");
                    return None;
                }
            },
            Order::About(key) => match shelf(key.shelf).and_then(|it| it.open(&key.id)) {
                Ok(Inside::Books(details)) => News::About(key, details.into()),
                Ok(Inside::Series(_)) => return None,
                Err(error) => {
                    warn!(%error, "nothing more is told about a series");
                    return None;
                }
            },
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

    /// Has a book opened on a thread of its own: it may take long to come, and the
    /// reader may give it up for another.
    fn open(self: &Arc<Self>, request: Request, book: shelf::Key, series: shelf::Key) {
        if let Ok(shelf) = self.shelves.of(book.shelf) {
            shelf.hold(&book.id);
        }
        let (desk, key) = (Arc::clone(self), book.clone());
        let opening = thread::Builder::new().name("opening".to_owned());
        let opening = opening.spawn(move || {
            let pages = desk.pages(&key, &series);
            (desk.tell)(News::Pages(request, key, pages))
        });
        if let Err(error) = opening {
            (self.tell)(News::Pages(request, book, Err(error.into())));
        }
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
        let (latest, failure) = latest(&*shelf, shelf.libraries()?, usize::MAX, 0);
        let latest = latest
            .into_iter()
            .map(|(library, part)| (Some(library), part));
        match failure {
            Some(error) if latest.len() == 0 => Err(error),
            _ => Ok(HomeRows {
                started,
                latest: latest.collect(),
            }),
        }
    }

    /// The series of some genres. Once they are chosen, the others are not asked
    /// for again that day.
    fn genres(&self, id: ShelfId) -> shelf::Result<Vec<(Category, Part)>> {
        let shelf = self.shelves.of(id)?;
        let day = Zoned::now().date();
        let chosen = self.chosen().as_ref().and_then(|it| {
            let is_current = it.shelf == id && it.day == day;
            is_current.then(|| it.chosen.clone())
        });
        if let Some(chosen) = chosen {
            return match latest(&*shelf, chosen, MOST_GENRES, 1) {
                (rows, Some(error)) if rows.is_empty() => Err(error),
                (rows, _) => Ok(rows),
            };
        }
        let mut genres = shelf.genres()?;
        genres.sort_by_cached_key(|genre| {
            Uuid::new_v5(
                &Uuid::NAMESPACE_OID,
                format!("{day} {}", genre.id).as_bytes(),
            )
        });
        genres.truncate(MOST_GENRES_ASKED);
        let (rows, failure) = latest(&*shelf, genres, MOST_GENRES, FEWEST_OF_GENRE);
        match failure {
            Some(error) if rows.is_empty() => Err(error),
            // Others may do the next time.
            Some(_) => Ok(rows),
            None => {
                // A server that is still reading its books may have more soon.
                if !rows.is_empty() {
                    let chosen = rows.iter().map(|(genre, _)| genre.clone()).collect();
                    *self.chosen() = Some(Genres {
                        shelf: id,
                        day,
                        chosen,
                    });
                }
                Ok(rows)
            }
        }
    }

    fn chosen(&self) -> MutexGuard<'_, Option<Genres>> {
        self.genres.lock().unwrap_or_else(PoisonError::into_inner)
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

    /// Writes where the reader is, and what they chose. The books are opened and
    /// closed there too, in the order that the reader does it.
    fn write(self: &Arc<Self>, orders: &Receiver<Order>, marks: &Marks) {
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
                Order::Pages {
                    request,
                    book,
                    series,
                } => {
                    self.open(request, book, series);
                    Ok(())
                }
                Order::Close(book) => {
                    // A server that was signed out of has closed its own.
                    if let Ok(shelf) = self.shelves.of(book.shelf) {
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
