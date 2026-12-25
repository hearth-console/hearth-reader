//! The books that a server only gives as files. A book is open as soon as the
//! list of its pages is there, and each page is fetched when it is read, where
//! the server gives a file by pieces. A RAR has no such list: the start of each
//! of its files is fetched, which is most of it when they are small.

use std::collections::{HashMap, HashSet};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ureq::Body;
use ureq::http::Response;
use ureq::http::header::{CONTENT_RANGE, ETAG, HeaderName, LAST_MODIFIED, RANGE};

use super::{ANSWER_WITHIN, Error, Result, bytes};
use crate::archive::Archive;
use crate::files;
use crate::shelf::{self, Pages};

/// The largest file of a book, in bytes.
const LARGEST: u64 = 4 << 30;
/// How much of a file is asked for at once, in bytes.
const PIECE: u64 = 1 << 20;
/// How long a file may take from a server that does not give it by pieces.
const WHOLE_WITHIN: Duration = Duration::from_hours(1);

/// Asks for the file, for so long at most, and with these headers.
pub type Ask =
    Box<dyn Fn(Duration, &[(HeaderName, String)]) -> Result<Response<Body>> + Send + Sync>;

/// The files of the books that are held, by their ids.
pub struct Files {
    /// `None` once nothing is held any more.
    held: Mutex<Option<HashMap<String, Arc<Held>>>>,
    /// The books whose file was replaced while it was read. They are fetched at
    /// once from then on: some servers give the same file another version each
    /// time.
    replaced: Mutex<HashSet<String>>,
}

#[derive(Default)]
struct Held {
    book: Mutex<Opened>,
    is_given_up: Arc<AtomicBool>,
}

