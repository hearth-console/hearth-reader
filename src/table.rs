//! What the window holds: the state, the threads that work for it, and who
//! holds which button.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use hearth_controller::buttons::{Button, Buttons, Device};
use hearth_controller::{Change, Hand, Heard};
use hearth_design::navigation::Direction;
use hearth_design::text_entry::{Button as Key, Input};
use tracing::warn;

use crate::copies::Store;
use crate::drive::Drives;
use crate::gallery::Gallery;
use crate::notes::Notes;
use crate::reading::Habit;
use crate::shelf;
use crate::shelves::Shelves;
use crate::state::{DRIVES, News, Page, Preferences, State};
use crate::worker::{Kept, Tell, Workers};

/// How many spreads after the one that is seen are read before they are asked
/// for.
const AHEAD: usize = 3;

/// What came of something that the reader did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Nothing,
    /// This button acted.
    Acted(Button),
    /// The on-screen keyboard took it.
    Typed,
}

pub struct Table {
    pub state: State,
    pub hand: Hand,
    /// Whether a finger acted last, and not a button.
    pub touch: bool,
    buttons: Buttons,
    /// Those that are held on the keyboard.
    keys: Vec<Button>,
    started: Instant,
    drives: Arc<Drives>,
    shelves: Arc<Shelves>,
    /// What the threads need, until the window is there to hear them.
    kept: Option<(Kept, Notes<Habit>)>,
    workers: Option<Workers>,
    gallery: Option<Arc<Gallery>>,
    /// How many pixels of the screen there are in each of the view.
    pub density: f64,
    /// What the gallery was told to prepare last.
    prepared: Option<(shelf::Key, Vec<(usize, u32)>)>,
}

impl Table {
    /// The preferences are those of a reader who chose nothing yet.
    pub fn open(
        kept: Kept,
        store: Store,
        drives: Arc<Drives>,
        preferences: Preferences,
    ) -> io::Result<Self> {
        let shelves = Arc::new(Shelves::new(Arc::clone(&drives), store, kept.read()));
        let account = kept.account().unwrap_or_else(|error| {
            warn!(%error, "the server has to be linked again");
            None
        });
        let preferences = kept
            .preferences()
            .unwrap_or_else(|error| {
                warn!(%error, "the settings have to be chosen again");
                None
            })
            .unwrap_or(preferences);
        let habits = kept.habits()?;
        let server = account
            .map(|account| Ok::<_, io::Error>((shelves.link(&account)?, account)))
            .transpose()?;
        Ok(Self {
            state: State::new(server, preferences),
            hand: Hand::default(),
            touch: false,
            buttons: Buttons::default(),
            keys: Vec::new(),
            started: Instant::now(),
            drives,
            shelves,
            kept: Some((kept, habits)),
            workers: None,
            gallery: None,
            density: 1.0,
            prepared: None,
        })
    }

    /// Starts the threads, which end with this, and gives the pictures that
    /// they read. Only these directories are shown, if any, and else the drives.
    pub fn start(&mut self, directories: Vec<PathBuf>, tell: Tell) -> io::Result<Arc<Gallery>> {
        let learn = Arc::clone(&tell);
        let gallery = Arc::new(Gallery::open(
            Arc::clone(&self.shelves),
            Box::new(move |book, page, size| {
                learn(News::Size(book, page, size));
            }),
        )?);
        self.gallery = Some(Arc::clone(&gallery));
        if let Some((kept, habits)) = self.kept.take() {
            let shelves = Arc::clone(&self.shelves);
            self.workers = Some(Workers::start(shelves, kept, habits, Arc::clone(&tell))?);
        }
        if directories.is_empty() {
            let drives = Arc::clone(&self.drives);
            if let Err(error) = drives.follow(move || tell(News::Drives)) {
                warn!(%error, "the drives are not shown");
            }
        } else {
            self.drives.show(&directories);
        }
        self.obey();
        Ok(gallery)
    }

    /// Gives the threads what the state asks for.
    fn obey(&mut self) {
        let orders = self.state.take_orders();
        if let Some(workers) = &self.workers {
            for order in orders {
                workers.send(order);
            }
        }
        self.prepare();
    }

    /// Has the pages read that are seen and those that come next, before the view
    /// asks for them.
    fn prepare(&mut self) {
        let Some(gallery) = &self.gallery else {
            return;
        };
        let ahead = self.state.reading().map(|reading| {
            let pages = reading.ahead(AHEAD).into_iter();
            let pages = pages.map(|(page, width)| (page, (width * self.density).round() as u32));
            (reading.book.key.clone(), pages.collect())
        });
        if self.prepared != ahead {
            gallery.prepare(ahead.clone());
            self.prepared = ahead;
        }
    }

