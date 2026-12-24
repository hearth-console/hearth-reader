//! What the screens draw, described to QML from the state.

use crate::bridge::described::Described;
use crate::copies::Copy;
use crate::gallery::{self, Subject as Shown};
use crate::naming::{Kind as Named, Name};
use crate::reading::{Beside, Control, Display};
use crate::server::{self, Account};
use crate::shelf::{Book, CategoryKind, Cover, Series};
use crate::spread::{Placed, USUAL};
use crate::state::{Copies, Featured, Notice, Question, Row, State, Subject, Top, Trouble};

/// The `row` that has the focus, -1 for the buttons at the top, whose own is at
/// `top`, one of so many `tops`; the `count` of the rows, and whether there may be
/// more.
pub fn home(state: &State) -> Described {
    let home = &state.home;
    let row = home.row.and_then(|row| i32::try_from(row).ok());
    Described::default()
        .with("row", &row.unwrap_or(-1))
        .number("top", home.top)
        .number("tops", home.tops.len())
        .number("count", home.rows.len())
        .with("waiting", &state.is_home_awaited())
}

/// What is at the top is a `kind`; the `name` of a category, which the drives do
/// not have.
pub fn home_top(state: &State, top: usize) -> Described {
    let (kind, name) = match state.home.tops.get(top) {
        Some(Top::Search) => ("search", None),
        Some(Top::Category(_, None)) => ("drives", None),
        Some(Top::Category(_, Some(category))) => ("category", Some(&*category.name)),
        Some(Top::Settings) => ("settings", None),
        Some(Top::Quit) | None => ("quit", None),
    };
    Described::default()
        .text("kind", kind)
        .text_if("name", name)
}

/// What the home screen tells about, a book or a series as [`home_card`] has it:
/// the `key` of the series, its `authors`, its `genres`, its `summary` and how many `books` there are, once
/// they are known.
pub fn featured(state: &State) -> Described {
    let Some(featured) = state.home.featured() else {
        return Described::default();
    };
    let described = match featured {
        Featured::Book(it) => book(it),
        Featured::Series(it) => series(it),
    };
    let key = featured.series();
    let described = described.text("key", &format!("{} {}", key.shelf, key.id));
    match state.home.about(key) {
        Some(about) => described
            .texts("authors", &about.authors)
            .texts("genres", &about.genres)
            .text("summary", &about.summary)
            .number("books", about.books),
        None => described,
    }
}

/// What the row is `about`, the `name` of its category, how many cards there are,
/// and the `column` that has the focus, or comes back to it.
pub fn home_row(state: &State, row: usize) -> Described {
    let Some(it) = state.home.rows.get(row) else {
        return Described::default();
    };
    let described = match it {
        Row::Started(_) => Described::default().text("about", "started"),
        Row::Copies(_) => Described::default().text("about", "copies"),
        Row::Latest(_, None, _) => Described::default().text("about", "drives"),
        Row::Latest(_, Some(category), _) => {
            let is_new = state.server().is_some_and(|it| it.kind.tells_what_is_new());
            let about = match category.kind {
                CategoryKind::Library if is_new => "new",
                CategoryKind::Library | CategoryKind::Genre => "category",
            };
            Described::default()
                .text("about", about)
                .text("name", &category.name)
        }
        Row::Notice(it) => Described::default()
            .text("about", "notice")
            .text("notice", notice(*it)),
    };
    let column = state.home.columns.get(row).copied();
    described
        .number("count", it.len())
        .number("column", column.unwrap_or_default())
}

/// A book or a series; only `more` for the card that opens all the others.
pub fn home_card(state: &State, row: usize, column: usize) -> Described {
    match state.home.rows.get(row) {
        Some(Row::Started(books)) => books.get(column).map(book).unwrap_or_default(),
        Some(Row::Copies(them)) => them.get(column).map(series).unwrap_or_default(),
        Some(Row::Latest(.., part)) => match part.series.get(column) {
            Some(one) => series(one),
            None => Described::default().with("more", &true),
        },
        _ => Described::default(),
    }
}

/// The `category`, but for the drives, or else the words that were `search`ed; the `count` of the
/// series, the `focus`, whether there may be more, and the `trouble`.
pub fn grid(state: &State) -> Described {
    let Some(grid) = state.grid() else {
        return Described::default().number("count", 0);
    };
    let described = match &grid.subject {
        Subject::Category(_, category) => {
            let name = category.as_ref().map(|category| &*category.name);
            Described::default().text_if("category", name)
        }
        Subject::Search(words) => Described::default().text("search", words),
    };
    described
        .number("count", grid.series.len())
        .number("focus", grid.focus)
        .with("waiting", &grid.waiting)
        .text_if("trouble", grid.trouble.map(notice))
}

