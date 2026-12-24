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
    env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| env::home_dir().map(|home| home.join(".local/state")))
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

/// Replaces a file at once, so that it is never half written. Only its owner
/// reads it.
pub fn keep(file: &Path, content: &impl Serialize) -> io::Result<()> {
    let directory = file.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(directory)?;
    let mut new = NamedTempFile::new_in(directory)?;
    new.write_all(&serde_json::to_vec(content)?)?;
    new.as_file().sync_all()?;
    new.persist(file)?;
    Ok(())
}