#[derive(Default)]
struct Opened {
    file: Option<Arc<Remote>>,
    archive: Option<Archive>,
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Files {
    pub fn new() -> Self {
        Self {
            held: Mutex::new(Some(HashMap::new())),
            replaced: Mutex::default(),
        }
    }

    pub fn hold(&self, book: &str) {
        if let Some(files) = &mut *lock(&self.held) {
            files.entry(book.to_owned()).or_default();
        }
    }

    pub fn close(&self, book: &str) {
        if let Some(files) = &mut *lock(&self.held)
            && let Some(held) = files.remove(book)
        {
            held.is_given_up.store(true, Ordering::Relaxed);
        }
    }

    /// Nothing is held any more, nor will be.
    pub fn retire(&self) {
        for held in lock(&self.held).take().into_iter().flatten() {
            held.1.is_given_up.store(true, Ordering::Relaxed);
        }
    }

    /// What a book shows before its first picture is read.
    pub fn pages(&self, book: &str, ask: Ask) -> shelf::Result<Pages> {
        self.with(book, ask, |archive, file| {
            Ok(Pages {
                version: Some(file.identity()),
                ..archive.outline()?
            })
        })
    }

    /// The file of the picture of a page.
    pub fn page(&self, book: &str, ask: Ask, index: usize) -> shelf::Result<Vec<u8>> {
        self.with(book, ask, |archive, _| archive.page(index))
    }

    /// Does something with a book that is held, and remembers when its file is
    /// replaced.
    fn with<T>(
        &self,
        book: &str,
        ask: Ask,
        act: impl FnOnce(&mut Archive, &Remote) -> shelf::Result<T>,
    ) -> shelf::Result<T> {
        let is_whole = lock(&self.replaced).contains(book);
        let done = self.held(book)?.with(ask, is_whole, act);
        if matches!(done, Err(shelf::Error::Replaced)) {
            lock(&self.replaced).insert(book.to_owned());
        }
        done
    }

    fn held(&self, book: &str) -> shelf::Result<Arc<Held>> {
        let files = lock(&self.held);
        let held = files.as_ref().and_then(|files| files.get(book));
        held.map(Arc::clone).ok_or(shelf::Error::Unwanted)
    }
}

impl Held {
    fn with<T>(
        &self,
        ask: Ask,
        is_whole: bool,
        act: impl FnOnce(&mut Archive, &Remote) -> shelf::Result<T>,
    ) -> shelf::Result<T> {
        // The others that ask for it wait.
        let mut opened = lock(&self.book);
        let Opened { file, archive } = &mut *opened;
        let file = match file {
            Some(file) => Arc::clone(file),
            None => {
                let remote = Remote::open(ask, Arc::clone(&self.is_given_up), is_whole)?;
                Arc::clone(file.insert(Arc::new(remote)))
            }
        };
        let done = match archive {
            Some(archive) => act(archive, &file),
            None => {
                let reader = Reader {
                    file: Arc::clone(&file),
                    position: 0,
                };
                Archive::of(reader).and_then(|opened| act(archive.insert(opened), &file))
            }
        };
        // What the archive makes of a piece that did not come says less.
        let failure = lock(&file.failure).take();
        // What came may not be the book: it is asked for again next time.
        let is_no_book = failure.is_none() && archive.is_none();
        if is_no_book || matches!(failure, Some(shelf::Error::Replaced)) {
            *opened = Opened::default();
        }
        failure.map_or(done, Err)
    }
}

/// A file on a server, as far as it is there.
struct Remote {
    ask: Ask,
    is_given_up: Arc<AtomicBool>,
    /// It has no name, and goes away with the application.
    here: std::fs::File,
    length: u64,
    /// What tells this file from the one that may take its place.
    version: Option<String>,
    /// Which of its pieces are there.
    pieces: Mutex<Vec<bool>>,
    /// Why the last piece that was asked for did not come.
    failure: Mutex<Option<shelf::Error>>,
}

/// Some bytes of a file on a server, maybe fewer than it was asked for.
struct Piece {
    bytes: Vec<u8>,
    /// That of the whole file.
    length: u64,
    version: Option<String>,
}

/// The bytes from `start` to the end of the piece that they are in. `None` when
/// the server only gives the whole.
fn piece(ask: &Ask, start: u64) -> Result<Option<Piece>> {
    let most = PIECE - start % PIECE;
    let range = (RANGE, format!("bytes={start}-{}", start + most - 1));
    let answer = ask(ANSWER_WITHIN, &[range])?;
    if answer.status() != 206 {
        return Ok(None);
    }
    let length = header(&answer, CONTENT_RANGE).and_then(|range| {
        let (place, length) = range.strip_prefix("bytes ")?.split_once('/')?;
        let is_asked = place.split_once('-')?.0.parse() == Ok(start);
        is_asked.then(|| length.parse().ok())?
    });
    let Some(length) = length else {
        return Ok(None);
    };
    Ok(Some(Piece {
        version: version(&answer),
        bytes: bytes(answer, most)?,
        length,
    }))
}

fn header(answer: &Response<Body>, name: HeaderName) -> Option<String> {
    Some(answer.headers().get(name)?.to_str().ok()?.to_owned())
}

/// What tells a file from the one that may take its place.
fn version(answer: &Response<Body>) -> Option<String> {
    header(answer, ETAG).or_else(|| header(answer, LAST_MODIFIED))
}

impl Remote {
    /// By pieces, unless the whole is wanted at once.
    fn open(ask: Ask, is_given_up: Arc<AtomicBool>, is_whole: bool) -> shelf::Result<Self> {
        let directory = files::cache().ok_or(io::Error::from(io::ErrorKind::NotFound))?;
        std::fs::create_dir_all(&directory)?;
        let mut remote = Self {
            here: tempfile::tempfile_in(&directory)?,
            ask,
            is_given_up,
            length: 0,
            version: None,
            pieces: Mutex::default(),
            failure: Mutex::default(),
        };
        let first = if is_whole {
            None
        } else {
            piece(&remote.ask, 0)?
        };
        match first {
            Some(first) => {
                if first.length > LARGEST {
                    return Err(io::Error::from(io::ErrorKind::FileTooLarge).into());
                }
                files::make_sure_of_room(&directory, first.length)?;
                (remote.length, remote.version) = (first.length, first.version.clone());
                let count = usize::try_from(first.length.div_ceil(PIECE)).unwrap_or(usize::MAX);
                *lock(&remote.pieces) = vec![false; count];
                remote.fill(0, first)?;
            }
            None => remote.fetch_whole(&directory)?,
        }
        Ok(remote)
    }

