//! Does again what a server could not hear, less and less often.

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

/// When to try again; twice as long each time.
const AFTER: Duration = Duration::from_secs(15);
const AFTER_MOST: Duration = Duration::from_mins(5);

/// Does it at once, each time that it is asked for, and for as long as it says
/// that something is left. Returns once nobody can ask any more, after a last
/// time.
pub fn until_done(asked: &Receiver<()>, mut act: impl FnMut() -> bool) {
    let mut pause = AFTER;
    let mut is_done = act();
    loop {
        let more = if is_done {
            asked.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            asked.recv_timeout(pause)
        };
        match more {
            Ok(()) => pause = AFTER,
            Err(RecvTimeoutError::Timeout) => pause = (2 * pause).min(AFTER_MOST),
            Err(RecvTimeoutError::Disconnected) => return,
        }
        for () in asked.try_iter() {}
        is_done = act();
    }
}
