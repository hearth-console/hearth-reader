//! The `Reader` QObject, whose state is a [`Table`].

use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;

use cxx::UniquePtr;
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;
use hearth_controller::buttons::{Button, Device};
use hearth_controller::labels::Labels;
use hearth_controller::{Change, Heard};
use hearth_design::bridge::ffi::{ButtonLabels, Direction as DesignDirection};
use hearth_design::navigation::Direction;
use hearth_design::text_entry::{HardwareKey, Input, TextEntryView, TouchPhase, char_index};

use crate::bridge::view;
use crate::gallery::Gallery;
use crate::reading::Reading;
use crate::state::{Dialog, Page, Sign, State, Unreadable};
use crate::table::{Outcome, Table};

#[cxx_qt::bridge(namespace = "hearth::reader")]
pub mod ffi {
    // SAFETY: types from cxx-qt-lib, declared with the headers that define
    // them.
    #[namespace = ""]
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qmap.h");
        type QMap_QString_QVariant = cxx_qt_lib::QMap<cxx_qt_lib::QMapPair_QString_QVariant>;
    }

    // SAFETY: a QObject of `Hearth.Design`, declared with its header.
    #[namespace = "hearth"]
    unsafe extern "C++" {
        include!("hearth-design/src/text_entry_bridge.cxxqt.h");
        type TextEntryView = hearth_design::text_entry::TextEntryView;
    }

    // SAFETY: the factory is defined in cpp/window.cpp with this signature; it
    // only constructs the object.
    unsafe extern "C++" {
        include!("hearth-reader/window.h");
        #[rust_name = "new_reader"]
        fn newReader(setup: ReaderSetup) -> UniquePtr<Reader>;
    }

    /// The state a new `Reader` takes over.
    struct ReaderSetup {
        state: Box<ReaderRust>,
    }

    // The enums of the view, reached in QML as `Reading.<value>`; the names of
    // the values are unique across them.
    #[qml_element]
    qnamespace!("hearth::Reading");

    #[qenum]
    #[namespace = "hearth::Reading"]
    enum Page {
        Home,
        Grid,
        Series,
        Pages,
        Asking,
        Settings,
    }

    /// What stands over the page.
    #[qenum]
    #[namespace = "hearth::Reading"]
    enum Over {
        NothingOver,
        Quitting,
        SigningOut,
        /// What can be done with a book.
        OfBook,
        RemovingSeries,
        RemovingBook,
        Damaged,
        Unsupported,
        Unreachable,
        Failed,
    }

    /// Those that a key can stand for.
    #[qenum]
    #[namespace = "hearth::Reading"]
    enum Button {
        Up,
        Down,
        Left,
        Right,
        Confirm,
        Back,
        Action,
        Menu,
        Previous,
        Next,
        Smaller,
        Larger,
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_uncreatable]
        #[qproperty(i32, button_labels, cxx_name = "buttonLabels", READ = button_labels, NOTIFY = hand_changed)]
        #[qproperty(bool, confirms_right, cxx_name = "confirmsRight", READ = confirms_right, NOTIFY = hand_changed)]
        #[qproperty(Page, page, READ = page, NOTIFY = changed)]
        #[qproperty(Over, over, READ = over, NOTIFY = changed)]
        /// The button of the dialog that has the focus.
        #[qproperty(i32, over_focus, cxx_name = "overFocus", READ = over_focus, NOTIFY = changed)]
        /// A finger acted last: nothing has the focus.
        #[qproperty(bool, touch, READ = touch, NOTIFY = changed)]
        /// A book is about to be read.
        #[qproperty(bool, opening, READ = opening, NOTIFY = changed)]
        /// Changes with what the cards show.
        #[qproperty(i32, edition, READ = edition, NOTIFY = changed)]
        /// What each page draws, as `src/bridge/view.rs` describes it.
        #[qproperty(QMap_QString_QVariant, home, READ = home, NOTIFY = changed)]
        #[qproperty(QMap_QString_QVariant, featured, READ = featured, NOTIFY = changed)]
        #[qproperty(QMap_QString_QVariant, grid, READ = grid, NOTIFY = changed)]
        #[qproperty(QMap_QString_QVariant, series, READ = series, NOTIFY = changed)]
        #[qproperty(QMap_QString_QVariant, reading, READ = reading, NOTIFY = changed)]
        #[qproperty(QMap_QString_QVariant, settings, READ = settings, NOTIFY = changed)]
        #[qproperty(QMap_QString_QVariant, asking, READ = asking, NOTIFY = changed)]
        #[qproperty(*mut TextEntryView, text_entry, cxx_name = "textEntry", READ = text_entry, CONSTANT)]
        /// What the reader presses goes to the on-screen keyboard.
        #[qproperty(bool, typing, READ = typing, NOTIFY = changed)]
        /// What is held repeats: the view calls `tick()` at each
        /// frame.
        #[qproperty(bool, ticking, READ = ticking, NOTIFY = ticking_changed)]
        type Reader = super::ReaderRust;

        #[cxx_name = "buttonLabels"]
        fn button_labels(self: &Reader) -> i32;
        #[cxx_name = "confirmsRight"]
        fn confirms_right(self: &Reader) -> bool;
        fn page(self: &Reader) -> Page;
        fn over(self: &Reader) -> Over;
        #[cxx_name = "overFocus"]
        fn over_focus(self: &Reader) -> i32;
        fn touch(self: &Reader) -> bool;
        fn opening(self: &Reader) -> bool;
        fn edition(self: &Reader) -> i32;
        fn home(self: &Reader) -> QMap_QString_QVariant;
        fn featured(self: &Reader) -> QMap_QString_QVariant;
        fn grid(self: &Reader) -> QMap_QString_QVariant;
        fn series(self: &Reader) -> QMap_QString_QVariant;
        fn reading(self: &Reader) -> QMap_QString_QVariant;
        fn settings(self: &Reader) -> QMap_QString_QVariant;
        fn asking(self: &Reader) -> QMap_QString_QVariant;
        #[cxx_name = "textEntry"]
        fn text_entry(self: &Reader) -> *mut TextEntryView;
        fn typing(self: &Reader) -> bool;
        fn ticking(self: &Reader) -> bool;

        // Each thing of a list, by its index.
        #[qinvokable]
        #[cxx_name = "homeTopAt"]
        fn home_top_at(self: &Reader, top: i32) -> QMap_QString_QVariant;
        #[qinvokable]
        #[cxx_name = "homeRowAt"]
        fn home_row_at(self: &Reader, row: i32) -> QMap_QString_QVariant;
        #[qinvokable]
        #[cxx_name = "homeCardAt"]
        fn home_card_at(self: &Reader, row: i32, column: i32) -> QMap_QString_QVariant;
        #[qinvokable]
        #[cxx_name = "gridCardAt"]
        fn grid_card_at(self: &Reader, index: i32) -> QMap_QString_QVariant;
        #[qinvokable]
        #[cxx_name = "bookAt"]
        fn book_at(self: &Reader, index: i32) -> QMap_QString_QVariant;
        #[qinvokable]
        #[cxx_name = "spreadAt"]
        fn spread_at(self: &Reader, index: i32) -> QMap_QString_QVariant;
        #[qinvokable]
        #[cxx_name = "stripPageAt"]
        fn strip_page_at(self: &Reader, index: i32) -> QMap_QString_QVariant;

        /// The key of a keyboard that stands for a button.
        #[qinvokable]
        fn press(self: Pin<&mut Reader>, button: Button);
        #[qinvokable]
        fn release(self: Pin<&mut Reader>, button: Button);
        /// A key of a keyboard, as `Qt::Key` numbers it, and what it types.
        #[qinvokable]
        #[cxx_name = "typeKey"]
        fn type_key(self: Pin<&mut Reader>, key: i32, text: &QString, pressed: bool);
        /// A finger on the on-screen keyboard, whose sides are 0 and 1.
        #[qinvokable]
        #[cxx_name = "touchKeyboard"]
        fn touch_keyboard(self: Pin<&mut Reader>, finger: i32, phase: i32, x: f64, y: f64);
        /// A finger on the text, at this position.
        #[qinvokable]
        #[cxx_name = "placeCaret"]
        fn place_caret(self: Pin<&mut Reader>, position: i32);
        #[qinvokable]
        #[cxx_name = "cancelTyping"]
        fn cancel_typing(self: Pin<&mut Reader>);
        /// The window lost the focus: no key tells any more that it is up.
        #[qinvokable]
        #[cxx_name = "letKeysGo"]
        fn let_keys_go(self: Pin<&mut Reader>);
        #[qinvokable]
        fn tick(self: Pin<&mut Reader>);

        /// A finger is on the screen, wherever it is.
        #[qinvokable]
        fn touched(self: Pin<&mut Reader>);
        /// A finger touched a card or a button. On the home screen, the row 0
        /// is at the top; on the page of a series, it is the button.
        #[qinvokable]
        fn choose(self: Pin<&mut Reader>, row: i32, column: i32);
        /// A finger stayed on a book.
        #[qinvokable]
        #[cxx_name = "chooseLong"]
        fn choose_long(self: Pin<&mut Reader>, column: i32);
        #[qinvokable]
        #[cxx_name = "goBack"]
        fn go_back(self: Pin<&mut Reader>);

        // A finger on the pages.
        #[qinvokable]
        #[cxx_name = "goAside"]
        fn go_aside(self: Pin<&mut Reader>, right: bool);
        #[qinvokable]
        #[cxx_name = "turnPage"]
        fn turn_page(self: Pin<&mut Reader>, forward: bool);
        #[qinvokable]
        #[cxx_name = "toggleControls"]
        fn toggle_controls(self: Pin<&mut Reader>);
        /// Enlarges the pages around this point.
        #[qinvokable]
        #[cxx_name = "zoomAt"]
        fn zoom_at(self: Pin<&mut Reader>, zoom: f64, x: f64, y: f64);
        #[qinvokable]
        fn drag(self: Pin<&mut Reader>, x: f64, y: f64);
        #[qinvokable]
        #[cxx_name = "seekTo"]
        fn seek_to(self: Pin<&mut Reader>, spread: i32);
        #[qinvokable]
        #[cxx_name = "comeBack"]
        fn come_back(self: Pin<&mut Reader>);

        /// This page is at the middle of the strip.
        #[qinvokable]
        fn see(self: Pin<&mut Reader>, page: i32);
        /// The reader goes on from the end of the strip.
        #[qinvokable]
        fn end(self: Pin<&mut Reader>);

        /// The view has this size, and so many pixels in each of its own.
        #[qinvokable]
        fn resize(self: Pin<&mut Reader>, width: f64, height: f64, density: f64);

        /// How many cards the page that is seen has side by side.
        #[qinvokable]
        #[cxx_name = "setColumns"]
        fn set_columns(self: Pin<&mut Reader>, columns: i32);

        /// The focus has not moved for a while.
        #[qinvokable]
        fn rest(self: Pin<&mut Reader>);

        #[qsignal]
        fn changed(self: Pin<&mut Reader>);
        #[qsignal]
        #[cxx_name = "handChanged"]
        fn hand_changed(self: Pin<&mut Reader>);
        #[qsignal]
        #[cxx_name = "tickingChanged"]
        fn ticking_changed(self: Pin<&mut Reader>);
        /// The reader pressed the button that accepts.
        #[qsignal]
        fn confirmed(self: Pin<&mut Reader>);
        /// There is nothing in this `Controller.Direction`.
        #[qsignal]
        fn nudged(self: Pin<&mut Reader>, direction: i32);
        /// The strip has to show the start of this page.
        #[qsignal]
        fn placed(self: Pin<&mut Reader>, page: i32);
        /// The strip has to move by most of a screen.
        #[qsignal]
        fn leapt(self: Pin<&mut Reader>, down: bool);
        /// The reader leaves the application.
        #[qsignal]
        fn left(self: Pin<&mut Reader>);
    }

    impl cxx_qt::Threading for Reader {}
    impl cxx_qt::Constructor<(ReaderSetup,), NewArguments = (ReaderSetup,)> for Reader {}
}

