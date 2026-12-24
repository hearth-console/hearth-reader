//! What is remembered of each book or series, from one run to the next.

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;

use serde::Serialize;
use serde::de::DeserializeOwned;
use tracing::warn;

use crate::files;

/// One note for each of them, in a file.
#[derive(Debug)]
pub struct Notes<T> {
    file: PathBuf,
    notes: BTreeMap<String, T>,
    /// The file holds all of them.
    is_written: bool,
}

impl<T: Clone + PartialEq + Serialize + DeserializeOwned> Notes<T> {
    /// The notes kept in `file`, which is written with the first one. None are
    /// left in a damaged file.
    pub fn open(file: PathBuf) -> io::Result<Self> {
        let notes = match files::read(&file) {
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
                ) =>
            {
                warn!(%error, "what was remembered is lost");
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

    pub fn of(&self, title: &str) -> Option<T> {
        self.notes.get(title).cloned()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &T)> {
        self.notes
            .iter()
            .map(|(title, note)| (title.as_str(), note))
    }

    pub fn keep(&mut self, title: &str, note: T) -> io::Result<()> {
        if self.is_written && self.notes.get(title) == Some(&note) {
            return Ok(());
        }
        self.notes.insert(title.to_owned(), note);
        self.write()
    }

    pub fn forget(&mut self, title: &str) -> io::Result<()> {
        self.notes.remove(title);
        self.write()
    }

    /// Changes a note without writing it: that is left to who has a
    /// [`Self::copy`].
    pub fn put(&mut self, title: &str, note: Option<T>) {
        match note {
            Some(note) => self.notes.insert(title.to_owned(), note),
            None => self.notes.remove(title),
        };
    }

    /// The file, and what it has to hold.
    pub fn copy(&self) -> (PathBuf, BTreeMap<String, T>) {
        (self.file.clone(), self.notes.clone())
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
    use std::fs;

    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn a_note_is_found_again_until_it_is_forgotten() -> TestResult {
        let directory = tempfile::tempdir()?;
        let file = directory.path().join("state/places.json");

        let mut places = Notes::open(file.clone())?;
        assert_eq!(places.of("film"), None);
        places.keep("film", 100.0)?;
        places.keep("film", 252.3)?;
        places.keep("other", 10.0)?;

        let mut places = Notes::open(file.clone())?;
        assert_eq!(places.of("film"), Some(252.3));
        places.forget("film")?;
        let places = Notes::open(file)?;
        assert_eq!(places.of("film"), None);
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
        assert!(places.keep("film", 100.0).is_err());
        fs::remove_file(&state)?;
        places.keep("film", 100.0)?;
        assert_eq!(Notes::open(places.file)?.of("film"), Some(100.0));
        Ok(())
    }

    #[test]
    fn a_damaged_file_does_not_last() -> TestResult {
        let directory = tempfile::tempdir()?;
        for damaged in ["{\"film", "[]"] {
            let file = directory.path().join("places.json");
            fs::write(&file, damaged)?;
            Notes::open(file.clone())?.keep("film", 100.0)?;
            assert_eq!(Notes::open(file)?.of("film"), Some(100.0));
        }
        Ok(())
    }
}
