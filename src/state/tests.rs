use hearth_design::text_entry::{Button as Key, Input};
use serde_json::json;

use super::*;
use crate::naming::{Kind, Name};
use crate::shelf::Key as Id;

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

const SERVER: ShelfId = 1;
const PREFERENCES: Preferences = Preferences {
    pairs: true,
    arrangement: Arrangement::Qwerty,
};

fn id(shelf: ShelfId, id: &str) -> Id {
    Id {
        shelf,
        id: id.to_owned(),
    }
}

fn series(shelf: ShelfId, name: &str) -> Series {
    Series {
        key: id(shelf, name),
        title: name.to_owned(),
        unread: None,
    }
}

fn book(number: usize) -> Book {
    Book {
        key: id(DRIVES, &format!("Blake {number}")),
        series: id(DRIVES, "Blake"),
        series_title: "Blake".to_owned(),
        name: Name {
            kind: Kind::Volume,
            number: number.to_string(),
            title: String::new(),
        },
        pages: 4,
        progress: Progress::default(),
    }
}

fn library(name: &str) -> Category {
    Category {
        kind: CategoryKind::Library,
        id: name.to_owned(),
        name: name.to_owned(),
    }
}

fn row(library: Option<Category>, series: Vec<Series>, more: bool) -> (Option<Category>, Part) {
    (library, Part { series, more })
}

fn account() -> std::result::Result<Account, serde_json::Error> {
    serde_json::from_value(json!({
        "kind": "komga",
        "address": "http://example.org",
        "name": "reader",
        "key": "key",
    }))
}

/// The answer to the last question about a shelf, which may be asked first.
fn bring(state: &mut State, shelf: ShelfId, rows: shelf::Result<HomeRows>) {
    if !state.home.awaited.contains_key(&shelf) {
        state.load_row(shelf);
    }
    let request = state.home.awaited[&shelf];
    state.learn(News::Home(request, shelf, rows));
}

/// What both shelves were just asked.
fn homes(state: &State) -> [Order; 2] {
    let last = state.request;
    [Order::Home(last - 1, SERVER), Order::Home(last, DRIVES)]
}

/// The answer about the series that is open.
fn describe(state: &mut State, details: shelf::Result<Details>) {
    let request = state.series.as_ref().map_or(0, |page| page.request);
    state.learn(News::Details(request, details.map(Inside::Books)));
}

/// A drive with two series, on the home screen.
fn state() -> State {
    let mut state = State::new(None, PREFERENCES);
    let all = vec![series(DRIVES, "Alone"), series(DRIVES, "Blake")];
    bring(
        &mut state,
        DRIVES,
        Ok(HomeRows {
            started: Vec::new(),
            latest: vec![row(None, all, false)],
        }),
    );
    state.take_orders();
    state
}

/// The first of the three books of a series is read.
fn reading() -> State {
    let mut state = state();
    state.choose(1, 1);
    describe(
        &mut state,
        Ok(Details {
            series: series(DRIVES, "Blake"),
            authors: Vec::new(),
            genres: Vec::new(),
            summary: String::new(),
            flow: None,
            books: (1..=3).map(book).collect(),
        }),
    );
    state.choose(0, 0);
    open(&mut state, 1);
    state
}

fn open(state: &mut State, number: usize) {
    let size = Size {
        width: 1000,
        height: 1500,
    };
    let pages = Pages {
        sizes: vec![Some(size); 4],
        flow: None,
        version: None,
    };
    learn_pages(state, number, Ok((pages, Habit::default())));
}

/// The answer to the last book that was asked for.
fn learn_pages(state: &mut State, number: usize, pages: shelf::Result<(Pages, Habit)>) {
    let request = state.opening.as_ref().map_or(0, |(request, _)| *request);
    state.learn(News::Pages(request, book(number).key, pages));
}

/// By the finger.
fn close(state: &mut State) {
    state.with_reading(Reading::toggle_controls);
    state.choose_back();
}

fn press(state: &mut State, buttons: &[Button]) {
    for button in buttons {
        state.press(*button);
    }
}