    pub fn learn(&mut self, news: News) {
        if matches!(news, News::Drives)
            && let Some(gallery) = &self.gallery
        {
            gallery.forget(DRIVES);
        }
        self.state.learn(news);
        self.obey();
    }

    pub fn hear(&mut self, heard: Heard) -> Outcome {
        let now = self.started.elapsed();
        match heard {
            Heard::Hand(hand) => {
                self.hand = hand;
                Outcome::Nothing
            }
            Heard::Button(device, Change::Pressed(button)) => {
                if device == Device::Keyboard {
                    self.keys.push(button);
                }
                if self.buttons.press(device, button, now) {
                    self.act(device, button)
                } else {
                    Outcome::Nothing
                }
            }
            Heard::Button(device, Change::Released(button)) => {
                if device == Device::Keyboard {
                    self.keys.retain(|key| *key != button);
                }
                self.state.release(button);
                // The keyboard shows what is held.
                let released = self.type_in(Input::Released(key(button)));
                match self.buttons.release(device, button, now) {
                    Some(button) => self.act(device, button),
                    None if released == Outcome::Nothing => Outcome::Acted(button),
                    None => released,
                }
            }
        }
    }

    /// The keyboard goes to another window: the releases of its keys will not
    /// come, and they are not meant to do anything here.
    pub fn let_keys_go(&mut self) {
        let now = self.started.elapsed();
        for button in std::mem::take(&mut self.keys) {
            self.state.release(button);
            self.buttons.release(Device::Keyboard, button, now);
        }
        self.type_in(Input::ReleaseAll);
    }

    /// Gives what the reader does to the on-screen keyboard, if it is there.
    pub fn type_in(&mut self, input: Input) -> Outcome {
        if self.state.page() != Page::Asking {
            return Outcome::Nothing;
        }
        self.state.type_in(self.now_ms(), input);
        self.obey();
        Outcome::Typed
    }

    fn now_ms(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn act(&mut self, device: Device, button: Button) -> Outcome {
        self.touch = false;
        if self.state.is_typing() {
            return self.type_in(Input::Pressed(key(button)));
        }
        let repeats = matches!(
            button,
            Button::Up
                | Button::Down
                | Button::Left
                | Button::Right
                | Button::Previous
                | Button::Next
        );
        if repeats {
            self.buttons.repeat(device);
        }
        self.state.press(button);
        self.obey();
        Outcome::Acted(button)
    }

    /// Does what a finger asks for.
    pub fn touch(&mut self, act: impl FnOnce(&mut State)) {
        self.touch = true;
        act(&mut self.state);
        self.obey();
    }

    /// Changes something that nobody asked for, as the size of the window.
    pub fn adapt(&mut self, act: impl FnOnce(&mut State)) {
        act(&mut self.state);
        self.obey();
    }

    /// Whether [`Self::tick`] has something to do later.
    pub fn is_ticking(&self) -> bool {
        self.buttons.repeats() || self.state.typing_deadline_ms().is_some()
    }

    /// Repeats the button that is held, as often as it is due. False when nothing happened.
    pub fn tick(&mut self) -> bool {
        let now = self.started.elapsed();
        let mut has_acted = false;
        while let Some(repeat) = self.buttons.due(now) {
            self.state.repeat(repeat);
            self.obey();
            has_acted = true;
        }
        let deadline = self.state.typing_deadline_ms();
        if deadline.is_some_and(|deadline| deadline <= self.now_ms()) {
            self.type_in(Input::Tick);
            has_acted = true;
        }
        has_acted
    }
}

/// What a button is for the on-screen keyboard.
fn key(button: Button) -> Key {
    match button {
        Button::Up => Key::Move(Direction::Up),
        Button::Down => Key::Move(Direction::Down),
        Button::Left => Key::Move(Direction::Left),
        Button::Right => Key::Move(Direction::Right),
        Button::Confirm => Key::Accept,
        Button::Back => Key::Back,
        Button::Action => Key::Action,
        Button::Context => Key::Context,
        Button::Menu => Key::Option,
        Button::Previous => Key::L1,
        Button::Next => Key::R1,
        Button::LeftTrigger => Key::L2,
        Button::RightTrigger => Key::R2,
    }
}
