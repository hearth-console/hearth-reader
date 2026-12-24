//! What the reader types: the way to a server, or what to look for.

use hearth_design::text_entry::{
    self, Button as Key, Charset, Input, Kind, Limit, Reply, TextEntry,
};

use super::{Order, Page, Request, Sign, State, Subject};
use crate::server::{self, Account, Found, Password};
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
    /// What the server is to answer.
    request: Option<Request>,
    pub trouble: Option<Trouble>,
    found: Option<Found>,
    address: String,
    name: String,
}

impl Asking {
    /// Whether the server is to answer.
    pub fn is_waiting(&self) -> bool {
        self.request.is_some()
    }

    /// The kind of the server that was found, if any.
    pub fn server(&self) -> Option<server::Kind> {
        self.found.as_ref().map(|found| found.kind)
    }
}

impl State {
    /// What the reader types, if this answers their last question and they did
    /// not give up.
    fn answered(&mut self, request: Request) -> Option<&mut Asking> {
        let asking = self.asking.as_mut()?;
        asking.request.take_if(|awaited| *awaited == request)?;
        Some(asking)
    }

    pub(super) fn learn_found(&mut self, request: Request, found: server::Result<Found>) {
        let Some(asking) = self.answered(request) else {
            return;
        };
        match found {
            Ok(found) if found.is_open => {
                asking.request = Some(request);
                self.orders.push(Order::SignIn {
                    request,
                    found,
                    name: String::new(),
                    password: Password(String::new()),
                });
            }
            Ok(found) => {
                asking.found = Some(found);
                self.ask_text(Question::Name);
            }
            Err(error) => asking.trouble = Some(Trouble::from(&error)),
        }
    }

    pub(super) fn learn_account(&mut self, request: Request, account: server::Result<Account>) {
        let Some(asking) = self.answered(request) else {
            return;
        };
        match account {
            Ok(account) => {
                self.asking = None;
                self.pages = vec![Page::Home];
                self.home.row = None;
                self.orders.push(Order::Link(account));
            }
            Err(error) => asking.trouble = Some(Trouble::from(&error)),
        }
    }

    pub(super) fn link(&mut self, shelf: ShelfId, account: Account) {
        self.forget_server();
        self.server = Some((shelf, account));
        self.load_home();
        self.home.arrange(&self.shelves());
    }

    pub(super) fn next_request(&mut self) -> Request {
        self.request += 1;
        self.request
    }

    pub(super) fn ask_text(&mut self, question: Question) {
        let before = self.asking.take();
        let (found, address, name) = before.map_or_else(
            || {
                // Signing in again starts from what is known.
                let known = self.server();
                let address = known.map(|account| account.site().to_owned());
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
        let request = text_entry::Request {
            text: text.to_owned(),
            kind,
            min_chars: 1,
            max: Limit::Chars(LONGEST),
            charset,
        };
        self.asking = Some(Asking {
            question,
            entry: TextEntry::new(request, self.preferences.arrangement),
            request: None,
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
        if asking.is_waiting() && input != Input::Tick {
            if matches!(input, Input::Pressed(Key::Back) | Input::Cancel) {
                // Only the last choice is taken back.
                asking.request = None;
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
        let request = self.next_request();
        let Some(asking) = &mut self.asking else {
            return;
        };
        asking.trouble = None;
        match asking.question {
            Question::Address => {
                asking.address.clone_from(&text);
                asking.request = Some(request);
                self.orders.push(Order::Find {
                    request,
                    address: text,
                });
            }
            Question::Name => {
                asking.name = text;
                self.ask_text(Question::Password);
            }
            Question::Password => {
                if let Some(found) = asking.found.clone() {
                    asking.request = Some(request);
                    self.orders.push(Order::SignIn {
                        request,
                        found,
                        name: asking.name.clone(),
                        password: Password(text),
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