#[test]
fn leaving_the_application_is_asked_twice() {
    let mut state = state();
    press(&mut state, &[Button::Back]);
    assert_eq!(state.dialog(), Some((Dialog::Quit, 0)));
    press(&mut state, &[Button::Confirm]);
    assert_eq!((state.dialog(), state.has_left()), (None, false));

    press(&mut state, &[Button::Back, Button::Right, Button::Confirm]);
    assert!(state.has_left());
}

#[test]
fn a_finger_leaves_by_the_buttons_only() {
    let mut state = state();
    state.choose_back();
    assert_eq!((state.dialog(), state.has_left()), (None, false));

    state.choose(0, 3);
    assert_eq!(state.dialog(), Some((Dialog::Quit, 0)));
    // What is under the dialog does not hear the finger.
    state.choose(1, 5);
    assert_eq!(state.dialog(), Some((Dialog::Quit, 0)));
    state.choose(0, 1);
    assert!(state.has_left());
}

#[test]
fn a_book_that_is_closed_leads_back_to_its_series() {
    let mut state = reading();
    assert_eq!(state.page(), Page::Reading);
    assert!(state.beside(Beside::Previous).is_none());
    assert_eq!(state.beside(Beside::Next), Some(&book(2)));

    // Over the pages alone, no finger leaves the book.
    state.choose_back();
    assert_eq!(state.page(), Page::Reading);

    state.take_orders();
    close(&mut state);
    assert_eq!(state.page(), Page::Series);
    let close = Order::Close(id(DRIVES, "Blake 1"));
    assert_eq!(state.take_orders(), [close, Order::Settle]);

    // Once the marks are made, what is shown is asked for again.
    state.learn(News::Settled);
    let last = state.request;
    let again = [
        Order::Home(last - 1, DRIVES),
        Order::Details(last, id(DRIVES, "Blake")),
    ];
    assert_eq!(state.take_orders(), again);
    press(&mut state, &[Button::Back]);
    assert_eq!(state.page(), Page::Home);
}

#[test]
fn a_book_that_opens_can_be_given_up() {
    let mut state = state();
    state.choose(1, 1);
    describe(
        &mut state,
        Ok(Details {
            series: series(DRIVES, "Blake"),
            authors: Vec::new(),
            genres: Vec::new(),
            summary: String::new(),
            flow: None,
            books: vec![book(1)],
        }),
    );
    press(&mut state, &[Button::Confirm]);
    assert!(state.is_opening());
    press(&mut state, &[Button::Back]);
    open(&mut state, 1);
    assert_eq!((state.page(), state.is_opening()), (Page::Series, false));

    // What was given up says nothing of what is opened again.
    press(&mut state, &[Button::Confirm]);
    let before = state.request - 1;
    state.take_orders();
    let given_up = Err(shelf::Error::Unwanted);
    state.learn(News::Pages(before, book(1).key, given_up));
    assert!(state.is_opening() && state.take_orders().is_empty());
    open(&mut state, 1);
    assert_eq!(state.page(), Page::Reading);
}

#[test]
fn a_book_that_cannot_be_read_says_so() {
    let mut state = reading();
    close(&mut state);
    state.choose(1, 1);
    let damaged = Pages {
        sizes: Vec::new(),
        flow: None,
        version: None,
    };
    learn_pages(&mut state, 2, Ok((damaged, Habit::default())));
    let dialog = Dialog::Unreadable(Unreadable::Damaged);
    assert_eq!(state.dialog(), Some((dialog, 0)));
    press(&mut state, &[Button::Confirm]);
    assert_eq!((state.dialog(), state.page()), (None, Page::Series));
}

