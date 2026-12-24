//! The shelves that are there: that of the drives, and that of the server that
//! is linked, if any.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::drive::Drives;
use crate::server::{self, Account};
use crate::shelf::{Error, Key, Result, Shelf, ShelfId};
use crate::state::DRIVES;

pub struct Shelves {
    drives: Arc<Drives>,
    linked: Mutex<Linked>,
}

struct Linked {
    server: Option<Server>,
    /// What was given to one server never stands for another.
    next: ShelfId,
}

struct Server {
    id: ShelfId,
    address: String,
    shelf: Arc<dyn Shelf>,
}

impl Shelves {
    pub fn new(drives: Arc<Drives>) -> Self {
        Self {
            drives,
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
    pub fn link(&self, account: &Account) -> ShelfId {
        let mut linked = self.linked();
        let id = linked.next;
        linked.next += 1;
        linked.server = Some(Server {
            id,
            address: account.address.clone(),
            shelf: server::open(account, id),
        });
        id
    }

    pub fn unlink(&self) {
        self.linked().server = None;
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
    /// were in between.
    pub fn lasting_name(&self, key: &Key) -> String {
        let linked = self.linked();
        match linked
            .server
            .as_ref()
            .filter(|server| server.id == key.shelf)
        {
            Some(server) => format!("{} {}", server.address, key.id),
            None => key.id.clone(),
        }
    }
}