use ffi::{Reader, ReaderSetup};

type Object = cxx_qt_lib::QMap<cxx_qt_lib::QMapPair_QString_QVariant>;

/// A type of this module, which cxx-qt asks for.
pub struct ReaderRust {
    table: Table,
    ticking: bool,
    text_entry: UniquePtr<TextEntryView>,
}

/// An index that QML gives; nothing is at that of a negative one.
fn index(index: i32) -> usize {
    usize::try_from(index).unwrap_or(usize::MAX)
}

impl Reader {
    fn state(&self) -> &State {
        &self.table.state
    }

    pub fn button_labels(&self) -> i32 {
        match self.table.hand.labels {
            Labels::Position => ButtonLabels::Position,
            Labels::Xbox => ButtonLabels::Xbox,
            Labels::PlayStation => ButtonLabels::PlayStation,
            Labels::Nintendo => ButtonLabels::Nintendo,
            Labels::Remote => ButtonLabels::Remote,
        }
        .repr
    }

    pub fn confirms_right(&self) -> bool {
        self.table.hand.confirms_right
    }

    pub fn page(&self) -> ffi::Page {
        match self.state().page() {
            Page::Home => ffi::Page::Home,
            Page::Grid => ffi::Page::Grid,
            Page::Series => ffi::Page::Series,
            Page::Reading => ffi::Page::Pages,
            Page::Asking => ffi::Page::Asking,
            Page::Settings => ffi::Page::Settings,
        }
    }