#[test]
fn a_mark_shows_before_the_server_answers() {
    let mut state = reading();
    close(&mut state);
    state.take_orders();
    // Held by a finger, and then the second button of what is asked.
    let mark = |state: &mut State| {
        state.choose_long(1);
        state.choose(0, 1);
    };
    mark(&mut state);
    let books = |state: &State| {
        let details = state.series().and_then(|page| page.details.clone());
        details.map(|it| it.books).unwrap_or_default()
    };
    assert!(books(&state)[1].progress.finished);
    assert!(matches!(
        &state.take_orders()[..],
        [Order::Mark(key, Progress { page: 3, finished: true, .. }), Order::Settle] if *key == book(2).key
    ));
    mark(&mut state);
    assert_eq!(books(&state)[1].progress, Progress::default());
}

#[test]
fn an_answer_that_was_asked_again_since_is_not_shown() {
    let rows = |title: &str| HomeRows {
        started: Vec::new(),
        latest: vec![row(None, vec![series(DRIVES, title)], false)],
    };
    let mut state = State::new(None, PREFERENCES);
    let first = state.request;
    state.learn(News::Drives);
    state.learn(News::Home(first + 1, DRIVES, Ok(rows("New"))));
    state.learn(News::Home(first, DRIVES, Ok(rows("Old"))));
    let shown = [Row::Latest(
        DRIVES,
        None,
        Part {
            series: vec![series(DRIVES, "New")],
            more: false,
        },
    )];
    assert_eq!(state.home.rows, shown);
}

#[test]
fn the_focus_stays_on_its_series_when_others_come() {
    let mut state = state();
    press(&mut state, &[Button::Right]);
    let all = ["Alone", "Asterix", "Blake"].map(|title| series(DRIVES, title));
    let rows = HomeRows {
        started: Vec::new(),
        latest: vec![row(None, all.to_vec(), false)],
    };
    bring(&mut state, DRIVES, Ok(rows));
    assert_eq!(state.home.columns, [2]);
}

#[test]
fn a_series_of_a_server_is_copied_to_this_device() -> TestResult {
    let mut state = State::new(Some((SERVER, account()?)), PREFERENCES);
    let latest = row(
        Some(library("Comics")),
        vec![series(SERVER, "Asterix")],
        false,
    );
    let rows = HomeRows {
        started: Vec::new(),
        latest: vec![latest],
    };
    bring(&mut state, SERVER, Ok(rows));
    press(&mut state, &[Button::Confirm]);
    let volume = |number: usize, finished| Book {
        key: id(SERVER, &format!("Asterix {number}")),
        series: id(SERVER, "Asterix"),
        progress: Progress {
            finished,
            ..Progress::default()
        },
        ..book(number)
    };
    let details = Details {
        series: series(SERVER, "Asterix"),
        authors: Vec::new(),
        genres: Vec::new(),
        summary: String::new(),
        flow: None,
        books: vec![volume(1, true), volume(2, false), volume(3, false)],
    };
    describe(&mut state, Ok(details.clone()));
    state.take_orders();

    // Those that are left to read.
    let keys = |numbers: &[usize]| -> Vec<Id> {
        let keys = numbers.iter();
        keys.map(|number| id(SERVER, &format!("Asterix {number}")))
            .collect()
    };
    press(&mut state, &[Button::Right, Button::Confirm]);
    let copy = Order::Copy(details.clone(), keys(&[2, 3]));
    assert_eq!(state.take_orders(), [copy]);
    assert_eq!(state.copy(&keys(&[2])[0]), Some(Copy::Waiting));
    assert_eq!(state.copies(), Copies::Pending);

    // One of them is not, after all.
    state.choose_long(1);
    state.choose(0, 2);
    let uncopy = Order::Uncopy(id(SERVER, "Asterix"), keys(&[2]));
    assert_eq!(state.take_orders(), [uncopy]);
    assert_eq!(state.copies(), Copies::Missing);

    // Another could not be copied: it is tried again, or removed.
    let mut copied = Copied::default();
    copied.states.insert(keys(&[2])[0].clone(), Copy::Whole);
    copied.states.insert(keys(&[3])[0].clone(), Copy::Failed);
    state.learn(News::Copies(SERVER, copied));
    assert_eq!(state.copies(), Copies::Missing);
    state.choose_long(2);
    state.choose(0, 3);
    let copy = Order::Copy(details.clone(), keys(&[3]));
    assert_eq!(state.take_orders(), [copy]);
    state.choose_long(2);
    state.choose(0, 3);
    assert!(state.take_orders().is_empty());
    press(&mut state, &[Button::Back]);

    // The focus stays on its book, and so does what is asked about it.
    state.choose_long(1);
    let mut shorter = details.clone();
    shorter.books.remove(0);
    describe(&mut state, Ok(shorter));
    let focus = |state: &State| state.series.as_ref().and_then(|page| page.focus);
    assert_eq!(focus(&state), Some(0));
    assert!(state.dialog().is_some());
    let mut without = details;
    without.books.remove(1);
    describe(&mut state, Ok(without));
    assert_eq!(state.dialog(), None);
    Ok(())
}

