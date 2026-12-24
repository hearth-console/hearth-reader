//! Room for work that takes memory: what does not fit waits for the rest to be
//! done.

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

pub struct Room {
    taken: Mutex<Taken>,
    left: Condvar,
    most: Taken,
}

#[derive(Debug, Clone, Copy, Default)]
struct Taken {
    bytes: u64,
    tasks: usize,
}

/// A place in the room, until it is dropped.
pub struct Place<'a> {
    room: &'a Room,
    bytes: u64,
}

impl Room {
    pub fn new(bytes: u64, tasks: usize) -> Self {
        Self {
            taken: Mutex::default(),
            left: Condvar::new(),
            most: Taken { bytes, tasks },
        }
    }

    fn lock(&self) -> MutexGuard<'_, Taken> {
        self.taken.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits until there is room for this many bytes. What is larger than the
    /// room has it alone.
    pub fn enter(&self, bytes: u64) -> Place<'_> {
        let is_full = |taken: &mut Taken| {
            let is_alone = taken.tasks == 0;
            let fits = taken.bytes.saturating_add(bytes) <= self.most.bytes;
            !is_alone && !(fits && taken.tasks < self.most.tasks)
        };
        let mut taken = self
            .left
            .wait_while(self.lock(), is_full)
            .unwrap_or_else(PoisonError::into_inner);
        taken.bytes = taken.bytes.saturating_add(bytes);
        taken.tasks += 1;
        Place { room: self, bytes }
    }
}

impl Drop for Place<'_> {
    fn drop(&mut self) {
        let mut taken = self.room.lock();
        taken.bytes -= self.bytes;
        taken.tasks -= 1;
        drop(taken);
        self.room.left.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{self, TryRecvError};
    use std::thread;

    use super::*;

    #[test]
    fn what_does_not_fit_waits() {
        let room = Room::new(10, 2);
        let (enters, entered) = mpsc::channel();
        thread::scope(|scope| {
            let first = room.enter(4);
            let second = room.enter(4);
            for bytes in [1, 50] {
                let (room, enters) = (&room, enters.clone());
                scope.spawn(move || {
                    let place = room.enter(bytes);
                    // Whoever hears it finds the room as it says.
                    let _ = enters.send((bytes, room.lock().tasks));
                    drop(place);
                });
            }
            // Two are there, whatever they take.
            assert_eq!(entered.try_recv(), Err(TryRecvError::Empty));
            drop(first);
            assert_eq!(entered.recv(), Ok((1, 2)));
            assert_eq!(entered.try_recv(), Err(TryRecvError::Empty));
            drop(second);
            assert_eq!(entered.recv(), Ok((50, 1)));
        });
    }
}