    pub fn over(&self) -> ffi::Over {
        match self.state().dialog().map(|(dialog, _)| dialog) {
            None => ffi::Over::NothingOver,
            Some(Dialog::Quit) => ffi::Over::Quitting,
            Some(Dialog::SignOut) => ffi::Over::SigningOut,
            Some(Dialog::Book { .. }) => ffi::Over::OfBook,
            Some(Dialog::Removal { of_series: true }) => ffi::Over::RemovingSeries,
            Some(Dialog::Removal { of_series: false }) => ffi::Over::RemovingBook,
            Some(Dialog::Unreadable(Unreadable::Damaged)) => ffi::Over::Damaged,
            Some(Dialog::Unreadable(Unreadable::Unsupported)) => ffi::Over::Unsupported,
            Some(Dialog::Unreadable(Unreadable::Unreachable)) => ffi::Over::Unreachable,
            Some(Dialog::Unreadable(Unreadable::Failed)) => ffi::Over::Failed,
        }
    }

    pub fn over_focus(&self) -> i32 {
        let focus = self.state().dialog().map(|(_, focus)| focus);
        focus.and_then(|it| i32::try_from(it).ok()).unwrap_or(-1)
    }

    pub fn touch(&self) -> bool {
        self.table.touch
    }

    pub fn opening(&self) -> bool {
        self.state().is_opening()
    }

