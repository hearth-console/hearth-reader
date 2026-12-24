//! The shelves that are there: that of the drives, and that of the server that
//! is linked, if any.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tracing::warn;

use crate::backed::Backed;
use crate::copies::{Copies, Store};
use crate::drive::Drives;
use crate::server::{self, Account, Kind};
use crate::shelf::{Error, Key, Result, Series, Shelf, ShelfId};
use crate::state::DRIVES;

pub struct Shelves {
    drives: Arc<Drives>,
    store: Store,
    /// Where the reader is in the books of a server that cannot be told.
    places: PathBuf,
    linked: Mutex<Linked>,
}

struct Linked {
    server: Option<Server>,
    /// What was given to one server never stands for another.
    next: ShelfId,
}

struct Server {
    id: ShelfId,
    kind: Kind,
    /// Its address and the account: what belongs to a reader is not for another.
    name: String,
    shelf: Arc<dyn Shelf>,
    copies: Option<Kept>,
}

/// What is kept of a server on this device.
struct Kept {
    copies: Arc<Copies>,
    /// Where they come from. It is not the shelf that the reader reads from: each
    /// closes its own books.
    from: Arc<dyn Shelf>,
}

impl Linked {
    /// Nothing that still holds the copies writes there any more.
    fn close(&mut self) {
        if let Some(server) = self.server.take() {
            server.shelf.retire();
            if let Some(kept) = server.copies {
                kept.copies.close();
                kept.from.retire();
            }
        }
    }
}

impl Shelves {
    pub fn new(drives: Arc<Drives>, store: Store, places: PathBuf) -> Self {
        Self {
            drives,
            store,
            places,
            linked: Mutex::new(Linked {
                server: None,
                next: DRIVES + 1,
            }),
        }
    }

    fn linked(&self) -> MutexGuard<'_, Linked> {
        self.linked.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Puts the server of this account in the place of the one before.
    pub fn link(&self, account: &Account) -> io::Result<ShelfId> {
        let mut linked = self.linked();
        let id = linked.next;
        linked.next += 1;
        let name = format!("{} {}", account.address, account.name);
        let open = || server::open(account, id, &self.places);
        let mut shelf = open()?;
        linked.close();
        let copies = match self.store.open(&name, id) {
            Ok(copies) => {
                let copies = Arc::new(copies);
                shelf = Arc::new(Backed::new(shelf, Arc::clone(&copies)));
                Some(Kept {
                    copies,
                    from: open()?,
                })
            }
            // The server can be read without them.
            Err(error) => {
                warn!(%error, "no book can be kept on this device");
                None
            }
        };
        linked.server = Some(Server {
            id,
            kind: account.kind,
            name,
            shelf,
            copies,
        });
        Ok(id)
    }

    /// Stops the copy of a book that is not wanted any more.
    pub fn stop_unwanted(&self) {
        if let Some((from, copies)) = self.copied()
            && let Some(book) = copies.under_way()
            && !copies.wants(&book)
        {
            from.close(&book);
        }
    }

    /// The series of all the shelves that have these words, and what is wrong with
    /// those that do not answer.
    pub fn search(&self, words: &str) -> (Vec<Series>, Option<Error>) {
        let mut found = Vec::new();
        let mut failure = None;
        for (id, shelf) in self.all() {
            match shelf.search(words) {
                Ok(series) => found.extend(series),
                Err(error) => {
                    let copies = self.copies(id);
                    found.extend(copies.into_iter().flat_map(|it| it.search(words)));
                    failure = Some(error);
                }
            }
        }
        (found, failure)
    }

    /// What the names of the books of a catalogue start with: only this device
    /// knows them.
    pub fn catalogue(&self) -> Option<String> {
        let linked = self.linked();
        let server = linked.server.as_ref()?;
        (!server.kind.is_told_places()).then(|| format!("{} ", server.name))
    }

    /// Forgets the server, and removes what is kept of it.
    pub fn unlink(&self) -> io::Result<()> {
        self.linked().close();
        let forgotten = match fs::remove_file(&self.places) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            forgotten => forgotten,
        };
        self.store.clear().and(forgotten)
    }

    /// The copies of the books of this server.
    pub fn copies(&self, id: ShelfId) -> Option<Arc<Copies>> {
        let linked = self.linked();
        let server = linked.server.as_ref().filter(|server| server.id == id)?;
        Some(Arc::clone(&server.copies.as_ref()?.copies))
    }

    /// The server to copy from, and the copies.
    pub fn copied(&self) -> Option<(Arc<dyn Shelf>, Arc<Copies>)> {
        let linked = self.linked();
        let kept = linked.server.as_ref()?.copies.as_ref()?;
        Some((Arc::clone(&kept.from), Arc::clone(&kept.copies)))
    }

    pub fn of(&self, id: ShelfId) -> Result<Arc<dyn Shelf>> {
        if id == DRIVES {
            return Ok(Arc::clone(&self.drives) as Arc<dyn Shelf>);
        }
        let linked = self.linked();
        let server = linked.server.as_ref().filter(|server| server.id == id);
        server
            .map(|server| Arc::clone(&server.shelf))
            .ok_or(Error::Gone)
    }

    fn all(&self) -> Vec<(ShelfId, Arc<dyn Shelf>)> {
        let linked = self.linked();
        let server = linked.server.iter();
        let server = server.map(|server| (server.id, Arc::clone(&server.shelf)));
        let drives = Arc::clone(&self.drives) as Arc<dyn Shelf>;
        server.chain([(DRIVES, drives)]).collect()
    }

    /// What this is called from one run to the next, and whatever the servers
    /// were in between; `None` when its server is not linked any more.
    pub fn lasting_name(&self, key: &Key) -> Option<String> {
        if key.shelf == DRIVES {
            return Some(key.id.clone());
        }
        let linked = self.linked();
        let server = linked.server.as_ref().filter(|it| it.id == key.shelf)?;
        Some(format!("{} {}", server.name, key.id))
    }

    /// The book of the server that is linked which has this lasting name.
    pub fn book(&self, name: &str) -> Option<Key> {
        let linked = self.linked();
        let server = linked.server.as_ref()?;
        let id = name.strip_prefix(&server.name)?.strip_prefix(' ')?;
        Some(Key {
            shelf: server.id,
            id: id.to_owned(),
        })
    }
}