#[test]
fn a_copy_that_is_whole_is_removed_once_it_is_agreed() -> TestResult {
    let mut state = State::new(Some((SERVER, account()?)), PREFERENCES);
    let latest = row(
        Some(library("Comics")),
        vec![series(SERVER, "Asterix")],
        false,
    );
    let rows = HomeRows {
        started: Vec::new(),
        latest: vec![latest],
    };
    bring(&mut state, SERVER, Ok(rows));
    press(&mut state, &[Button::Confirm]);
    let key = |number: usize| id(SERVER, &format!("Asterix {number}"));
    let volume = |number| Book {
        key: key(number),
        series: id(SERVER, "Asterix"),
        ..book(number)
    };
    let details = Details {
        series: series(SERVER, "Asterix"),
        authors: Vec::new(),
        genres: Vec::new(),
        summary: String::new(),
        flow: None,
        books: vec![volume(1), volume(2)],
    };
    describe(&mut state, Ok(details));
    let learn = |state: &mut State, second| {
        let mut copied = Copied::default();
        copied.states.insert(key(1), Copy::Whole);
        copied.states.insert(key(2), second);
        state.learn(News::Copies(SERVER, copied));
        state.take_orders();
    };

    // What is there stays when the rest is given up.
    learn(&mut state, Copy::Part(1, 4));
    press(&mut state, &[Button::Right, Button::Confirm]);
    let uncopy = |number| Order::Uncopy(id(SERVER, "Asterix"), vec![key(number)]);
    assert_eq!(state.take_orders(), [uncopy(2)]);

    learn(&mut state, Copy::Whole);
    assert_eq!((state.copies(), state.whole_copies()), (Copies::Whole, 2));
    press(&mut state, &[Button::Confirm, Button::Confirm]);
    assert!(state.take_orders().is_empty());
    press(
        &mut state,
        &[Button::Confirm, Button::Right, Button::Confirm],
    );
    let all = Order::UncopySeries(id(SERVER, "Asterix"));
    assert_eq!(state.take_orders(), [all]);

    learn(&mut state, Copy::Whole);
    state.choose_long(0);
    state.choose(0, 2);
    assert!(state.take_orders().is_empty());
    state.choose(0, 1);
    assert_eq!(state.take_orders(), [uncopy(1)]);
    Ok(())
}

#[test]
fn what_is_on_this_device_is_there_when_the_server_is_not() -> TestResult {
    let mut state = State::new(Some((SERVER, account()?)), PREFERENCES);
    let copied = Copied {
        series: vec![series(SERVER, "Blake")],
        started: vec![book(1)],
        ..Copied::default()
    };
    state.learn(News::Copies(SERVER, copied.clone()));
    let mut rows = vec![Row::Started(copied.started), Row::Copies(copied.series)];
    assert_eq!(state.home.rows, rows);
    let gone = server::Error::Unreachable(ureq::Error::ConnectionFailed);
    bring(&mut state, SERVER, Err(shelf::Error::Server(gone)));
    rows.push(Row::Notice(Notice::Unreachable));
    assert_eq!(state.home.rows, rows);
    Ok(())
}