    pub fn edition(&self) -> i32 {
        self.state().edition()
    }

    pub fn home(&self) -> Object {
        view::home(self.state()).0
    }

    pub fn featured(&self) -> Object {
        view::featured(self.state()).0
    }

    pub fn grid(&self) -> Object {
        view::grid(self.state()).0
    }

    pub fn series(&self) -> Object {
        view::series_page(self.state()).0
    }

    pub fn reading(&self) -> Object {
        view::reading(self.state()).0
    }

    pub fn settings(&self) -> Object {
        view::settings(self.state()).0
    }

    pub fn asking(&self) -> Object {
        view::asking(self.state()).0
    }

    pub fn text_entry(&self) -> *mut TextEntryView {
        self.text_entry.as_mut_ptr()
    }

    pub fn typing(&self) -> bool {
        self.state().is_typing()
    }

    pub fn ticking(&self) -> bool {
        self.ticking
    }

    pub fn home_top_at(&self, top: i32) -> Object {
        view::home_top(self.state(), index(top)).0
    }

    pub fn home_row_at(&self, row: i32) -> Object {
        view::home_row(self.state(), index(row)).0
    }

    pub fn home_card_at(&self, row: i32, column: i32) -> Object {
        view::home_card(self.state(), index(row), index(column)).0
    }

    pub fn grid_card_at(&self, card: i32) -> Object {
        view::grid_card(self.state(), index(card)).0
    }

    pub fn book_at(&self, book: i32) -> Object {
        view::series_book(self.state(), index(book)).0
    }

    pub fn spread_at(&self, spread: i32) -> Object {
        view::spread(self.state(), index(spread)).0
    }

    pub fn strip_page_at(&self, page: i32) -> Object {
        view::strip_page(self.state(), index(page)).0
    }

    /// Starts the threads that work for the reader, as [`Table::start`].
    pub fn start(
        mut self: Pin<&mut Self>,
        directories: Vec<PathBuf>,
    ) -> std::io::Result<Arc<Gallery>> {
        let reader = self.qt_thread();
        self.as_mut().rust_mut().table.start(
            directories,
            Arc::new(move |news| {
                let taken = reader.queue(move |mut reader| {
                    reader.as_mut().rust_mut().table.learn(news);
                    reader.show();
                });
                taken.is_ok()
            }),
        )
    }

