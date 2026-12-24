//! Which page of the application is open, what has the focus on it, and what
//! the reader asks for, without Qt, files or servers.

mod home;
mod typing;

use std::collections::HashMap;

use hearth_controller::buttons::{Button, Repeat};
use hearth_design::navigation::Direction;
use hearth_design::text_entry::Arrangement;

use crate::copies::{Copied, Copy};
use crate::reading::{Beside, Control, Habit, Reading, Wish};
use crate::server::{self, Account, Found, Password};
use crate::shelf::{
    self, Book, Category, CategoryKind, Details, Inside, Pages, Part, Progress, Series, ShelfId,
    Size,
};

pub use home::{About, Featured, Home, Notice, Row, Top};
use home::{Led, notice};
pub use typing::{Asking, Question, Trouble};

/// The shelf of the drives, which is always there.
pub const DRIVES: ShelfId = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Home,
    /// All the series of a library, or those that a search found.
    Grid,
    Series,
    Reading,
    /// The reader types.
    Asking,
    Settings,
}

/// Tells the answers to one question from those to the one before.
pub type Request = u64;

/// What the state asks of the threads.
#[derive(Debug, Clone, PartialEq)]
pub enum Order {
    /// The rows of the home screen that come from this shelf.
    Home(Request, ShelfId),
    /// The rows of the genres of a server, which come after the others.
    Genres(Request, ShelfId),
    /// What the home screen tells of a series.
    About(shelf::Key),
    Part {
        request: Request,
        shelf: ShelfId,
        category: Option<Category>,
        part: usize,
    },
    Search(String),
    Details(Request, shelf::Key),
    /// The pages of a book, and how its series was read last.
    Pages {
        request: Request,
        book: shelf::Key,
        series: shelf::Key,
    },
    Mark(shelf::Key, Progress),
    /// The reader is done with this book.
    Close(shelf::Key),
    /// Says so once all the marks before are made.
    Settle,
    Find {
        request: Request,
        address: String,
    },
    SignIn {
        request: Request,
        found: Found,
        name: String,
        password: Password,
    },
    /// Read from the server of this account from now on.
    Link(Account),
    SignOut,
    /// Keep these books of a series on this device.
    Copy(Details, Vec<shelf::Key>),
    /// Remove these books of a series from it.
    Uncopy(shelf::Key, Vec<shelf::Key>),
    /// Remove all those of this series, whether they are there yet or not.
    UncopySeries(shelf::Key),
    /// Keep what the reader chose for this series.
    Habit(shelf::Key, Habit),
    Keep(Preferences),
}

/// What came of the orders.
#[derive(Debug)]
pub enum News {
    /// A drive came or went.
    Drives,
    Home(Request, ShelfId, shelf::Result<HomeRows>),
    Genres(Request, shelf::Result<Vec<(Category, Part)>>),
    About(shelf::Key, About),
    /// The number of a part, and what it holds.
    Part(Request, usize, shelf::Result<Part>),
    /// What was found, and what is wrong with a shelf that does not answer.
    Search(String, Vec<Series>, Option<shelf::Error>),
    Details(Request, shelf::Result<Inside>),
    Pages(Request, shelf::Key, shelf::Result<(Pages, Habit)>),
    Settled,
    Found(Request, server::Result<Found>),
    SignedIn(Request, server::Result<Account>),
    Linked(ShelfId, Account),
    /// What is kept on this device of the books of a server.
    Copies(ShelfId, Copied),
    /// How far the books are copied that are to be.
    Copying(ShelfId, HashMap<shelf::Key, Copy>),
    /// The size of a page of the book that is read.
    Size(shelf::Key, usize, Size),
}

/// What one shelf brings to the home screen.
#[derive(Debug, Clone, Default)]
pub struct HomeRows {
    pub started: Vec<Book>,
    pub latest: Vec<(Option<Category>, Part)>,
}

/// What the reader chose for all the books.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Preferences {
    /// Whether two pages are side by side where there is room.
    pub pairs: bool,
    pub arrangement: Arrangement,
}

/// What does not answer a press by what it draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    /// There is nothing this way.
    Nudge(Option<Direction>),
    Place(usize),
    Leap(bool),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Subject {
    /// All that a shelf has, or one of its categories.
    Category(ShelfId, Option<Category>),
    Search(String),
}

#[derive(Debug)]
pub struct Grid {
    pub subject: Subject,
    /// The last that asked for its parts.
    request: Request,
    pub series: Vec<Series>,
    /// How many parts of the library are there.
    parts: usize,
    pub waiting: bool,
    pub trouble: Option<Notice>,
    pub focus: usize,
}

#[derive(Debug)]
pub struct SeriesPage {
    /// What is known before the server answers.
    pub series: Series,
    /// The last that asked for its details.
    request: Request,
    pub details: Option<Details>,
    pub trouble: Option<Notice>,
    /// The book that has the focus, or else a button.
    pub focus: Option<usize>,
    /// Which of the buttons: that which reads, or that which keeps the books on
    /// this device.
    pub button: usize,
}

impl SeriesPage {
    /// Whether its books come from a server, and can be kept on this device.
    pub fn has_copies(&self) -> bool {
        let details = self.details.as_ref();
        self.series.key.shelf != DRIVES && details.is_some_and(|it| !it.books.is_empty())
    }
}