pub fn grid_card(state: &State, index: usize) -> Described {
    let grid = state.grid();
    let one = grid.and_then(|grid| grid.series.get(index));
    one.map(series).unwrap_or_default()
}

/// The series that is open: what tells about it, the `count` of its books, the
/// one that has the `focus`, -1 for the `button`s, and the `next` one to read;
/// whether it can have copies on this device, how far these `copies` are if so, how
/// many are `whole`, and whether it `lacksRoom` for them.
pub fn series_page(state: &State) -> Described {
    let Some(page) = state.series() else {
        return Described::default().number("count", 0).with("focus", &-1);
    };
    let focus = page.focus.and_then(|focus| i32::try_from(focus).ok());
    let described = series(&page.series)
        .with("focus", &focus.unwrap_or(-1))
        .number("button", page.button)
        .text_if("copies", page.has_copies().then(|| copies(state.copies())))
        .number("whole", state.whole_copies())
        .with("lacksRoom", &state.lacks_room())
        .with(
            "waiting",
            &(page.details.is_none() && page.trouble.is_none()),
        )
        .text_if("trouble", page.trouble.map(notice));
    let Some(details) = &page.details else {
        return described.number("count", 0);
    };
    let described = described
        .texts("authors", &details.authors)
        .texts("genres", &details.genres)
        .text("summary", &details.summary)
        .number("count", details.books.len());
    match details.next().and_then(|next| details.books.get(next)) {
        Some(next) => described.object("next", book(next)),
        None => described,
    }
}

fn copies(copies: Copies) -> &'static str {
    match copies {
        Copies::Missing => "missing",
        Copies::Pending => "pending",
        Copies::Whole => "whole",
    }
}

/// A book of the series; how far its `copy` is, if there is one, and which share
/// of it is `copied`.
pub fn series_book(state: &State, index: usize) -> Described {
    let details = state.series().and_then(|page| page.details.as_ref());
    let one = details.and_then(|details| details.books.get(index));
    one.map(|one| {
        let described = book(one);
        match state.copy(&one.key) {
            None => described,
            Some(Copy::Waiting) => described.text("copy", "waiting"),
            Some(Copy::Part(there, pages)) => described
                .text("copy", "part")
                .with("copied", &(there as f64 / pages.max(1) as f64)),
            Some(Copy::Whole) => described.text("copy", "whole"),
            Some(Copy::Failed) => described.text("copy", "failed"),
        }
    })
    .unwrap_or_default()
}

/// The pages: where the reader is, how they are shown, the controls over them,
/// and what comes after the last.
pub fn reading(state: &State) -> Described {
    let Some(reading) = state.reading() else {
        return Described::default();
    };
    let last = reading.seen().last().copied().unwrap_or(reading.page());
    let (x, y) = reading.corner();
    let buttons = reading.buttons();
    let names: Vec<String> = buttons.iter().map(|it| control(*it).to_owned()).collect();
    let focus = state.control_column().and_then(|it| i32::try_from(it).ok());
    let described = Described::default()
        .object("book", book(&reading.book))
        .number("first", reading.page())
        .number("last", last)
        .number("pages", reading.page_count())
        .number("spread", reading.spread())
        .number("spreads", reading.spread_count())
        .text("display", display(reading.display()))
        .with("rightToLeft", &reading.is_right_to_left())
        .with("goesLeft", &reading.goes_left())
        .with("shifted", &reading.is_shifted())
        .with("zoom", &reading.zoom())
        .with("stripWidth", &reading.strip_width())
        .with("x", &x)
        .with("y", &y)
        .with("controls", &reading.control().is_some())
        // -1 is for where the reader is in the book.
        .with("control", &focus.unwrap_or(-1))
        .texts("buttons", &names)
        .with("ended", &reading.has_ended())
        .with(
            "heading",
            &reading.heading().map_or(0, |down| if down { 1 } else { -1 }),
        );
    match state.beside(Beside::Next) {
        Some(next) => described.object("next", book(next)),
        None => described,
    }
}

/// The `pages` of a spread: where each of them is on the screen before it is
/// enlarged, and the address of its picture, without its width.
pub fn spread(state: &State, spread: usize) -> Described {
    let Some(reading) = state.reading() else {
        return Described::default().list("pages", []);
    };
    let pages = reading.placed(spread).into_iter();
    let pages = pages.map(|Placed { page, at }| {
        let picture = Shown::Page(reading.book.key.clone(), page);
        Described::default()
            .number("page", page)
            .text("picture", &gallery::address(&picture))
            .with("x", &at.x)
            .with("y", &at.y)
            .with("width", &at.width)
            .with("height", &at.height)
    });
    Described::default().list("pages", pages)
}