    pub fn press(self: Pin<&mut Self>, button: ffi::Button) {
        if let Some(button) = button.meaning() {
            self.hear(Heard::Button(Device::Keyboard, Change::Pressed(button)));
        }
    }

    pub fn release(self: Pin<&mut Self>, button: ffi::Button) {
        if let Some(button) = button.meaning() {
            self.hear(Heard::Button(Device::Keyboard, Change::Released(button)));
        }
    }

    pub fn hear(mut self: Pin<&mut Self>, heard: Heard) {
        let outcome = self.as_mut().rust_mut().table.hear(heard);
        if matches!(heard, Heard::Hand(_)) {
            self.as_mut().hand_changed();
        }
        if matches!(
            (heard, outcome),
            (
                Heard::Button(_, Change::Pressed(_)),
                Outcome::Acted(Button::Confirm)
            )
        ) {
            self.as_mut().confirmed();
        }
        self.show_after(outcome != Outcome::Nothing);
    }

    pub fn type_key(mut self: Pin<&mut Self>, key: i32, text: &QString, pressed: bool) {
        let key = HardwareKey { repr: key };
        for input in Input::of_key(key, &text.to_string(), pressed) {
            self.as_mut().type_in(input);
        }
    }

    pub fn touch_keyboard(self: Pin<&mut Self>, finger: i32, phase: i32, x: f64, y: f64) {
        self.type_in(Input::Touch {
            finger,
            phase: TouchPhase { repr: phase }.into(),
            x,
            y,
        });
    }

    pub fn place_caret(self: Pin<&mut Self>, position: i32) {
        if let Some(asking) = self.state().asking() {
            let index = char_index(&asking.entry.text(), position);
            self.type_in(Input::PlaceCaret(index));
        }
    }

    pub fn cancel_typing(self: Pin<&mut Self>) {
        self.type_in(Input::Cancel);
    }

    pub fn let_keys_go(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().table.let_keys_go();
        self.show();
    }

    fn type_in(mut self: Pin<&mut Self>, input: Input) {
        let outcome = self.as_mut().rust_mut().table.type_in(input);
        self.show_after(outcome != Outcome::Nothing);
    }

    pub fn tick(mut self: Pin<&mut Self>) {
        let has_acted = self.as_mut().rust_mut().table.tick();
        self.show_after(has_acted);
    }

    pub fn touched(self: Pin<&mut Self>) {
        if !self.table.touch {
            self.by_touch(|_| ());
        }
    }

    pub fn choose(self: Pin<&mut Self>, row: i32, column: i32) {
        self.by_touch(|state| state.choose(index(row), index(column)));
    }

    pub fn choose_long(self: Pin<&mut Self>, column: i32) {
        self.by_touch(|state| state.choose_long(index(column)));
    }

    pub fn go_back(self: Pin<&mut Self>) {
        self.by_touch(State::choose_back);
    }

    pub fn go_aside(self: Pin<&mut Self>, right: bool) {
        self.touch_pages(|reading| reading.go_aside(right));
    }

    pub fn turn_page(self: Pin<&mut Self>, forward: bool) {
        self.touch_pages(|reading| reading.turn(forward));
    }

    pub fn toggle_controls(self: Pin<&mut Self>) {
        self.touch_pages(Reading::toggle_controls);
    }

    pub fn zoom_at(self: Pin<&mut Self>, zoom: f64, x: f64, y: f64) {
        self.touch_pages(|reading| reading.zoom_at(zoom, (x, y)));
    }

    pub fn drag(self: Pin<&mut Self>, x: f64, y: f64) {
        self.touch_pages(|reading| reading.drag(x, y));
    }

    pub fn seek_to(self: Pin<&mut Self>, spread: i32) {
        self.touch_pages(|reading| reading.seek_to(index(spread)));
    }

    pub fn come_back(self: Pin<&mut Self>) {
        self.touch_pages(Reading::come_back);
    }

    pub fn see(self: Pin<&mut Self>, page: i32) {
        self.adapt(|state| state.with_reading(|reading| reading.see(index(page))));
    }