#[test]
fn a_category_is_open_from_the_top() -> TestResult {
    let mut state = State::new(Some((SERVER, account()?)), PREFERENCES);
    let rows = |names: &[&str]| {
        let latest = names.iter();
        let latest = latest.map(|name| {
            let one = vec![series(SERVER, "Asterix")];
            row(Some(library(name)), one, false)
        });
        Ok(HomeRows {
            started: Vec::new(),
            latest: latest.collect(),
        })
    };
    bring(&mut state, SERVER, rows(&["Comics", "Mangas"]));
    press(&mut state, &[Button::Up, Button::Right, Button::Right]);
    // What has the focus keeps it when another comes before.
    bring(&mut state, SERVER, rows(&["Albums", "Comics", "Mangas"]));
    state.take_orders();
    press(&mut state, &[Button::Confirm]);
    let subject = Subject::Category(SERVER, Some(library("Mangas")));
    assert_eq!(state.grid().map(|grid| &grid.subject), Some(&subject));

    // All that the drives have.
    press(&mut state, &[Button::Back]);
    let all = vec![series(DRIVES, "Blake")];
    let latest = vec![row(None, all, false)];
    let started = Vec::new();
    bring(&mut state, DRIVES, Ok(HomeRows { started, latest }));
    state.take_orders();
    state.choose(0, 1);
    let part = Order::Part {
        request: state.request,
        shelf: DRIVES,
        category: None,
        part: 0,
    };
    assert_eq!(state.take_orders(), [part]);
    Ok(())
}

#[test]
fn the_home_screen_tells_about_what_has_the_focus() -> TestResult {
    let mut state = State::new(Some((SERVER, account()?)), PREFERENCES);
    let latest = vec![row(None, vec![series(DRIVES, "Alone")], false)];
    let started = vec![book(1)];
    bring(&mut state, DRIVES, Ok(HomeRows { started, latest }));
    state.take_orders();
    let blake = id(DRIVES, "Blake");
    state.rest();
    assert_eq!(state.take_orders(), [Order::About(blake.clone())]);
    let about = About {
        authors: vec!["Jacobs".to_owned()],
        genres: Vec::new(),
        summary: String::new(),
        books: 3,
    };
    state.learn(News::About(blake.clone(), about.clone()));
    state.rest();
    assert!(state.take_orders().is_empty());
    assert_eq!(state.home.about(&blake), Some(&about));

    press(&mut state, &[Button::Down]);
    let alone = series(DRIVES, "Alone");
    assert_eq!(state.home.featured(), Some(Featured::Series(&alone)));
    Ok(())
}

#[test]
fn the_focus_stays_on_its_row_when_others_come() -> TestResult {
    let mut state = State::new(Some((SERVER, account()?)), PREFERENCES);
    let comics = || {
        row(
            Some(library("Comics")),
            vec![series(SERVER, "Asterix")],
            true,
        )
    };
    bring(
        &mut state,
        SERVER,
        Ok(HomeRows {
            started: Vec::new(),
            latest: vec![comics()],
        }),
    );
    assert_eq!(state.home.row, Some(0));
    press(&mut state, &[Button::Right]);

    // A drive was plugged in: its row comes first.
    bring(
        &mut state,
        DRIVES,
        Ok(HomeRows {
            started: vec![book(1)],
            latest: vec![row(None, vec![series(DRIVES, "Blake")], false)],
        }),
    );
    assert_eq!(state.home.rows.len(), 3);
    assert_eq!((state.home.row, state.home.columns[2]), (Some(2), 1));

    // The last card opens the whole library.
    state.take_orders();
    press(&mut state, &[Button::Confirm]);
    assert_eq!(state.page(), Page::Grid);
    let part = |request, part| Order::Part {
        request,
        shelf: SERVER,
        category: Some(library("Comics")),
        part,
    };
    let first = state.request;
    assert_eq!(state.take_orders(), [part(first, 0)]);
    state.learn(News::Part(first, 0, Ok(comics().1)));
    assert_eq!(state.take_orders(), [part(first, 1)]);

    // Opened again before the answers to the first time.
    press(&mut state, &[Button::Back, Button::Confirm]);
    let second = state.request;
    state.take_orders();
    for (request, number) in [(first, 1), (second, 0), (second, 1)] {
        state.learn(News::Part(request, number, Ok(comics().1)));
    }
    assert_eq!(state.take_orders(), [part(second, 1), part(second, 2)]);
    assert_eq!(state.grid().map(|grid| grid.series.len()), Some(2));
    Ok(())
}

