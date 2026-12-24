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

fn library(name: &str) -> Library {
    Library {
        id: name.to_owned(),
        name: name.to_owned(),
    }
}

fn row(library: Option<Library>, series: Vec<Series>, more: bool) -> (Option<Library>, Part) {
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

/// A drive with two series, on the home screen.
fn state() -> State {
    let mut state = State::new(None, PREFERENCES);
    state.set_columns_at_home(4);
    let all = vec![series(DRIVES, "Alone"), series(DRIVES, "Blake")];
    state.learn(News::Home(
        DRIVES,
        Ok(HomeRows {
            started: Vec::new(),
            latest: vec![row(None, all, false)],
        }),
    ));
    state.take_orders();
    state
}

/// The first of the three books of a series is read.
fn reading() -> State {
    let mut state = state();
    state.choose(1, 1);
    state.learn(News::Details(
        id(DRIVES, "Blake"),
        Ok(Details {
            series: series(DRIVES, "Blake"),
            authors: Vec::new(),
            summary: String::new(),
            flow: None,
            books: (1..=3).map(book).collect(),
        }),
    ));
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
    };
    let key = book(number).key;
    state.learn(News::Pages(key, Ok((pages, Habit::default()))));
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

    state.choose(0, 2);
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
    assert_eq!(state.take_orders(), [Order::Settle]);

    // Once the marks are made, what is shown is asked for again.
    state.learn(News::Settled);
    let again = [Order::Home(DRIVES), Order::Details(id(DRIVES, "Blake"))];
    assert_eq!(state.take_orders(), again);
    press(&mut state, &[Button::Back]);
    assert_eq!(state.page(), Page::Home);
}

#[test]
fn a_book_that_opens_can_be_given_up() {
    let mut state = state();
    state.choose(1, 1);
    state.learn(News::Details(
        id(DRIVES, "Blake"),
        Ok(Details {
            series: series(DRIVES, "Blake"),
            authors: Vec::new(),
            summary: String::new(),
            flow: None,
            books: vec![book(1)],
        }),
    ));
    press(&mut state, &[Button::Confirm]);
    assert!(state.is_opening());
    press(&mut state, &[Button::Back]);
    open(&mut state, 1);
    assert_eq!((state.page(), state.is_opening()), (Page::Series, false));
}

#[test]
fn a_book_that_cannot_be_read_says_so() {
    let mut state = reading();
    close(&mut state);
    state.choose(1, 1);
    let damaged = Pages {
        sizes: Vec::new(),
        flow: None,
    };
    state.learn(News::Pages(book(2).key, Ok((damaged, Habit::default()))));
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
    state.choose_long(1);
    let books = |state: &State| {
        let details = state.series().and_then(|page| page.details.clone());
        details.map(|it| it.books).unwrap_or_default()
    };
    assert!(books(&state)[1].progress.finished);
    assert!(matches!(
        &state.take_orders()[..],
        [Order::Mark(key, Progress { page: 3, finished: true, .. }), Order::Settle] if *key == book(2).key
    ));
    state.choose_long(1);
    assert_eq!(books(&state)[1].progress, Progress::default());
}

