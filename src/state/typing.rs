//! What the reader types: the way to a server, or what to look for.

use hearth_design::text_entry::{
    Button as Key, Charset, Input, Kind, Limit, Reply, Request, TextEntry,
};

use super::{Order, Page, Sign, State, Subject};
use crate::server::{self, Account, Found};
use crate::shelf::ShelfId;

/// Longer than any address, name, password or title, in characters.
const LONGEST: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Question {
    Address,
    Name,
    Password,
    Search,
}

/// Why what was typed did not do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    Unreachable,
    Untrusted,
    /// Something else answers at this address.
    NoServer,
    TooOld,
    Refused,
    Failed,
}

impl From<&server::Error> for Trouble {
    fn from(error: &server::Error) -> Self {
        match error {
            server::Error::Unreachable(_) => Self::Unreachable,
            server::Error::Untrusted(_) => Self::Untrusted,
            server::Error::Refused => Self::Refused,
            server::Error::TooOld => Self::TooOld,
            server::Error::Unknown => Self::NoServer,
            server::Error::Failed(_) => Self::Failed,
        }
    }
}

#[derive(Debug)]
pub struct Asking {
    pub question: Question,
    pub entry: TextEntry,
    /// The server is to answer.
    pub waiting: bool,
    pub trouble: Option<Trouble>,
    found: Option<Found>,
    address: String,
    name: String,
}

impl Asking {
    /// The kind of the server that was found, if any.
    pub fn server(&self) -> Option<server::Kind> {
        self.found.as_ref().map(|found| found.kind)
    }
}

impl State {
    pub(super) fn learn_found(&mut self, found: server::Result<Found>) {
        let Some(asking) = &mut self.asking else {
            return;
        };
        if !asking.waiting || asking.question != Question::Address {
            return;
        }
        asking.waiting = false;
        match found {
            Ok(found) => {
                asking.found = Some(found);
                self.ask_text(Question::Name);
            }
            Err(error) => asking.trouble = Some(Trouble::from(&error)),
        }
    }

    pub(super) fn learn_account(&mut self, account: server::Result<(ShelfId, Account)>) {
        match account {
            // The reader gave up in the meantime.
            Ok(_) if !self.asking.as_ref().is_some_and(|asking| asking.waiting) => {
                self.orders.push(Order::SignOut);
            }
            Ok((shelf, account)) => {
                self.forget_server();
                self.server = Some((shelf, account));
                self.asking = None;
                self.pages = vec![Page::Home];
                self.home.row = None;
                self.load_home();
                self.home.arrange(&self.shelves());
            }
            Err(error) => {
                if let Some(asking) = &mut self.asking {
                    asking.waiting = false;
                    asking.trouble = Some(Trouble::from(&error));
                }
            }
        }
    }

    pub(super) fn ask_text(&mut self, question: Question) {
        let before = self.asking.take();
        let (found, address, name) = before.map_or_else(
            || {
                // Signing in again starts from what is known.
                let known = self.server();
                let address = known.map(|account| account.address.clone());
                let name = known.map(|account| account.name.clone());
                (None, address.unwrap_or_default(), name.unwrap_or_default())
            },
            |asking| (asking.found, asking.address, asking.name),
        );
        let (text, kind, charset) = match question {
            Question::Address => (&*address, Kind::Address, Charset::VisibleAscii),
            Question::Name => (&*name, Kind::Text, Charset::Any),
            Question::Password => ("", Kind::Password, Charset::Any),
            Question::Search => ("", Kind::Text, Charset::Any),
        };
        let request = Request {
            text: text.to_owned(),
            kind,
            min_chars: 1,
            max: Limit::Chars(LONGEST),
            charset,
        };
        self.asking = Some(Asking {
            question,
            entry: TextEntry::new(request, self.preferences.arrangement),
            waiting: false,
            trouble: None,
            found,
            address,
            name,
        });
        if self.page() != Page::Asking {
            self.pages.push(Page::Asking);
        }
    }

    /// Gives the keyboard what happens while it is open.
    pub fn type_in(&mut self, now_ms: u64, input: Input) {
        let Some(asking) = &mut self.asking else {
            return;
        };
        if asking.waiting && input != Input::Tick {
            if matches!(input, Input::Pressed(Key::Back) | Input::Cancel) {
                // Only the last choice is taken back.
                asking.waiting = false;
            }
            return;
        }
        let before = asking.entry.given_back();
        let reply = asking.entry.handle(now_ms, input);
        if asking.entry.given_back() != before {
            asking.trouble = None;
        }
        match reply {
            Reply::Nothing => {}
            Reply::Boundary(direction) => self.signs.push(Sign::Nudge(direction)),
            Reply::Arranged(arrangement) => {
                self.preferences.arrangement = arrangement;
                self.orders.push(Order::Keep(self.preferences));
            }
            Reply::Cancelled => match asking.question {
                Question::Password => self.ask_text(Question::Name),
                Question::Name => self.ask_text(Question::Address),
                Question::Address | Question::Search => self.go_back(),
            },
            Reply::Done(text) => {
                // It stays open under the answer, which may ask to correct it.
                asking.entry.handle(now_ms, Input::ReleaseAll);
                self.typed(text);
            }
        }
    }

    /// When [`Input::Tick`] is due, if ever.
    pub fn typing_deadline_ms(&self) -> Option<u64> {
        self.asking.as_ref()?.entry.next_deadline_ms()
    }

    fn typed(&mut self, text: String) {
        let Some(asking) = &mut self.asking else {
            return;
        };
        asking.trouble = None;
        match asking.question {
            Question::Address => {
                asking.address.clone_from(&text);
                asking.waiting = true;
                self.orders.push(Order::Find(text));
            }
            Question::Name => {
                asking.name = text;
                self.ask_text(Question::Password);
            }
            Question::Password => {
                if let Some(found) = asking.found.clone() {
                    asking.waiting = true;
                    self.orders.push(Order::SignIn {
                        found,
                        name: asking.name.clone(),
                        password: text,
                    });
                }
            }
            Question::Search => {
                self.go_back();
                self.orders.push(Order::Search(text.clone()));
                self.open_grid(Subject::Search(text));
            }
        }
    }
}