#[test]
fn a_server_that_does_not_answer_leaves_what_it_brought() -> TestResult {
    let mut state = State::new(Some((SERVER, account()?)), PREFERENCES);
    let latest = row(
        Some(library("Comics")),
        vec![series(SERVER, "Asterix")],
        false,
    );
    bring(
        &mut state,
        SERVER,
        Ok(HomeRows {
            started: Vec::new(),
            latest: vec![latest.clone()],
        }),
    );
    let gone = server::Error::Failed(ureq::Error::BadUri("cut".to_owned()));
    bring(&mut state, SERVER, Err(shelf::Error::Server(gone)));
    let rows = [
        Row::Latest(SERVER, Some(library("Comics")), latest.1),
        Row::Notice(Notice::Failed),
    ];
    assert_eq!(state.home.rows, rows);

    // It is tried again.
    state.take_orders();
    state.choose(2, 0);
    let again = homes(&state);
    assert_eq!(state.take_orders(), again);
    Ok(())
}

#[test]
fn the_focus_comes_back_to_the_rows_that_were_gone() -> TestResult {
    let mut state = State::new(Some((SERVER, account()?)), PREFERENCES);
    bring(&mut state, DRIVES, Ok(HomeRows::default()));
    let gone = || server::Error::Failed(ureq::Error::BadUri("cut".to_owned()));
    bring(&mut state, SERVER, Err(shelf::Error::Server(gone())));
    assert_eq!(state.home.rows, [Row::Notice(Notice::Failed)]);

    // The notice goes when it is chosen, until the answer.
    press(&mut state, &[Button::Up, Button::Down, Button::Confirm]);
    let comics = || HomeRows {
        started: Vec::new(),
        latest: vec![row(
            Some(library("Comics")),
            vec![series(SERVER, "Asterix")],
            false,
        )],
    };
    bring(&mut state, SERVER, Ok(comics()));
    assert_eq!(state.home.row, Some(0));

    // A reader who went to the top stays there.
    press(&mut state, &[Button::Up]);
    bring(&mut state, SERVER, Ok(comics()));
    assert_eq!(state.home.row, None);
    Ok(())
}

#[test]
fn a_series_that_is_not_told_about_is_asked_once() -> TestResult {
    let mut state = State::new(Some((SERVER, account()?)), PREFERENCES);
    let comics = || HomeRows {
        started: Vec::new(),
        latest: vec![row(
            Some(library("Comics")),
            vec![series(SERVER, "Asterix")],
            false,
        )],
    };
    bring(&mut state, SERVER, Ok(comics()));
    state.take_orders();
    let about = [Order::About(series(SERVER, "Asterix").key)];
    state.rest();
    assert_eq!(state.take_orders(), about);
    state.rest();
    assert!(state.take_orders().is_empty());

    // The server may tell the next time.
    bring(&mut state, SERVER, Ok(comics()));
    state.take_orders();
    state.rest();
    assert_eq!(state.take_orders(), about);
    Ok(())
}

#[test]
fn a_press_before_the_rows_come_leaves_the_focus_to_them() {
    let mut state = State::new(None, PREFERENCES);
    press(&mut state, &[Button::Down, Button::Up, Button::Next]);
    let rows = HomeRows {
        started: vec![book(1)],
        latest: Vec::new(),
    };
    bring(&mut state, DRIVES, Ok(rows));
    assert_eq!(state.home.row, Some(0));
}