#[test]
fn the_series_of_a_drive_are_a_grid() {
    let mut state = State::new(None, PREFERENCES);
    state.set_columns_at_home(3);
    let titles = ["A", "B", "C", "D", "E", "F", "G", "H"];
    let all = titles.map(|title| series(DRIVES, title)).to_vec();
    state.learn(News::Home(
        DRIVES,
        Ok(HomeRows {
            started: vec![book(1)],
            latest: vec![row(None, all, false)],
        }),
    ));
    let focus = |state: &State| {
        let row = state.home.row?;
        Some((row, state.home.columns[row]))
    };
    let lengths: Vec<usize> = state.home.rows.iter().map(Row::len).collect();
    assert_eq!(lengths, [1, 3, 3, 2]);
    press(&mut state, &[Button::Down, Button::Right, Button::Right]);
    press(&mut state, &[Button::Down]);
    assert_eq!(focus(&state), Some((2, 2)));
    press(&mut state, &[Button::Next]);
    assert_eq!(focus(&state), Some((3, 1)));

    // The computer is folded back: the same series keeps the focus.
    state.set_columns_at_home(5);
    assert_eq!(focus(&state), Some((2, 2)));
    press(&mut state, &[Button::Up, Button::Confirm]);
    let open = state.series().map(|page| page.series.title.clone());
    assert_eq!(open.as_deref(), Some("C"));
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
    state.learn(News::Home(
        SERVER,
        Ok(HomeRows {
            started: Vec::new(),
            latest: vec![comics()],
        }),
    ));
    assert_eq!(state.home.row, Some(0));
    press(&mut state, &[Button::Right]);

    // A drive was plugged in: its row comes first.
    state.learn(News::Home(
        DRIVES,
        Ok(HomeRows {
            started: vec![book(1)],
            latest: vec![row(None, vec![series(DRIVES, "Blake")], false)],
        }),
    ));
    assert_eq!(state.home.rows.len(), 3);
    assert_eq!((state.home.row, state.home.columns[2]), (Some(2), 1));

    // The last card opens the whole library.
    state.take_orders();
    press(&mut state, &[Button::Confirm]);
    assert_eq!(state.page(), Page::Grid);
    let part = |part| Order::Part {
        shelf: SERVER,
        library: Some("Comics".to_owned()),
        part,
    };
    assert_eq!(state.take_orders(), [part(0)]);
    state.learn(News::Part {
        shelf: SERVER,
        library: Some("Comics".to_owned()),
        part: 0,
        result: Ok(comics().1),
    });
    assert_eq!(state.take_orders(), [part(1)]);

    // Opened again before the answers to the first time.
    press(&mut state, &[Button::Back, Button::Confirm]);
    state.take_orders();
    for number in [0, 0, 1] {
        state.learn(News::Part {
            shelf: SERVER,
            library: Some("Comics".to_owned()),
            part: number,
            result: Ok(comics().1),
        });
    }
    assert_eq!(state.take_orders(), [part(1), part(2)]);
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
    state.learn(News::Home(
        SERVER,
        Ok(HomeRows {
            started: Vec::new(),
            latest: vec![latest.clone()],
        }),
    ));
    let gone = server::Error::Failed(ureq::Error::BadUri("cut".to_owned()));
    state.learn(News::Home(SERVER, Err(shelf::Error::Server(gone))));
    let rows = [
        Row::Latest(library("Comics"), latest.1),
        Row::Notice(Notice::Failed),
    ];
    assert_eq!(state.home.rows, rows);

    // It is tried again.
    state.take_orders();
    state.choose(2, 0);
    let again = [Order::Home(SERVER), Order::Home(DRIVES)];
    assert_eq!(state.take_orders(), again);
    Ok(())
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
    state.choose(0, 1);
    state.choose(0, 0);
    assert_eq!(question(&state), Some(Question::Address));
    type_text(&mut state, "example.org");
    assert_eq!(state.take_orders(), [find(1, "example.org")]);

    let found = Found {
        kind: server::Kind::Komga,
        address: "http://example.org".to_owned(),
    };
    state.learn(News::Found(1, Ok(found.clone())));
    assert_eq!(question(&state), Some(Question::Name));
    type_text(&mut state, "reader");
    type_text(&mut state, "wrong");
    state.learn(News::SignedIn(3, Err(server::Error::Refused)));
    let trouble = state.asking().and_then(|asking| asking.trouble);
    assert_eq!(trouble, Some(Trouble::Refused));

    state.take_orders();
    state.type_in(0, Input::Done);
    assert!(matches!(&state.take_orders()[..], [Order::SignIn { .. }]));
    state.learn(News::SignedIn(4, Ok(account()?)));
    assert_eq!(state.page(), Page::Home);
    assert_eq!(state.take_orders(), [Order::Link(account()?)]);
    state.learn(News::Linked(SERVER, account()?));
    assert!(state.server().is_some());
    let home = [Order::Home(SERVER), Order::Home(DRIVES)];
    assert_eq!(state.take_orders(), home);
    Ok(())
}

#[test]
fn a_late_answer_is_not_taken_for_another() -> TestResult {
    let mut state = state();
    state.choose(0, 1);
    state.choose(0, 0);
    type_text(&mut state, "wrong.org");
    state.type_in(0, Input::Cancel);
    type_text(&mut state, "/right");
    let orders = [find(1, "wrong.org"), find(2, "wrong.org/right")];
    assert_eq!(state.take_orders(), orders);
    let found = |address: &str| {
        Ok(Found {
            kind: server::Kind::Komga,
            address: address.to_owned(),
        })
    };
    state.learn(News::Found(1, found("http://wrong.org")));
    assert_eq!(question(&state), Some(Question::Address));
    state.learn(News::Found(2, found("http://right.org")));
    assert_eq!(question(&state), Some(Question::Name));

    // Giving up leaves things as they were.
    type_text(&mut state, "reader");
    type_text(&mut state, "password");
    state.take_orders();
    state.type_in(0, Input::Pressed(Key::Back));
    state.learn(News::SignedIn(4, Ok(account()?)));
    assert_eq!(state.take_orders(), []);
    assert_eq!(question(&state), Some(Question::Password));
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