/// A page of a strip: the address of its picture, without its width, its height
/// over its width, and how many pixels `wide` it is, 0 when it is not known.
pub fn strip_page(state: &State, page: usize) -> Described {
    let Some(reading) = state.reading() else {
        return Described::default().with("ratio", &USUAL.ratio());
    };
    let picture = Shown::Page(reading.book.key.clone(), page);
    let size = reading.sizes().get(page).copied().flatten();
    let wide = size.and_then(|size| i32::try_from(size.width).ok());
    Described::default()
        .text("picture", &gallery::address(&picture))
        .with("ratio", &size.unwrap_or(USUAL).ratio())
        .with("wide", &wide.unwrap_or(0))
}

/// The `focus`, the server that is linked, if any, and what is chosen. The server
/// may be one that `isToldPlaces`: it knows where the reader is.
pub fn settings(state: &State) -> Described {
    let server = state.server();
    let name = server.map(|account| &*account.name);
    Described::default()
        .number("focus", state.setting)
        .text_if("server", server.map(|account| account.kind.name()))
        .text_if("address", server.map(Account::site))
        .with(
            "isToldPlaces",
            &server.is_some_and(|it| it.kind.is_told_places()),
        )
        .text_if("name", name.filter(|name| !name.is_empty()))
        .with("pairs", &state.preferences().pairs)
}

/// What the reader types, whether the server is to answer, and the `trouble`
/// with what was typed before. `byMail` is for a server whose readers sign in
/// with their email address.
pub fn asking(state: &State) -> Described {
    let Some(asking) = state.asking() else {
        return Described::default();
    };
    let question = match asking.question {
        Question::Address => "address",
        Question::Name => "name",
        Question::Password => "password",
        Question::Search => "search",
    };
    let trouble = asking.trouble.map(|trouble| match trouble {
        Trouble::Unreachable => "unreachable",
        Trouble::Untrusted => "untrusted",
        Trouble::NoServer => "no-server",
        Trouble::TooOld => "too-old",
        Trouble::Refused => "refused",
        Trouble::Failed => "failed",
    });
    Described::default()
        .text("question", question)
        .with("waiting", &asking.is_waiting())
        .text_if("trouble", trouble)
        .text_if("server", asking.server().map(server::Kind::name))
        .with(
            "byMail",
            &asking.server().is_some_and(server::Kind::is_by_mail),
        )
}

fn notice(notice: Notice) -> &'static str {
    match notice {
        Notice::Link => "link",
        Notice::Unreachable => "unreachable",
        Notice::SignInAgain => "refused",
        Notice::Failed => "failed",
    }
}

fn control(control: Control) -> &'static str {
    match control {
        Control::Position => "position",
        Control::Previous => "previous",
        Control::Next => "next",
        Control::Display => "display",
        Control::RightToLeft => "direction",
        Control::Shift => "shift",
    }
}

fn display(display: Display) -> &'static str {
    match display {
        Display::One => "one",
        Display::Two => "two",
        Display::Strip => "strip",
    }
}

/// A series: its `title`, the address of its cover without its width, and how
/// many books are `unread`, where it is known.
fn series(series: &Series) -> Described {
    let cover = Shown::Cover(series.key.shelf, Cover::Series(series.key.id.clone()));
    let described = Described::default()
        .text("title", &series.title)
        .text("cover", &gallery::address(&cover));
    match series.unread {
        Some(unread) => described.number("unread", unread),
        None => described,
    }
}

/// A book: its `series`, its `name`, its cover as that of a series, and how much
/// of it is read, from 0 to 1, which is not known without the count of its pages.
fn book(book: &Book) -> Described {
    let cover = Shown::Cover(book.key.shelf, Cover::Book(book.key.id.clone()));
    let read = match book.pages.checked_sub(1) {
        Some(last) if last > 0 && book.progress.is_started() => {
            (book.progress.page as f64 / last as f64).min(1.0)
        }
        _ => 0.0,
    };
    Described::default()
        .text("series", &book.series_title)
        .object("name", name(&book.name))
        .text("cover", &gallery::address(&cover))
        .with("read", &read)
        .with("started", &book.progress.is_started())
        .with("finished", &book.progress.finished)
}

/// The `kind` of a book, its `number`, and its own `title`.
fn name(name: &Name) -> Described {
    let kind = match name.kind {
        Named::Other => "other",
        Named::Volume => "volume",
        Named::Chapter => "chapter",
    };
    Described::default()
        .text("kind", kind)
        .text("number", &name.number)
        .text("title", &name.title)
}
