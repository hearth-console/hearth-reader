//! What Hearth does for the applications that it runs. Nothing else asks
//! whether it is there.

use std::env;

/// The socket on which it tells them things.
const SOCKET: &str = "HEARTH_APP";
/// Where it shows the drives plugged into the console.
pub const DRIVES: &str = "/run/hearth/drives";

/// Whether the button that confirms is always the bottom one for the
/// application: the console swaps it with the right one itself, on the
/// controllers that want it.
pub fn swaps_confirm() -> bool {
    env::var_os(SOCKET).is_some()
}
