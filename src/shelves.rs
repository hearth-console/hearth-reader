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
use crate::server::{self, Account};
use crate::shelf::{Error, Key, Result, Shelf, ShelfId};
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
        if let Some(kept) = self.server.take().and_then(|server| server.copies) {
            kept.copies.close();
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
            name,
            shelf,
            copies,
        });
        Ok(id)
    }

    /// Holds no book any more, once the reader is done with them.
    pub fn close_books(&self) {
        for shelf in self.all() {
            shelf.close();
        }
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

    pub fn all(&self) -> Vec<Arc<dyn Shelf>> {
        let server = self
            .linked()
            .server
            .as_ref()
            .map(|it| Arc::clone(&it.shelf));
        let drives = Arc::clone(&self.drives) as Arc<dyn Shelf>;
        server.into_iter().chain([drives]).collect()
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