#[test]
fn the_focus_stays_on_its_series_when_a_drive_comes() {
    let mut state = State::new(None, PREFERENCES);
    let part = |titles: &[&str]| Part {
        series: titles.iter().map(|title| series(DRIVES, title)).collect(),
        more: false,
    };
    let latest = vec![(None, part(&["Blake"]))];
    let started = Vec::new();
    bring(&mut state, DRIVES, Ok(HomeRows { started, latest }));
    state.choose(0, 1);
    state.learn(News::Part(state.request, 0, Ok(part(&["Blake"]))));
    let focus = |state: &State| {
        let grid = state.grid().map(|grid| (grid.series.len(), grid.focus));
        grid.unwrap_or_default()
    };
    assert_eq!(focus(&state), (1, 0));

    // Two drives come one after the other, and the answers in another order.
    state.learn(News::Drives);
    let older = state.request;
    state.learn(News::Drives);
    let newer = state.request;
    let all = ["Alone", "Asterix", "Blake"];
    state.learn(News::Part(newer, 0, Ok(part(&all))));
    state.learn(News::Part(older, 0, Ok(part(&all[1..]))));
    assert_eq!(focus(&state), (3, 2));
}

#[test]
fn the_focus_comes_back_to_what_was_chosen_at_the_top() {
    let rows = || {
        Ok(HomeRows {
            started: vec![book(1)],
            latest: Vec::new(),
        })
    };
    // Before the rows come.
    let mut state = State::new(None, PREFERENCES);
    press(&mut state, &[Button::Confirm]);
    assert_eq!(state.page(), Page::Asking);
    bring(&mut state, DRIVES, rows());
    assert_eq!(state.home.row, None);

    // By a finger, after the rows were used.
    let mut state = State::new(None, PREFERENCES);
    bring(&mut state, DRIVES, rows());
    press(&mut state, &[Button::Right]);
    state.choose(0, 1);
    assert_eq!(state.page(), Page::Settings);
    bring(&mut state, DRIVES, rows());
    assert_eq!(state.home.row, None);
}

fn find(request: Request, address: &str) -> Order {
    Order::Find {
        request,
        address: address.to_owned(),
    }
}

fn question(state: &State) -> Option<Question> {
    state.asking().map(|asking| asking.question)
}

fn type_text(state: &mut State, text: &str) {
    for letter in text.chars() {
        state.type_in(0, Input::Typed(letter));
    }
    state.type_in(0, Input::Done);
}

#[test]
fn a_server_is_linked_step_by_step() -> TestResult {
    let mut state = state();
    state.choose(0, 2);
    state.choose(0, 0);
    assert_eq!(question(&state), Some(Question::Address));
    type_text(&mut state, "example.org");
    assert_eq!(state.take_orders(), [find(2, "example.org")]);

    let found = Found {
        kind: server::Kind::Komga,
        address: "http://example.org".to_owned(),
        is_open: false,
    };
    state.learn(News::Found(2, Ok(found.clone())));
    assert_eq!(question(&state), Some(Question::Name));
    type_text(&mut state, "reader");
    type_text(&mut state, "wrong");
    state.learn(News::SignedIn(4, Err(server::Error::Refused)));
    let trouble = state.asking().and_then(|asking| asking.trouble);
    assert_eq!(trouble, Some(Trouble::Refused));

    state.take_orders();
    state.type_in(0, Input::Done);
    assert!(matches!(&state.take_orders()[..], [Order::SignIn { .. }]));
    state.learn(News::SignedIn(5, Ok(account()?)));
    assert_eq!(state.page(), Page::Home);
    assert_eq!(state.take_orders(), [Order::Link(account()?)]);
    state.learn(News::Linked(SERVER, account()?));
    assert!(state.server().is_some());
    let again = homes(&state);
    assert_eq!(state.take_orders(), again);
    Ok(())
}