/// A question that a dialog asks. Its first button changes nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialog {
    Quit,
    SignOut,
    /// What can be done with the book that has the focus, which may be kept on
    /// this device if it is `on_server`.
    Book {
        on_server: bool,
    },
    /// Whether copies are to be removed from this device: those of the series that
    /// is open, or that of the book that has the focus.
    Removal {
        of_series: bool,
    },
    /// The book cannot be opened, which is all there is to say.
    Unreadable(Unreadable),
}

/// The copies of the books of a series that are left to read, or of all of them
/// once there is none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Copies {
    /// Some were not asked for, or could not be made.
    Missing,
    /// Some are still to come.
    Pending,
    Whole,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unreadable {
    Damaged,
    Unreachable,
    Failed,
}

impl Dialog {
    /// Whether it is about the book that has the focus.
    fn is_about_book(self) -> bool {
        matches!(self, Self::Book { .. } | Self::Removal { of_series: false })
    }

    /// What leads from a button to the one before, and to the one after: they are
    /// one under the other when they are choices, and not an answer.
    fn ways(self) -> (Button, Button) {
        match self {
            Self::Book { .. } => (Button::Up, Button::Down),
            _ => (Button::Left, Button::Right),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    Server,
    Pairs,
}

impl Setting {
    pub const ALL: [Self; 2] = [Self::Server, Self::Pairs];
}

/// Whether it is still to come.
fn is_awaited(copy: Copy) -> bool {
    matches!(copy, Copy::Waiting | Copy::Part(..))
}

/// How many lines [`Button::Previous`] and [`Button::Next`] go over.
const LEAP: usize = 3;

#[derive(Debug)]
pub struct State {
    /// Those that are open, the one that is seen last. Never empty.
    pages: Vec<Page>,
    server: Option<(ShelfId, Account)>,
    preferences: Preferences,
    pub home: Home,
    /// Those that are open, the one that is seen last.
    grids: Vec<Grid>,
    series: Option<SeriesPage>,
    reading: Option<Reading>,
    /// The book that is to be read once its pages are known.
    opening: Option<(Request, Book)>,
    /// The last that was made of a server.
    request: Request,
    asking: Option<Asking>,
    pub setting: usize,
    dialog: Option<(Dialog, usize)>,
    /// How many cards are side by side on the page that is seen.
    columns: usize,
    screen: (f64, f64),
    has_left: bool,
    orders: Vec<Order>,
    signs: Vec<Sign>,
    /// Changes with what the pages hold, and not with the focus.
    edition: i32,
}

impl State {
    pub fn new(server: Option<(ShelfId, Account)>, preferences: Preferences) -> Self {
        let mut state = Self {
            pages: vec![Page::Home],
            server,
            preferences,
            home: Home::default(),
            grids: Vec::new(),
            series: None,
            reading: None,
            opening: None,
            request: 0,
            asking: None,
            setting: 0,
            dialog: None,
            columns: 1,
            screen: (1920.0, 1080.0),
            has_left: false,
            orders: Vec::new(),
            signs: Vec::new(),
            edition: 0,
        };
        state.load_home();
        state.home.arrange(&state.shelves());
        state
    }

    pub fn page(&self) -> Page {
        self.pages.last().copied().unwrap_or(Page::Home)
    }

    pub fn server(&self) -> Option<&Account> {
        self.server.as_ref().map(|(_, account)| account)
    }

    pub fn preferences(&self) -> Preferences {
        self.preferences
    }

    pub fn grid(&self) -> Option<&Grid> {
        self.grids.last()
    }

    pub fn series(&self) -> Option<&SeriesPage> {
        self.series.as_ref()
    }

    pub fn reading(&self) -> Option<&Reading> {
        self.reading.as_ref()
    }

    /// Whether there may be more on the home screen in a moment.
    pub fn is_home_awaited(&self) -> bool {
        !self.home.awaited.is_empty()
    }

    /// Whether a book is about to be read.
    pub fn is_opening(&self) -> bool {
        self.opening.is_some()
    }

    pub fn asking(&self) -> Option<&Asking> {
        self.asking.as_ref()
    }

    /// The dialog over the page, and the button that has the focus.
    pub fn dialog(&self) -> Option<(Dialog, usize)> {
        self.dialog
    }

    pub fn is_typing(&self) -> bool {
        self.page() == Page::Asking && self.dialog.is_none()
    }

    pub fn has_left(&self) -> bool {
        self.has_left
    }

    pub fn edition(&self) -> i32 {
        self.edition
    }

    pub fn take_orders(&mut self) -> Vec<Order> {
        std::mem::take(&mut self.orders)
    }

    pub fn take_signs(&mut self) -> Vec<Sign> {
        std::mem::take(&mut self.signs)
    }

    /// The next book of the series, or the one before.
    pub fn beside(&self, beside: Beside) -> Option<&Book> {
        let books = &self.series.as_ref()?.details.as_ref()?.books;
        let key = &self.reading.as_ref()?.book.key;
        let index = books.iter().position(|book| book.key == *key)?;
        let index = match beside {
            Beside::Previous => index.checked_sub(1),
            Beside::Next => index.checked_add(1),
        };
        books.get(index?)
    }

    fn shelves(&self) -> Vec<ShelfId> {
        let server = self.server.iter().map(|(shelf, _)| *shelf);
        server.chain([DRIVES]).collect()
    }

    // What arrives.

    fn is_server(&self, shelf: ShelfId) -> bool {
        self.server.as_ref().is_some_and(|(id, _)| *id == shelf)
    }

    fn load_home(&mut self) {
        for shelf in self.shelves() {
            self.load_row(shelf);
        }
    }

    fn load_row(&mut self, shelf: ShelfId) {
        let request = self.next_request();
        self.home.awaited.insert(shelf, request);
        self.orders.push(Order::Home(request, shelf));
    }

    /// Asks again for the series that is open.
    fn load_details(&mut self) {
        let request = self.next_request();
        if let Some(page) = &mut self.series {
            page.request = request;
            let key = page.series.key.clone();
            self.orders.push(Order::Details(request, key));
        }
    }

    pub fn learn(&mut self, news: News) {
        self.edition = self.edition.wrapping_add(1);
        match news {
            News::Drives => {
                self.load_row(DRIVES);
                self.load_drives();
            }
            News::Home(request, shelf, brought) => self.learn_home(request, shelf, brought),
            News::Part(request, part, result) => self.learn_part(request, part, result),
            News::Search(words, found, failure) => {
                if let Some(grid) = self.grids.last_mut()
                    && grid.subject == Subject::Search(words)
                {
                    grid.waiting = false;
                    grid.series = found;
                    grid.trouble = failure.as_ref().map(notice);
                }
            }
            News::Genres(request, genres) => {
                let asked = self.home.genres_asked.map(|(request, _)| request);
                if asked == Some(request) {
                    match genres {
                        Ok(genres) => self.home.genres = genres,
                        // They are asked for again with the rest.
                        Err(_) => self.home.genres_asked = None,
                    }
                    self.home.arrange(&self.shelves());
                }
            }
            News::About(series, about) => {
                let told = self.home.told.entry(series).or_default();
                told.about = Some(about);
            }
            News::Details(request, details) => self.learn_details(request, details),
            News::Pages(request, key, pages) => self.learn_pages(request, &key, pages),
            News::Settled => {
                if self.page() != Page::Reading {
                    self.load_home();
                    self.load_details();
                }
            }
            News::Found(request, found) => self.learn_found(request, found),
            News::SignedIn(request, account) => self.learn_account(request, account),
            News::Linked(shelf, account) => self.link(shelf, account),
            News::Copies(shelf, copied) => {
                if self.is_server(shelf) {
                    self.home.copied = copied;
                    self.home.arrange(&self.shelves());
                }
            }
            News::Copying(shelf, states) => {
                if self.is_server(shelf) {
                    self.home.copied.states = states;
                }
            }
            News::Size(book, page, size) => {
                if let Some(reading) = &mut self.reading
                    && reading.book.key == book
                {
                    reading.learn(page, size);
                }
            }
        }
        self.obey_reading();
    }

    /// The focus rests where it is on the home screen: there is time to tell more
    /// about it.
    pub fn rest(&mut self) {
        let featured = self.home.featured().map(|it| it.series().clone());
        if let Some(series) = featured {
            let told = self.home.told.entry(series.clone()).or_default();
            if !std::mem::replace(&mut told.is_asked, true) {
                self.orders.push(Order::About(series));
            }
        }
    }

    /// Asks again for all that the drives have, where it is shown.
    fn load_drives(&mut self) {
        let subject = Subject::Category(DRIVES, None);
        let request = self.next_request();
        for grid in self.grids.iter_mut().filter(|it| it.subject == subject) {
            (grid.request, grid.parts, grid.waiting) = (request, 0, true);
            self.orders.push(Order::Part {
                request,
                shelf: DRIVES,
                category: None,
                part: 0,
            });
        }
    }

    fn learn_home(&mut self, request: Request, shelf: ShelfId, brought: shelf::Result<HomeRows>) {
        if self.home.awaited.get(&shelf) != Some(&request) {
            return;
        }
        self.home.awaited.remove(&shelf);
        let trouble = match brought {
            Ok(rows) => {
                self.home.brought.insert(shelf, rows);
                let today = jiff::Zoned::now().date();
                let is_asked = self.home.genres_asked.is_some_and(|(_, day)| day == today);
                if shelf != DRIVES && !is_asked {
                    let request = self.next_request();
                    self.home.genres_asked = Some((request, today));
                    self.orders.push(Order::Genres(request, shelf));
                }
                // It may tell otherwise now.
                let told = self.home.told.iter_mut();
                let its_own = told.filter(|(key, _)| key.shelf == shelf);
                its_own.for_each(|(_, told)| told.is_asked = false);
                None
            }
            // What it brought before is still there to see.
            Err(error) => Some(notice(&error)),
        };
        if shelf != DRIVES {
            self.home.trouble = trouble;
        }
        self.home.arrange(&self.shelves());
    }

    fn learn_part(&mut self, request: Request, part: usize, result: shelf::Result<Part>) {
        // One that is under others is seen again.
        let awaits = |grid: &&mut Grid| grid.request == request;
        let Some(grid) = self.grids.iter_mut().find(awaits) else {
            return;
        };
        match result {
            Ok(listed) => {
                // The drives may have changed since they were asked before.
                let before = if part == 0 {
                    std::mem::take(&mut grid.series)
                } else {
                    Vec::new()
                };
                grid.parts = part + 1;
                // A server that has nothing more to say may not say so.
                grid.waiting = listed.more && !listed.series.is_empty();
                grid.series.extend(listed.series);
                // The focus stays on its series, whatever comes around it.
                let held = before.get(grid.focus);
                let same = held.and_then(|held| {
                    let mut series = grid.series.iter();
                    series.position(|one| one.key == held.key)
                });
                let last = grid.series.len().saturating_sub(1);
                grid.focus = same.unwrap_or(grid.focus.min(last));
                if grid.waiting
                    && let Subject::Category(shelf, category) = grid.subject.clone()
                {
                    self.orders.push(Order::Part {
                        request,
                        shelf,
                        category,
                        part: grid.parts,
                    });
                }
            }
            Err(error) => {
                grid.waiting = false;
                grid.trouble = Some(notice(&error));
            }
        }
    }

    fn learn_details(&mut self, request: Request, inside: shelf::Result<Inside>) {
        let page = self.series.as_mut();
        let Some(page) = page.filter(|page| page.request == request) else {
            return;
        };
        match inside {
            // What was taken for a series is a library.
            Ok(Inside::Series(name))
                if page.details.is_none() && self.opening.is_none() && self.reading.is_none() =>
            {
                let shelf::Key { shelf, id } = page.series.key.clone();
                let kind = CategoryKind::Library;
                self.go_back();
                self.open_category(shelf, Some(Category { kind, id, name }));
            }
            Ok(Inside::Books(details)) => {
                // The focus stays on its book, whatever comes around it.
                let before = page.details.as_ref().map_or(&[][..], |it| &it.books);
                let held = page.focus.and_then(|focus| before.get(focus));
                let same = held.and_then(|held| {
                    let mut books = details.books.iter();
                    books.position(|book| book.key == held.key)
                });
                let last = details.books.len().checked_sub(1);
                if page.focus.is_some() && same.is_none() {
                    self.dialog.take_if(|(dialog, _)| dialog.is_about_book());
                }
                page.focus = same.or(page.focus.and_then(|focus| Some(focus.min(last?))));
                page.series = details.series.clone();
                page.trouble = None;
                self.home.renew(&page.series);
                page.details = Some(details);
                self.home.arrange(&self.shelves());
                self.link_books();
            }
            // What is there already stays to be seen.
            Err(error) if page.details.is_none() => page.trouble = Some(notice(&error)),
            Ok(Inside::Series(_)) | Err(_) => {}
        }
    }

    /// Tells the book that is read which are beside it.
    fn link_books(&mut self) {
        let has_previous = self.beside(Beside::Previous).is_some();
        let has_next = self.beside(Beside::Next).is_some();
        if let Some(reading) = &mut self.reading {
            (reading.has_previous, reading.has_next) = (has_previous, has_next);
        }
    }

    fn learn_pages(
        &mut self,
        request: Request,
        key: &shelf::Key,
        pages: shelf::Result<(Pages, Habit)>,
    ) {
        let Some((_, book)) = self.opening.take_if(|(last, _)| *last == request) else {
            let reading = self.reading.as_ref().map(|reading| &reading.book);
            let mut held = reading
                .into_iter()
                .chain(self.opening.iter().map(|it| &it.1));
            // The reader gave it up, and may have opened it again since.
            if held.all(|book| book.key != *key) {
                self.orders.push(Order::Close(key.clone()));
            }
            return;
        };
        let (pages, habit) = match pages {
            Ok((pages, habit)) if !pages.sizes.is_empty() => (pages, habit),
            Ok(_) => {
                self.end_opening(book);
                return self.ask(Dialog::Unreadable(Unreadable::Damaged));
            }
            Err(error) => {
                self.end_opening(book);
                return self.ask(Dialog::Unreadable(match error {
                    shelf::Error::Damaged(_) => Unreadable::Damaged,
                    shelf::Error::Server(server::Error::Unreachable(_)) => Unreadable::Unreachable,
                    _ => Unreadable::Failed,
                }));
            }
        };
        let details = self.series.as_ref().and_then(|page| page.details.as_ref());
        let flow = details.and_then(|details| details.flow);
        let before = self.reading.take().map(|reading| reading.book.key);
        if let Some(before) = before.filter(|before| *before != book.key) {
            self.orders.push(Order::Close(before));
        }
        self.reading = Some(Reading::new(
            book,
            pages,
            flow,
            habit,
            self.preferences.pairs,
            self.screen,
        ));
        self.link_books();
        if self.page() != Page::Reading {
            self.pages.push(Page::Reading);
        }
    }

    fn give_up_book(&mut self) {
        if let Some((_, book)) = self.opening.take() {
            self.end_opening(book);
        }
    }

    /// The book does not come.
    fn end_opening(&mut self, book: Book) {
        self.orders.push(Order::Close(book.key));
        // What its series is may have been told meanwhile, to no use.
        if self.series.as_ref().is_some_and(|it| it.details.is_none()) {
            self.load_details();
        }
    }

    fn forget_server(&mut self) {
        if let Some((shelf, _)) = self.server.take() {
            self.home.brought.remove(&shelf);
            self.home.awaited.remove(&shelf);
            self.home.told.retain(|key, _| key.shelf != shelf);
        }
        self.home.trouble = None;
        self.home.genres = Vec::new();
        self.home.genres_asked = None;
        self.home.copied = Copied::default();
    }

    // What the reader does.

    pub fn press(&mut self, button: Button) {
        if let Some((dialog, focus)) = self.dialog {
            return self.press_dialog(dialog, focus, button);
        }
        if self.opening.is_some() {
            // Only the last choice is taken back.
            if button == Button::Back {
                self.give_up_book();
            }
            return;
        }
        match self.page() {
            Page::Home => self.press_home(button),
            Page::Grid => self.press_grid(button),
            Page::Series => self.press_series(button),
            Page::Reading => {
                if let Some(reading) = &mut self.reading {
                    reading.press(button);
                }
                self.obey_reading();
            }
            Page::Settings => self.press_settings(button),
            Page::Asking => {}
        }
    }

    /// A press that a button held down repeats.
    pub fn repeat(&mut self, repeat: Repeat) {
        match &mut self.reading {
            Some(reading) if self.dialog.is_none() && self.opening.is_none() => {
                reading.repeat(repeat);
                self.obey_reading();
            }
            _ => self.press(repeat.button),
        }
    }

    /// The button is up.
    pub fn release(&mut self, button: Button) {
        if let Some(reading) = &mut self.reading {
            reading.release(button);
        }
    }

    pub fn resize(&mut self, screen: (f64, f64)) {
        self.screen = screen;
        self.with_reading(|reading| reading.resize(screen));
    }

    pub fn set_columns(&mut self, columns: usize) {
        self.columns = columns.max(1);
    }

    /// Does something with the pages, if a book is read and nothing is over it.
    pub fn with_reading(&mut self, act: impl FnOnce(&mut Reading)) {
        if self.dialog.is_none()
            && self.opening.is_none()
            && let Some(reading) = &mut self.reading
        {
            act(reading);
            self.obey_reading();
        }
    }

    /// A finger touched an element: the cards by their row and column, and the
    /// buttons of what is over the page by their column.
    pub fn choose(&mut self, row: usize, column: usize) {
        if let Some((dialog, _)) = self.dialog {
            if column < self.answers(dialog) {
                self.dialog = Some((dialog, column));
                self.press(Button::Confirm);
            }
            return;
        }
        if self.opening.is_some() {
            return;
        }
        match self.page() {
            Page::Home => {
                let home = &mut self.home;
                match row.checked_sub(1) {
                    None if column < home.tops.len() => (home.row, home.top) = (None, column),
                    Some(row) if home.rows.get(row).is_some_and(|it| column < it.len()) => {
                        home.row = Some(row);
                        home.columns[row] = column;
                    }
                    _ => return,
                }
                self.press(Button::Confirm);
            }
            Page::Grid => {
                if let Some(grid) = self.grids.last_mut()
                    && column < grid.series.len()
                {
                    grid.focus = column;
                    self.press(Button::Confirm);
                }
            }
            Page::Series => {
                if let Some(page) = &mut self.series {
                    let books = page.details.as_ref().map_or(0, |it| it.books.len());
                    if row > 0 && column >= books {
                        return;
                    }
                    page.focus = (row > 0).then_some(column);
                    if row == 0 {
                        page.button = column;
                    }
                    self.press(Button::Confirm);
                }
            }
            Page::Settings => {
                if row < Setting::ALL.len() {
                    self.setting = row;
                    self.press(Button::Confirm);
                }
            }
            Page::Reading => self.with_reading(|reading| {
                if reading.has_ended() && column == 0 {
                    reading.go_on();
                } else if reading.has_ended() {
                    reading.leave();
                } else if let Some(control) = reading.buttons().get(column) {
                    reading.act(*control);
                }
            }),
            Page::Asking => {}
        }
    }

    /// A finger touched the button that goes back, which is only there when
    /// the reader can see it.
    pub fn choose_back(&mut self) {
        match self.page() {
            _ if self.opening.is_some() => self.give_up_book(),
            Page::Reading => self.with_reading(Reading::leave),
            Page::Home | Page::Asking => {}
            _ => self.press(Button::Back),
        }
    }

    /// A finger was left on a book: what can be done with it is shown.
    pub fn choose_long(&mut self, column: usize) {
        if self.page() == Page::Series && self.dialog.is_none() && self.opening.is_none() {
            if let Some(page) = &mut self.series {
                page.focus = Some(column);
            }
            self.press(Button::Menu);
        }
    }

    fn obey_reading(&mut self) {
        let Some(reading) = &mut self.reading else {
            return;
        };
        let book = reading.book.key.clone();
        let series = reading.book.series.clone();
        for wish in reading.take_wishes() {
            match wish {
                Wish::Mark(progress) => {
                    self.note(&book, progress);
                    self.orders.push(Order::Mark(book.clone(), progress));
                }
                Wish::Keep(habit) => self.orders.push(Order::Habit(series.clone(), habit)),
                Wish::Open(beside) => {
                    if let Some(book) = self.beside(beside).cloned() {
                        self.open(book);
                    }
                }
                Wish::Leave => return self.close_book(),
                Wish::Nudge(direction) => self.signs.push(Sign::Nudge(Some(direction))),
                Wish::Place(page) => self.signs.push(Sign::Place(page)),
                Wish::Leap(down) => self.signs.push(Sign::Leap(down)),
            }
        }
    }

    /// Remembers it on the page of the series, before the server does.
    fn note(&mut self, key: &shelf::Key, progress: Progress) {
        let details = self.series.as_mut().and_then(|page| page.details.as_mut());
        let books = details.map(|details| &mut details.books);
        if let Some(book) = books.and_then(|books| books.iter_mut().find(|it| it.key == *key)) {
            book.progress = progress;
            self.edition = self.edition.wrapping_add(1);
        }
    }

    fn close_book(&mut self) {
        let Some(reading) = self.reading.take() else {
            return;
        };
        self.pages.retain(|page| *page != Page::Reading);
        // On what comes next, whatever was opened.
        if let Some(page) = &mut self.series {
            page.focus = None;
            page.button = 0;
        }
        if self.page() == Page::Home {
            self.home.led = Led::Rows;
            self.home.row = self.home.rows.first().map(|_| 0);
            if let Some(column) = self.home.columns.first_mut() {
                *column = 0;
            }
        }
        self.edition = self.edition.wrapping_add(1);
        self.orders.push(Order::Close(reading.book.key));
        self.orders.push(Order::Settle);
    }

    fn open(&mut self, book: Book) {
        let request = self.next_request();
        self.orders.push(Order::Pages {
            request,
            book: book.key.clone(),
            series: book.series.clone(),
        });
        self.opening = Some((request, book));
    }

    fn open_series(&mut self, series: Series) {
        self.series = Some(SeriesPage {
            series,
            request: 0,
            details: None,
            trouble: None,
            focus: None,
            button: 0,
        });
        self.load_details();
        self.edition = self.edition.wrapping_add(1);
        self.pages.push(Page::Series);
    }

    fn nudge(&mut self, button: Button) {
        let direction = match button {
            Button::Up => Direction::Up,
            Button::Down => Direction::Down,
            Button::Left => Direction::Left,
            Button::Right => Direction::Right,
            _ => return,
        };
        self.signs.push(Sign::Nudge(Some(direction)));
    }

    fn go_back(&mut self) {
        match self.pages.pop() {
            Some(Page::Grid) => {
                self.grids.pop();
            }
            Some(Page::Series) => self.series = None,
            Some(Page::Asking) => self.asking = None,
            _ => {}
        }
        if self.pages.is_empty() {
            self.pages.push(Page::Home);
        }
        self.edition = self.edition.wrapping_add(1);
    }

    fn press_home(&mut self, button: Button) {
        let home = &mut self.home;
        let Some(row) = home.row else {
            match button {
                Button::Left if home.top > 0 => (home.led, home.top) = (Led::Top, home.top - 1),
                Button::Right if home.top + 1 < home.tops.len() => {
                    (home.led, home.top) = (Led::Top, home.top + 1);
                }
                Button::Down if !home.rows.is_empty() => {
                    (home.led, home.row) = (Led::Rows, Some(0));
                }
                Button::Confirm => self.press_top(),
                Button::Back => self.ask(Dialog::Quit),
                _ => self.nudge(button),
            }
            return;
        };
        home.led = Led::Rows;
        let column = home.columns[row];
        match button {
            Button::Up if row == 0 => (home.led, home.row) = (Led::Top, None),
            Button::Up => home.row = Some(row - 1),
            Button::Down if row + 1 < home.rows.len() => home.row = Some(row + 1),
            Button::Previous if row > 0 => home.row = Some(row.saturating_sub(LEAP)),
            Button::Next if row + 1 < home.rows.len() => {
                home.row = Some((row + LEAP).min(home.rows.len() - 1));
            }
            Button::Left if column > 0 => home.columns[row] -= 1,
            Button::Right if column + 1 < home.rows[row].len() => home.columns[row] += 1,
            Button::Confirm => self.open_card(row, column),
            Button::Back => self.ask(Dialog::Quit),
            _ => self.nudge(button),
        }
    }

    fn press_top(&mut self) {
        match self.home.tops[self.home.top].clone() {
            Top::Category(shelf, category) => self.open_category(shelf, category),
            Top::Search => self.ask_text(Question::Search),
            Top::Settings => {
                self.setting = 0;
                self.pages.push(Page::Settings);
            }
            Top::Quit => self.ask(Dialog::Quit),
        }
    }

    fn open_card(&mut self, row: usize, column: usize) {
        match &self.home.rows[row] {
            Row::Started(books) => {
                let book = books[column].clone();
                // The books beside it, and which way it is read.
                self.open_series(Series {
                    key: book.series.clone(),
                    title: book.series_title.clone(),
                    unread: None,
                });
                self.open(book);
            }
            Row::Copies(series) => {
                let series = series[column].clone();
                self.open_series(series);
            }
            Row::Latest(shelf, category, part) => match part.series.get(column) {
                Some(series) => {
                    let series = series.clone();
                    self.open_series(series);
                }
                None => {
                    let (shelf, category) = (*shelf, category.clone());
                    self.open_category(shelf, category);
                }
            },
            Row::Notice(Notice::Link | Notice::SignInAgain) => self.ask_text(Question::Address),
            Row::Notice(Notice::Unreachable | Notice::Failed) => {
                self.home.trouble = None;
                self.load_home();
                self.home.arrange(&self.shelves());
                self.edition = self.edition.wrapping_add(1);
            }
        }
    }

    fn open_category(&mut self, shelf: ShelfId, category: Option<Category>) {
        let request = self.open_grid(Subject::Category(shelf, category.clone()));
        self.orders.push(Order::Part {
            request,
            shelf,
            category,
            part: 0,
        });
    }

    /// Leaves its series to be asked for.
    fn open_grid(&mut self, subject: Subject) -> Request {
        let request = self.next_request();
        self.grids.push(Grid {
            subject,
            request,
            series: Vec::new(),
            parts: 0,
            waiting: true,
            trouble: None,
            focus: 0,
        });
        self.edition = self.edition.wrapping_add(1);
        self.pages.push(Page::Grid);
        request
    }

    fn press_grid(&mut self, button: Button) {
        let columns = self.columns;
        let Some(grid) = self.grids.last_mut() else {
            return;
        };
        if button == Button::Back {
            return self.go_back();
        }
        if button == Button::Confirm {
            if let Some(series) = grid.series.get(grid.focus).cloned() {
                self.open_series(series);
            }
            return;
        }
        match walk(grid.focus, grid.series.len(), columns, button) {
            Some(focus) => grid.focus = focus,
            None => self.nudge(button),
        }
    }

    fn press_series(&mut self, button: Button) {
        let columns = self.columns;
        let Some(page) = &mut self.series else {
            return;
        };
        if button == Button::Back {
            return self.go_back();
        }
        let Some(details) = &page.details else {
            return;
        };
        let count = details.books.len();
        let has_copies = page.has_copies();
        match (button, page.focus) {
            (Button::Confirm, None) if page.button == 1 => self.toggle_copies(),
            (Button::Right, None) if page.button == 0 && has_copies => page.button = 1,
            (Button::Left, None) if page.button == 1 => page.button = 0,
            (Button::Menu, Some(focus)) if focus < count => {
                self.ask(Dialog::Book {
                    on_server: has_copies,
                });
            }
            (Button::Confirm, focus) => {
                let index = focus.or_else(|| details.next());
                if let Some(book) = index.and_then(|index| details.books.get(index)) {
                    let book = book.clone();
                    self.open(book);
                }
            }
            (Button::Down, None) if count > 0 => page.focus = Some(0),
            (Button::Up, Some(focus)) if focus < columns => page.focus = None,
            (_, Some(focus)) => match walk(focus, count, columns, button) {
                Some(focus) => page.focus = Some(focus),
                None => self.nudge(button),
            },
            _ => self.nudge(button),
        }
    }

    fn book_with_focus(&self) -> Option<shelf::Key> {
        let page = self.series.as_ref()?;
        let book = page.details.as_ref()?.books.get(page.focus?)?;
        Some(book.key.clone())
    }

    /// How far a book is copied to this device, if it is to be.
    pub fn copy(&self, book: &shelf::Key) -> Option<Copy> {
        self.home.copied.states.get(book).copied()
    }

    /// The books of the series that is open which are to be copied yet: those that
    /// are left to read, or all of them once there is none.
    fn to_copy(&self) -> Vec<shelf::Key> {
        let details = self.series.as_ref().and_then(|page| page.details.as_ref());
        let books = details.map_or(&[][..], |details| &details.books);
        let is_all_read = books.iter().all(|book| book.progress.finished);
        let wanted = books
            .iter()
            .filter(|book| is_all_read || !book.progress.finished);
        let left = wanted.filter(|book| matches!(self.copy(&book.key), None | Some(Copy::Failed)));
        left.map(|book| book.key.clone()).collect()
    }

    /// The books of the series that is open which have a copy like this.
    fn copied(&self, is_like: impl Fn(Copy) -> bool) -> Vec<shelf::Key> {
        let details = self.series.as_ref().and_then(|page| page.details.as_ref());
        let keys = details.into_iter().flat_map(|details| &details.books);
        let copied = keys.filter(|book| self.copy(&book.key).is_some_and(&is_like));
        copied.map(|book| book.key.clone()).collect()
    }

    /// Of the series that is open.
    pub fn copies(&self) -> Copies {
        if !self.to_copy().is_empty() {
            Copies::Missing
        } else if !self.copied(is_awaited).is_empty() {
            Copies::Pending
        } else {
            Copies::Whole
        }
    }

    /// How many books of the series that is open are whole on this device.
    pub fn whole_copies(&self) -> usize {
        self.copied(|copy| copy == Copy::Whole).len()
    }

    /// Copies the series to this device, gives up what is not there yet, or asks
    /// whether to remove it.
    fn toggle_copies(&mut self) {
        match self.copies() {
            Copies::Missing => self.copy_books(self.to_copy()),
            Copies::Pending => self.uncopy(self.copied(is_awaited)),
            Copies::Whole => self.ask(Dialog::Removal { of_series: true }),
        }
    }

    fn toggle_copy(&mut self, book: shelf::Key) {
        match self.copy(&book) {
            None => self.copy_books(vec![book]),
            Some(Copy::Whole) => self.ask(Dialog::Removal { of_series: false }),
            Some(_) => self.uncopy(vec![book]),
        }
    }

    fn copy_books(&mut self, books: Vec<shelf::Key>) {
        let details = self.series.as_ref().and_then(|page| page.details.clone());
        if let Some(details) = details {
            let states = &mut self.home.copied.states;
            states.extend(books.iter().map(|book| (book.clone(), Copy::Waiting)));
            self.home.copied.lacks_room = false;
            self.orders.push(Order::Copy(details, books));
            self.edition = self.edition.wrapping_add(1);
        }
    }

    fn uncopy_series(&mut self) {
        if let Some(page) = &self.series {
            let books = page.details.iter().flat_map(|details| &details.books);
            for book in books {
                self.home.copied.states.remove(&book.key);
            }
            let series = page.series.key.clone();
            self.orders.push(Order::UncopySeries(series));
            self.edition = self.edition.wrapping_add(1);
        }
    }

    /// Whether books of the series that is open wait for more room on this device.
    pub fn lacks_room(&self) -> bool {
        let details = self.series.as_ref().and_then(|page| page.details.as_ref());
        let mut books = details.into_iter().flat_map(|details| &details.books);
        let is_awaited = |book: &Book| self.copy(&book.key).is_some_and(is_awaited);
        self.home.copied.lacks_room && books.any(is_awaited)
    }

    fn uncopy(&mut self, books: Vec<shelf::Key>) {
        if let Some(page) = &self.series {
            for book in &books {
                self.home.copied.states.remove(book);
            }
            let series = page.series.key.clone();
            self.orders.push(Order::Uncopy(series, books));
            self.edition = self.edition.wrapping_add(1);
        }
    }

    /// Marks a book as read, or takes the mark off.
    fn toggle_read(&mut self, index: usize) {
        let details = self.series.as_ref().and_then(|page| page.details.as_ref());
        let Some(book) = details.and_then(|details| details.books.get(index)) else {
            return;
        };
        let key = book.key.clone();
        let progress = if book.progress.finished {
            Progress::default()
        } else {
            Progress {
                page: book.pages.saturating_sub(1),
                finished: true,
                at: Some(jiff::Timestamp::now()),
            }
        };
        self.note(&key, progress);
        self.orders.push(Order::Mark(key, progress));
        self.orders.push(Order::Settle);
    }

    fn press_settings(&mut self, button: Button) {
        match button {
            Button::Up if self.setting > 0 => self.setting -= 1,
            Button::Down if self.setting + 1 < Setting::ALL.len() => self.setting += 1,
            Button::Back => self.go_back(),
            Button::Confirm => match Setting::ALL[self.setting] {
                Setting::Server if self.server.is_some() => self.ask(Dialog::SignOut),
                Setting::Server => self.ask_text(Question::Address),
                Setting::Pairs => {
                    self.preferences.pairs = !self.preferences.pairs;
                    self.orders.push(Order::Keep(self.preferences));
                }
            },
            _ => self.nudge(button),
        }
    }

    // What stands over the page.

    fn ask(&mut self, dialog: Dialog) {
        self.dialog = Some((dialog, 0));
    }

    /// The copy of a book that failed can be removed, or tried again.
    fn answers(&self, dialog: Dialog) -> usize {
        let is_failed = || {
            let copy = self.book_with_focus().and_then(|book| self.copy(&book));
            copy == Some(Copy::Failed)
        };
        match dialog {
            Dialog::Quit | Dialog::SignOut | Dialog::Removal { .. } => 2,
            Dialog::Book { on_server: true } => 3 + usize::from(is_failed()),
            Dialog::Book { on_server: false } => 2,
            Dialog::Unreadable(_) => 1,
        }
    }

    fn press_dialog(&mut self, dialog: Dialog, focus: usize, button: Button) {
        let (before, after) = dialog.ways();
        match button {
            _ if button == before && focus > 0 => self.dialog = Some((dialog, focus - 1)),
            _ if button == after && focus + 1 < self.answers(dialog) => {
                self.dialog = Some((dialog, focus + 1));
            }
            Button::Back => self.dialog = None,
            Button::Confirm => {
                self.dialog = None;
                match dialog {
                    Dialog::Quit if focus == 1 => self.has_left = true,
                    Dialog::SignOut if focus == 1 => {
                        self.forget_server();
                        self.home.arrange(&self.shelves());
                        self.edition = self.edition.wrapping_add(1);
                        self.orders.push(Order::SignOut);
                    }
                    Dialog::Removal { of_series: true } if focus == 1 => self.uncopy_series(),
                    Dialog::Removal { of_series: false } if focus == 1 => {
                        self.uncopy(self.book_with_focus().into_iter().collect());
                    }
                    Dialog::Book { .. } => {
                        let index = self.series.as_ref().and_then(|page| page.focus);
                        match (index, self.book_with_focus(), focus) {
                            (Some(index), _, 1) => self.toggle_read(index),
                            (_, Some(book), 2) => self.toggle_copy(book),
                            (_, Some(book), 3) => self.copy_books(vec![book]),
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
            _ => self.nudge(button),
        }
    }

    /// What has the focus among the controls of the pages, by its column.
    pub fn control_column(&self) -> Option<usize> {
        let reading = self.reading.as_ref()?;
        let control = reading.control()?;
        if control == Control::Position {
            return None;
        }
        reading.buttons().iter().position(|it| *it == control)
    }
}

/// Where a direction leads in a grid of `count` cards.
fn walk(focus: usize, count: usize, columns: usize, button: Button) -> Option<usize> {
    let last = count.checked_sub(1)?;
    let next = match button {
        Button::Left if !focus.is_multiple_of(columns) => focus - 1,
        Button::Right if focus % columns + 1 < columns => focus + 1,
        Button::Up | Button::Previous => {
            let rows = if button == Button::Up { 1 } else { 3 };
            focus.checked_sub(rows * columns).or_else(|| {
                (button == Button::Previous && focus >= columns).then_some(focus % columns)
            })?
        }
        // From above the last row, which may be shorter.
        Button::Down if focus / columns < last / columns => (focus + columns).min(last),
        Button::Next if focus / columns < last / columns => (focus + LEAP * columns).min(last),
        _ => return None,
    };
    (next <= last).then_some(next)
}

#[cfg(test)]
mod tests;
