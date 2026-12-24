//! The files that the application keeps for the user who runs it.

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;
use tempfile::NamedTempFile;

const DIRECTORY: &str = "hearth-reader";

/// Where what must last is kept. `None` without a home.
pub fn state() -> Option<PathBuf> {
    directory("XDG_STATE_HOME", ".local/state")
}

/// Where the books are kept that are read without their server.
pub fn data() -> Option<PathBuf> {
    directory("XDG_DATA_HOME", ".local/share")
}

/// What can be fetched again.
pub fn cache() -> Option<PathBuf> {
    directory("XDG_CACHE_HOME", ".cache")
}

/// In bytes: what is left free on the device, for all that the system writes.
const RESERVE: u64 = 1 << 29;

/// How much is free there, in bytes.
pub fn room(directory: &Path) -> io::Result<u64> {
    let there = rustix::fs::statvfs(directory)?;
    Ok(there.f_bavail.saturating_mul(there.f_frsize))
}

/// Fails when a file of this length would leave too little room there.
pub fn make_sure_of_room(directory: &Path, length: u64) -> io::Result<()> {
    if room(directory)? < length.saturating_add(RESERVE) {
        return Err(io::ErrorKind::StorageFull.into());
    }
    Ok(())
}

fn directory(variable: &str, at_home: &str) -> Option<PathBuf> {
    env::var_os(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| env::home_dir().map(|home| home.join(at_home)))
        .map(|directory| directory.join(DIRECTORY))
}

/// What a file holds, as [`keep`] wrote it; `None` when there is none.
pub fn read<T: DeserializeOwned>(file: &Path) -> io::Result<Option<T>> {
    match fs::read(file) {
        Ok(kept) => Ok(Some(serde_json::from_slice(&kept)?)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Keeps something for [`read`] to find.
pub fn keep(file: &Path, content: &impl Serialize) -> io::Result<()> {
    write(file, &serde_json::to_vec(content)?)
}

/// Replaces a file at once, so that it is never half written. Only its owner
/// reads it.
pub fn write(file: &Path, content: &[u8]) -> io::Result<()> {
    let directory = file.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(directory)?;
    let mut new = NamedTempFile::new_in(directory)?;
    new.write_all(content)?;
    new.as_file().sync_all()?;
    new.persist(file)?;
    Ok(())
}
