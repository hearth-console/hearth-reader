//! What is remembered of each book or series, from one run to the next.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;
use tracing::warn;

use crate::files;

/// Where a damaged file goes.
fn aside(file: &Path) -> PathBuf {
    file.with_extension("damaged")
}

fn remove(file: &Path) -> io::Result<()> {
    match fs::remove_file(file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        removed => removed,
    }
}

/// Removes the file of some notes, and what was set aside of it.
pub fn discard(file: &Path) -> io::Result<()> {
    remove(file).and(remove(&aside(file)))
}

/// One note for each of them, in a file.
#[derive(Debug)]
pub struct Notes<T> {
    file: PathBuf,
    notes: BTreeMap<String, T>,
    /// The file holds all of them.
    is_written: bool,
}

impl<T: Clone + PartialEq + Serialize + DeserializeOwned> Notes<T> {
    /// The notes kept in `file`, which is written with the first one. A damaged
    /// file is set aside, and leaves none.
    pub fn open(file: PathBuf) -> io::Result<Self> {
        let notes = match files::read(&file) {
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
                ) =>
            {
                let aside = aside(&file);
                warn!(%error, ?aside, "what was remembered cannot be read");
                fs::rename(&file, aside)?;
                BTreeMap::new()
            }
            read => read?.unwrap_or_default(),
        };
        Ok(Self {
            file,
            notes,
            is_written: true,
        })
    }

    pub fn of(&self, name: &str) -> Option<T> {
        self.notes.get(name).cloned()
    }

    pub fn values(&self) -> impl Iterator<Item = &T> {
        self.notes.values()
    }

    pub fn all(&self) -> BTreeMap<String, T> {
        self.notes.clone()
    }

    pub fn keep(&mut self, name: &str, note: T) -> io::Result<()> {
        if self.is_written && self.notes.get(name) == Some(&note) {
            return Ok(());
        }
        self.notes.insert(name.to_owned(), note);
        self.write()
    }

    pub fn forget(&mut self, name: &str) -> io::Result<()> {
        self.notes.remove(name);
        self.write()
    }

    /// Forgets all those whose names start like this. What was set aside may
    /// hold some too.
    pub fn forget_all(&mut self, start: &str) -> io::Result<()> {
        self.notes.retain(|name, _| !name.starts_with(start));
        self.write().and(remove(&aside(&self.file)))
    }

    fn write(&mut self) -> io::Result<()> {
        self.is_written = false;
        files::keep(&self.file, &self.notes)?;
        self.is_written = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn a_note_is_found_again_until_it_is_forgotten() -> TestResult {
        let directory = tempfile::tempdir()?;
        let file = directory.path().join("state/places.json");

        let mut places = Notes::open(file.clone())?;
        assert_eq!(places.of("book"), None);
        places.keep("book", 100.0)?;
        places.keep("book", 252.3)?;
        places.keep("other", 10.0)?;

        let mut places = Notes::open(file.clone())?;
        assert_eq!(places.of("book"), Some(252.3));
        places.forget("book")?;
        let places = Notes::open(file)?;
        assert_eq!(places.of("book"), None);
        assert_eq!(places.of("other"), Some(10.0));
        Ok(())
    }

    #[test]
    fn a_note_that_was_not_written_is_written_the_next_time() -> TestResult {
        let directory = tempfile::tempdir()?;
        let state = directory.path().join("state");
        fs::write(&state, "in the way")?;
        let mut places = Notes {
            file: state.join("places.json"),
            notes: BTreeMap::new(),
            is_written: true,
        };
        assert!(places.keep("book", 100.0).is_err());
        fs::remove_file(&state)?;
        places.keep("book", 100.0)?;
        assert_eq!(Notes::open(places.file)?.of("book"), Some(100.0));
        Ok(())
    }

    #[test]
    fn a_damaged_file_does_not_last() -> TestResult {
        let directory = tempfile::tempdir()?;
        for damaged in ["{\"book", "[]"] {
            let file = directory.path().join("places.json");
            fs::write(&file, damaged)?;
            Notes::open(file.clone())?.keep("book", 100.0)?;
            assert_eq!(Notes::open(file)?.of("book"), Some(100.0));
            let aside = directory.path().join("places.damaged");
            assert_eq!(fs::read_to_string(aside)?, damaged);
        }
        Ok(())
    }
}