    /// What tells it from another, as far as the server says: its length at least.
    fn identity(&self) -> String {
        let version = self.version.as_deref().unwrap_or_default();
        format!("{} {version}", self.length)
    }

    fn make_sure_it_is_awaited(&self) -> shelf::Result<()> {
        let is_given_up = self.is_given_up.load(Ordering::Relaxed);
        (!is_given_up).then_some(()).ok_or(shelf::Error::Unwanted)
    }

    fn fetch_whole(&mut self, directory: &Path) -> shelf::Result<()> {
        let mut answer = (self.ask)(WHOLE_WITHIN, &[])?;
        self.version = version(&answer);
        let length = answer.body().content_length().unwrap_or_default();
        files::make_sure_of_room(directory, length)?;
        let body = answer.body_mut().with_config().limit(LARGEST);
        let mut body = body.reader();
        let mut some = vec![0; 1 << 16];
        loop {
            self.make_sure_it_is_awaited()?;
            let count = body.read(&mut some).map_err(ureq::Error::from);
            match count.map_err(Error::from)? {
                0 => return Ok(()),
                count => {
                    self.here.write_all_at(&some[..count], self.length)?;
                    self.length += count as u64;
                }
            }
        }
    }

    fn ask(&self, start: u64) -> shelf::Result<Piece> {
        self.make_sure_it_is_awaited()?;
        match piece(&self.ask, start) {
            // It ends before that now, or only comes whole.
            Ok(None) | Err(Error::Failed(ureq::Error::StatusCode(416))) => {
                Err(shelf::Error::Replaced)
            }
            Ok(Some(piece)) => Ok(piece),
            Err(error) => Err(error.into()),
        }
    }

    /// Writes a piece where it belongs, from its first bytes to its last.
    fn fill(&self, index: usize, mut part: Piece) -> shelf::Result<()> {
        let mut at = index as u64 * PIECE;
        let end = self.length.min(at + PIECE);
        loop {
            if part.length != self.length || part.version.is_some() && part.version != self.version
            {
                return Err(shelf::Error::Replaced);
            }
            self.here.write_all_at(&part.bytes, at)?;
            at += part.bytes.len() as u64;
            if at >= end {
                break;
            }
            if part.bytes.is_empty() {
                return Err(shelf::Error::Damaged(
                    "the server gives no more of it".to_owned(),
                ));
            }
            part = self.ask(at)?;
        }
        if let Some(is_there) = lock(&self.pieces).get_mut(index) {
            *is_there = true;
        }
        Ok(())
    }

    /// Fetches a piece, unless it is there.
    fn need(&self, index: usize) -> shelf::Result<()> {
        // All of them are there when the server gave the whole.
        if lock(&self.pieces)
            .get(index)
            .is_none_or(|is_there| *is_there)
        {
            return Ok(());
        }
        self.fill(index, self.ask(index as u64 * PIECE)?)
    }
}

/// Reads a file from its start to its end, or anywhere in it.
struct Reader {
    file: Arc<Remote>,
    position: u64,
}

impl Read for Reader {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let left = self.file.length.saturating_sub(self.position);
        let left = left.min(PIECE - self.position % PIECE);
        let count = into.len().min(usize::try_from(left).unwrap_or(usize::MAX));
        if count == 0 {
            return Ok(0);
        }
        let index = usize::try_from(self.position / PIECE).map_err(io::Error::other)?;
        if let Err(error) = self.file.need(index) {
            let said = error.to_string();
            *lock(&self.file.failure) = Some(error);
            return Err(io::Error::other(said));
        }
        let count = self.file.here.read_at(&mut into[..count], self.position)?;
        self.position += count as u64;
        Ok(count)
    }
}

impl Seek for Reader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let position = match to {
            SeekFrom::Start(position) => Some(position),
            SeekFrom::End(offset) => self.file.length.checked_add_signed(offset),
            SeekFrom::Current(offset) => self.position.checked_add_signed(offset),
        };
        self.position = position.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.position)
    }
}