#[test]
fn a_late_answer_is_not_taken_for_another() -> TestResult {
    let mut state = state();
    state.choose(0, 2);
    state.choose(0, 0);
    type_text(&mut state, "wrong.org");
    state.type_in(0, Input::Cancel);
    type_text(&mut state, "/right");
    let orders = [find(2, "wrong.org"), find(3, "wrong.org/right")];
    assert_eq!(state.take_orders(), orders);
    let found = |address: &str| {
        Ok(Found {
            kind: server::Kind::Komga,
            address: address.to_owned(),
            is_open: false,
        })
    };
    state.learn(News::Found(2, found("http://wrong.org")));
    assert_eq!(question(&state), Some(Question::Address));
    state.learn(News::Found(3, found("http://right.org")));
    assert_eq!(question(&state), Some(Question::Name));

    // Giving up leaves things as they were.
    type_text(&mut state, "reader");
    type_text(&mut state, "password");
    state.take_orders();
    state.type_in(0, Input::Pressed(Key::Back));
    state.learn(News::SignedIn(5, Ok(account()?)));
    assert_eq!(state.take_orders(), []);
    assert_eq!(question(&state), Some(Question::Password));
    Ok(())
}

#[test]
fn a_catalogue_that_is_open_asks_for_no_name() -> TestResult {
    let mut state = state();
    state.choose(0, 2);
    state.choose(0, 0);
    type_text(&mut state, "example.org");
    state.take_orders();
    let found = Found {
        kind: server::Kind::Opds,
        address: "http://example.org/opds".to_owned(),
        is_open: true,
    };
    state.learn(News::Found(2, Ok(found.clone())));
    let sign_in = Order::SignIn {
        request: 2,
        found,
        name: String::new(),
        password: Password(String::new()),
    };
    assert_eq!(state.take_orders(), [sign_in]);
    state.learn(News::SignedIn(2, Ok(account()?)));
    assert_eq!(state.page(), Page::Home);
    Ok(())
}

#[test]
fn a_series_that_holds_others_opens_as_a_library() -> TestResult {
    let mut state = State::new(Some((SERVER, account()?)), PREFERENCES);
    let latest = row(Some(library("All")), vec![series(SERVER, "Comics")], false);
    let rows = HomeRows {
        started: Vec::new(),
        latest: vec![latest],
    };
    bring(&mut state, SERVER, Ok(rows));
    let subject = |state: &State| state.grid().map(|grid| grid.subject.clone());
    for (inside, outside) in [("Comics", None), ("Belgium", Some("Comics"))] {
        press(&mut state, &[Button::Confirm]);
        assert_eq!(state.page(), Page::Series);
        let request = state.series.as_ref().map_or(0, |page| page.request);
        let name = Inside::Series(inside.to_owned());
        state.learn(News::Details(request, Ok(name)));
        assert_eq!(state.page(), Page::Grid);
        let open = Subject::Category(SERVER, Some(library(inside)));
        assert_eq!(subject(&state), Some(open));
        assert_eq!(state.grids.len(), 1 + usize::from(outside.is_some()));
        let part = Part {
            series: vec![series(SERVER, "Belgium")],
            more: false,
        };
        state.learn(News::Part(state.request, 0, Ok(part)));
    }
    press(&mut state, &[Button::Back]);
    assert_eq!(
        subject(&state),
        Some(Subject::Category(SERVER, Some(library("Comics"))))
    );
    press(&mut state, &[Button::Back]);
    assert_eq!((state.page(), subject(&state)), (Page::Home, None));
    Ok(())
}

#[test]
fn a_direction_walks_through_a_grid() {
    // Three rows of four cards, the last with two.
    let to = |focus, button| walk(focus, 10, 4, button);
    assert_eq!(to(3, Button::Right), None);
    assert_eq!(to(4, Button::Left), None);
    assert_eq!(to(9, Button::Right), None);
    assert_eq!(to(2, Button::Down), Some(6));
    assert_eq!(to(6, Button::Down), Some(9));
    assert_eq!(to(9, Button::Down), None);
    assert_eq!(to(1, Button::Up), None);
    assert_eq!(to(2, Button::Next), Some(9));
    assert_eq!(to(9, Button::Previous), Some(1));
    assert_eq!(walk(0, 0, 4, Button::Right), None);
}