    pub fn end(self: Pin<&mut Self>) {
        self.adapt(|state| state.with_reading(Reading::end));
    }

    pub fn resize(mut self: Pin<&mut Self>, width: f64, height: f64, density: f64) {
        self.as_mut().rust_mut().table.density = density;
        self.adapt(|state| state.resize((width, height)));
    }

    /// Nothing that is seen changes with it.
    pub fn set_columns(mut self: Pin<&mut Self>, columns: i32) {
        let mut reader = self.as_mut().rust_mut();
        reader.table.state.set_columns(index(columns));
    }

    /// Nothing that is seen changes until the answer.
    pub fn rest(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().table.adapt(State::rest);
    }

    fn touch_pages(self: Pin<&mut Self>, act: impl FnOnce(&mut Reading)) {
        self.by_touch(|state| state.with_reading(act));
    }

    fn by_touch(mut self: Pin<&mut Self>, act: impl FnOnce(&mut State)) {
        self.as_mut().rust_mut().table.touch(act);
        self.show_after(true);
    }

    fn adapt(mut self: Pin<&mut Self>, act: impl FnOnce(&mut State)) {
        self.as_mut().rust_mut().table.adapt(act);
        self.show_after(true);
    }

    fn show_after(mut self: Pin<&mut Self>, has_acted: bool) {
        let ticking = self.table.is_ticking();
        if self.ticking != ticking {
            self.as_mut().rust_mut().ticking = ticking;
            self.as_mut().ticking_changed();
        }
        if has_acted {
            self.show();
        }
    }

    fn show(mut self: Pin<&mut Self>) {
        let mut state = self.as_mut().rust_mut();
        let ReaderRust {
            table, text_entry, ..
        } = &mut *state;
        if let Some(view) = text_entry.as_mut() {
            view.publish(table.state.asking().map(|asking| &asking.entry));
        }
        let signs = table.state.take_signs();
        let has_left = table.state.has_left();
        self.as_mut().changed();
        // Once the pages are there.
        for sign in signs {
            match sign {
                Sign::Nudge(direction) => self.as_mut().nudged(design_direction(direction)),
                Sign::Place(page) => {
                    let page = i32::try_from(page).unwrap_or(i32::MAX);
                    self.as_mut().placed(page);
                }
                Sign::Leap(down) => self.as_mut().leapt(down),
            }
        }
        if has_left {
            self.left();
        }
    }
}

fn design_direction(direction: Option<Direction>) -> i32 {
    match direction {
        None => DesignDirection::InPlace,
        Some(Direction::Up) => DesignDirection::Up,
        Some(Direction::Down) => DesignDirection::Down,
        Some(Direction::Left) => DesignDirection::Left,
        Some(Direction::Right) => DesignDirection::Right,
    }
    .repr
}

impl ffi::Button {
    fn meaning(self) -> Option<Button> {
        match self {
            Self::Up => Some(Button::Up),
            Self::Down => Some(Button::Down),
            Self::Left => Some(Button::Left),
            Self::Right => Some(Button::Right),
            Self::Confirm => Some(Button::Confirm),
            Self::Back => Some(Button::Back),
            Self::Action => Some(Button::Action),
            Self::Menu => Some(Button::Menu),
            Self::Previous => Some(Button::Previous),
            Self::Next => Some(Button::Next),
            Self::Smaller => Some(Button::LeftTrigger),
            Self::Larger => Some(Button::RightTrigger),
            _ => None,
        }
    }
}

impl cxx_qt::Constructor<(ReaderSetup,)> for Reader {
    type BaseArguments = ();
    type InitializeArguments = ();
    type NewArguments = (ReaderSetup,);

    fn route_arguments(
        arguments: (ReaderSetup,),
    ) -> (
        Self::NewArguments,
        Self::BaseArguments,
        Self::InitializeArguments,
    ) {
        (arguments, (), ())
    }

    fn new((setup,): (ReaderSetup,)) -> ReaderRust {
        *setup.state
    }

    fn initialize(self: Pin<&mut Self>, (): ()) {}
}

/// A reader with this state, on the thread of the Qt event loop.
pub fn new(table: Table) -> UniquePtr<Reader> {
    ffi::new_reader(ReaderSetup {
        state: Box::new(ReaderRust {
            table,
            ticking: false,
            text_entry: TextEntryView::create(),
        }),
    })
}
