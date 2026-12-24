//! The comics on the drives plugged into the console: a directory with books in
//! it is a series.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use tracing::{error, warn};
use uuid::Uuid;

use crate::archive::{self, Archive};
use crate::mounts::Mounts;
use crate::naming::{self, Name};
use crate::notes::Notes;
use crate::shelf::{
    Book, Cover, Details, Error, Key, Library, Pages, Part, Progress, Result, Series, Shelf,
    ShelfId,
};

/// How far below the drive a book may be.
const DEEPEST: usize = 8;

/// A directory with books, or a single one.
#[derive(Debug, Clone)]
struct Folder {
    title: String,
    books: Vec<FileBook>,
}

#[derive(Debug, Clone)]
struct FileBook {
    id: String,
    path: PathBuf,
    name: Name,
}

/// What is on all the drives, the series by their ids.
type Folders = BTreeMap<String, Folder>;

/// The book that is read: its pages are asked for one after the other.
type Opened = Option<(PathBuf, Archive)>;

pub struct Drives {
    shelf: ShelfId,
    folders: Mutex<Arc<Folders>>,
    opened: Mutex<Opened>,
    /// Where the reader is in each book.
    places: Mutex<Notes<Place>>,
}

/// As [`Progress`], in the file that keeps it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Place {
    page: usize,
    pages: usize,
    finished: bool,
    at: Option<jiff::Timestamp>,
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Drives {
    pub fn new(shelf: ShelfId, places: Notes<Place>) -> Self {
        Self {
            shelf,
            folders: Mutex::default(),
            opened: Mutex::default(),
            places: Mutex::new(places),
        }
    }

    /// Shows what is in these directories, and nothing else.
    pub fn show(&self, roots: &[PathBuf]) {
        let mut folders = Folders::new();
        for root in roots {
            find(root, root, 0, &mut folders);
        }
        *lock(&self.folders) = Arc::new(folders);
        // A drive that is unplugged is not held.
        self.close();
    }

    /// Follows the drives, and calls `changed` each time that one came or went,
    /// until it returns false.
    pub fn follow(self: Arc<Self>, changed: impl Fn() -> bool + Send + 'static) -> io::Result<()> {
        let mut mounts = Mounts::open()?;
        thread::Builder::new()
            .name("drives".to_owned())
            .spawn(move || {
                loop {
                    self.show(&mounts.drives());
                    if !changed() {
                        return;
                    }
                    if let Err(error) = mounts.wait() {
                        error!(%error, "the drives are not followed any more");
                        return;
                    }
                }
            })?;
        Ok(())
    }

    /// Closes the book that is read: its drive can be unmounted.
    pub fn close(&self) {
        *lock(&self.opened) = None;
    }

    fn folders(&self) -> Arc<Folders> {
        Arc::clone(&lock(&self.folders))
    }

    fn key(&self, id: &str) -> Key {
        Key {
            shelf: self.shelf,
            id: id.to_owned(),
        }
    }

    fn series(&self, id: &str, folder: &Folder) -> Series {
        let places = lock(&self.places);
        let is_unread = |book: &&FileBook| !places.of(&book.id).is_some_and(|it| it.finished);
        Series {
            key: self.key(id),
            title: folder.title.clone(),
            unread: Some(folder.books.iter().filter(is_unread).count()),
        }
    }

    fn books(&self, id: &str, folder: &Folder) -> Vec<Book> {
        let places = lock(&self.places);
        let books = folder.books.iter().map(|book| {
            let place = places.of(&book.id);
            Book {
                key: self.key(&book.id),
                series: self.key(id),
                series_title: folder.title.clone(),
                name: book.name.clone(),
                pages: place.as_ref().map_or(0, |place| place.pages),
                progress: place.map_or_else(Progress::default, |place| Progress {
                    page: place.page,
                    finished: place.finished,
                    at: place.at,
                }),
            }
        });
        books.collect()
    }

    fn all_series(&self) -> Vec<Series> {
        let folders = self.folders();
        let mut series: Vec<Series> = folders
            .iter()
            .map(|(id, folder)| self.series(id, folder))
            .collect();
        series.sort_by(|a, b| naming::order(&a.title, &b.title));
        series
    }

    fn path(&self, id: &str) -> Result<PathBuf> {
        let folders = self.folders();
        let mut books = folders.values().flat_map(|folder| &folder.books);
        let book = books.find(|book| book.id == id).ok_or(Error::Gone)?;
        Ok(book.path.clone())
    }

    /// Does something with a book. Only the one that is read stays open: a drive
    /// that nobody reads from can be unmounted.
    fn with<T>(&self, id: &str, act: impl FnOnce(&mut Archive) -> Result<T>) -> Result<T> {
        let mut opened = lock(&self.opened);
        let path = self.path(id)?;
        match &mut *opened {
            Some((known, archive)) if *known == path => act(archive),
            _ => {
                drop(opened);
                act(&mut Archive::open(&path)?)
            }
        }
    }
}

/// Adds the books under `directory`, on the drive at `root`.
fn find(root: &Path, directory: &Path, depth: usize, folders: &mut Folders) {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) => {
            warn!(%error, "a directory of the drive cannot be read");
            return;
        }
    };
    let mut books = Vec::new();
    let mut directories = Vec::new();
    for path in entries.filter_map(|entry| Some(entry.ok()?.path())) {
        if archive::is_hidden(&name_of(&path)) {
            continue;
        }
        // A link could lead back to where it is.
        let Ok(kind) = path.symlink_metadata().map(|it| it.file_type()) else {
            continue;
        };
        if kind.is_dir() {
            directories.push(path);
        } else if kind.is_file() && archive::is_book(&path) {
            books.push(path);
        }
    }
    // Chapters are often directories of pictures.
    let (chapters, directories): (Vec<_>, Vec<_>) = directories
        .into_iter()
        .partition(|directory| holds_only_pictures(directory));
    books.extend(chapters);
    if !books.is_empty() {
        add(root, directory, books, folders);
    }
    if depth < DEEPEST {
        for directory in directories {
            find(root, &directory, depth + 1, folders);
        }
    }
}

/// Whether a directory is a chapter by itself. Photos have the names that a
/// camera gives, and no number that starts at the first pages.
fn holds_only_pictures(directory: &Path) -> bool {
    let Ok(entries) = fs::read_dir(directory) else {
        return false;
    };
    let mut pictures = 0;
    let mut first = usize::MAX;
    for path in entries.filter_map(|entry| Some(entry.ok()?.path())) {
        let name = name_of(&path);
        if archive::is_hidden(&name) {
            continue;
        }
        if !archive::is_picture(&path) {
            return false;
        }
        pictures += 1;
        first = first.min(last_number(&name).unwrap_or(usize::MAX));
    }
    pictures > 1 && first <= 1
}

fn last_number(name: &str) -> Option<usize> {
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let start = stem.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    stem.get(start..)?.parse().ok()
}

fn add(root: &Path, directory: &Path, mut books: Vec<PathBuf>, folders: &mut Folders) {
    books.sort_by(|a, b| naming::order(&name_of(a), &name_of(b)));
    let id = |path: &Path| {
        // The same on any console, wherever the drive is.
        let within = path.strip_prefix(root).unwrap_or(path);
        Uuid::new_v5(&Uuid::NAMESPACE_URL, within.as_os_str().as_encoded_bytes()).to_string()
    };
    let book = |path: PathBuf, series: &str| FileBook {
        id: id(&path),
        name: Name::read(&title_of(&path), series),
        path,
    };
    if directory == root {
        // Beside one another, they have nothing in common.
        for path in books {
            let title = title_of(&path);
            let folder = Folder {
                books: vec![book(path.clone(), &title)],
                title,
            };
            put(folders, format!("s-{}", id(&path)), folder);
        }
        return;
    }
    let title = name_of(directory);
    let folder = Folder {
        books: books.into_iter().map(|path| book(path, &title)).collect(),
        title,
    };
    put(folders, id(directory), folder);
}

/// A series may be on two drives, with books on each. A book that is on both is
/// the same.
fn put(folders: &mut Folders, id: String, folder: Folder) {
    let known = match folders.entry(id) {
        Entry::Vacant(entry) => {
            entry.insert(folder);
            return;
        }
        Entry::Occupied(entry) => &mut entry.into_mut().books,
    };
    for book in folder.books {
        if known.iter().all(|it| it.id != book.id) {
            known.push(book);
        }
    }
    known.sort_by(|a, b| naming::order(&name_of(&a.path), &name_of(&b.path)));
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// The name of a file without its extension; a directory may have a point in
/// its own.
fn title_of(path: &Path) -> String {
    if archive::is_book(path) {
        let stem = path.file_stem().unwrap_or_default();
        return stem.to_string_lossy().into_owned();
    }
    name_of(path)
}

impl Shelf for Drives {
    fn libraries(&self) -> Result<Vec<Library>> {
        Ok(Vec::new())
    }

    fn started(&self) -> Result<Vec<Book>> {
        let folders = self.folders();
        let mut started: Vec<Book> = folders
            .iter()
            .filter_map(|(id, folder)| {
                let details = Details {
                    series: self.series(id, folder),
                    authors: Vec::new(),
                    summary: String::new(),
                    flow: None,
                    books: self.books(id, folder),
                };
                let is_read = |book: &Book| book.progress != Progress::default();
                if !details.books.iter().any(is_read) {
                    return None;
                }
                let next = details.next()?;
                details.books.into_iter().nth(next)
            })
            .filter(|book| !book.progress.finished)
            .collect();
        started.sort_by_key(|book| std::cmp::Reverse(book.progress.at));
        Ok(started)
    }

    fn latest(&self, _: Option<&str>) -> Result<Part> {
        self.all(None, 0)
    }

    fn all(&self, _: Option<&str>, _: usize) -> Result<Part> {
        Ok(Part {
            series: self.all_series(),
            more: false,
        })
    }

    fn search(&self, words: &str) -> Result<Vec<Series>> {
        let words = words.to_lowercase();
        let mut series = self.all_series();
        series.retain(|series| {
            let title = series.title.to_lowercase();
            words.split_whitespace().all(|word| title.contains(word))
        });
        Ok(series)
    }

    fn details(&self, id: &str) -> Result<Details> {
        let folders = self.folders();
        let folder = folders.get(id).ok_or(Error::Gone)?;
        let first = folder.books.first().ok_or(Error::Gone)?;
        // One damaged book does not hide the others.
        let about = Archive::open(&first.path).and_then(|mut book| book.about());
        let about = about.unwrap_or_else(|error| {
            warn!(%error, "a book tells nothing about itself");
            archive::About::default()
        });
        Ok(Details {
            series: self.series(id, folder),
            authors: about.authors,
            summary: about.summary,
            flow: about.flow,
            books: self.books(id, folder),
        })
    }

    fn pages(&self, book: &str) -> Result<Pages> {
        let mut opened = lock(&self.opened);
        let path = self.path(book)?;
        let mut archive = Archive::open(&path)?;
        if archive.page_count() == 0 {
            return Err(Error::Damaged("there is no picture in it".to_owned()));
        }
        let pages = Pages {
            sizes: archive.sizes(),
            flow: archive.about()?.flow,
        };
        *opened = Some((path, archive));
        Ok(pages)
    }

    fn page(&self, book: &str, index: usize) -> Result<Vec<u8>> {
        self.with(book, |archive| archive.page(index))
    }

    fn cover(&self, of: &Cover) -> Result<Vec<u8>> {
        match of {
            Cover::Book(id) => self.page(id, 0),
            Cover::Series(id) => {
                let folders = self.folders();
                let folder = folders.get(id).ok_or(Error::Gone)?;
                Archive::open(&folder.books.first().ok_or(Error::Gone)?.path)?.page(0)
            }
        }
    }

    fn mark(&self, book: &str, progress: Progress) -> Result<()> {
        if progress == Progress::default() {
            lock(&self.places).forget(book)?;
            return Ok(());
        }
        let pages = self.with(book, |archive| Ok(archive.page_count()))?;
        let place = Place {
            page: progress.page,
            pages,
            finished: progress.finished,
            at: progress.at,
        };
        lock(&self.places).keep(book, place)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::naming::Kind;

    type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

    /// A picture without colours, whose bytes are enough for its size.
    fn picture(width: u32, height: u32) -> image::ImageResult<Vec<u8>> {
        let mut file = io::Cursor::new(Vec::new());
        image::GrayImage::new(width, height).write_to(&mut file, image::ImageFormat::Png)?;
        Ok(file.into_inner())
    }

    fn write_book(path: &Path, pages: &[(&str, u32)]) -> TestResult {
        fs::create_dir_all(path.parent().ok_or("no directory")?)?;
        let mut book = zip::ZipWriter::new(fs::File::create(path)?);
        for (name, width) in pages {
            book.start_file(*name, zip::write::SimpleFileOptions::default())?;
            book.write_all(&picture(*width, 30)?)?;
        }
        book.finish()?;
        Ok(())
    }

    fn drives(root: &Path, state: &Path) -> io::Result<Drives> {
        let drives = Drives::new(0, Notes::open(state.join("places.json"))?);
        drives.show(&[root.to_owned()]);
        Ok(drives)
    }

    #[test]
    fn a_drive_is_held_only_while_a_book_is_read() -> TestResult {
        let (drive, state) = (tempfile::tempdir()?, tempfile::tempdir()?);
        write_book(&drive.path().join("Blake/Blake T1.cbz"), &[("1.png", 20)])?;
        let drives = drives(drive.path(), state.path())?;
        let series = drives.latest(None)?.series[0].key.id.clone();
        let book = drives.details(&series)?.books[0].key.id.clone();
        let is_held = || lock(&drives.opened).is_some();
        drives.cover(&Cover::Series(series))?;
        drives.cover(&Cover::Book(book.clone()))?;
        assert!(!is_held());
        drives.pages(&book)?;
        assert!(is_held());
        // A page that is read late does not open it again.
        drives.close();
        drives.page(&book, 0)?;
        assert!(!is_held());
        Ok(())
    }

    #[test]
    fn a_series_may_be_on_two_drives() -> TestResult {
        let (first, second, state) = (
            tempfile::tempdir()?,
            tempfile::tempdir()?,
            tempfile::tempdir()?,
        );
        for (drive, number) in [(&first, 1), (&first, 3), (&second, 1), (&second, 2)] {
            let path = drive.path().join(format!("Naruto/Naruto T0{number}.cbz"));
            write_book(&path, &[("1.png", 20)])?;
        }
        let drives = Drives::new(0, Notes::open(state.path().join("places.json"))?);
        drives.show(&[first.path().to_owned(), second.path().to_owned()]);
        let series = drives.latest(None)?.series;
        assert_eq!(series.len(), 1);
        let books = drives.details(&series[0].key.id)?.books;
        let numbers: Vec<&str> = books.iter().map(|book| &*book.name.number).collect();
        assert_eq!(numbers, ["1", "2", "3"]);
        Ok(())
    }

    #[test]
    fn a_directory_of_books_is_a_series() -> TestResult {
        let (drive, state) = (tempfile::tempdir()?, tempfile::tempdir()?);
        let root = drive.path();
        for number in [1, 2, 10] {
            let file = root.join(format!("Comics/Blake/Blake T{number}.cbz"));
            write_book(&file, &[("p2.png", 40), ("p10.png", 20), ("p1.png", 20)])?;
        }
        write_book(&root.join("Alone (2020).cbz"), &[("1.png", 20)])?;
        for (name, count) in [("Scans/Chapter 1/01.png", 2), ("Holidays/IMG_2031.png", 2)] {
            let first = root.join(name);
            fs::create_dir_all(first.parent().ok_or("no directory")?)?;
            for index in 0..count {
                let name = name_of(&first).replace("1.png", &format!("{}.png", index + 1));
                fs::write(first.with_file_name(name), picture(20, 30)?)?;
            }
        }
        fs::write(root.join("Comics/Blake/._Blake T1.cbz"), "not a book")?;

        let drives = drives(root, state.path())?;
        let series = drives.latest(None)?.series;
        let titles: Vec<&str> = series.iter().map(|it| it.title.as_str()).collect();
        assert_eq!(titles, ["Alone (2020)", "Blake", "Scans"]);

        let blake = drives.details(&series[1].key.id)?;
        let numbers: Vec<&str> = blake
            .books
            .iter()
            .map(|it| it.name.number.as_str())
            .collect();
        assert_eq!(numbers, ["1", "2", "10"]);
        assert_eq!(blake.books[0].name.kind, Kind::Volume);

        let pages = drives.pages(&blake.books[0].key.id)?;
        let widths: Vec<_> = pages
            .sizes
            .iter()
            .map(|size| size.map(|it| it.width))
            .collect();
        assert_eq!(widths, [Some(20), Some(40), Some(20)]);
        assert_eq!(drives.page(&blake.books[0].key.id, 1)?, picture(40, 30)?);
        assert!(drives.page(&blake.books[0].key.id, 3).is_err());
        assert_eq!(drives.search("bla")?.len(), 1);
        Ok(())
    }

    #[test]
    fn the_place_in_a_book_is_found_again() -> TestResult {
        let (drive, state) = (tempfile::tempdir()?, tempfile::tempdir()?);
        for number in [1, 2] {
            let file = drive.path().join(format!("Blake/Blake {number}.cbz"));
            write_book(&file, &[("1.png", 20), ("2.png", 20), ("3.png", 20)])?;
        }
        let first = drives(drive.path(), state.path())?;
        assert!(first.started()?.is_empty());
        let series = first.latest(None)?.series.remove(0);
        let books = first.details(&series.key.id)?.books;
        let progress = Progress {
            page: 1,
            finished: false,
            at: None,
        };
        first.mark(&books[0].key.id, progress)?;

        let again = drives(drive.path(), state.path())?;
        let started = again.started()?;
        assert_eq!(started.len(), 1);
        assert_eq!((started[0].progress, started[0].pages), (progress, 3));

        let finished = Progress {
            page: 2,
            finished: true,
            at: None,
        };
        again.mark(&books[0].key.id, finished)?;
        assert_eq!(again.started()?[0].key, books[1].key);
        assert_eq!(again.latest(None)?.series[0].unread, Some(1));
        again.mark(&books[0].key.id, Progress::default())?;
        assert!(again.started()?.is_empty());
        Ok(())
    }

    #[test]
    fn a_damaged_book_does_not_hide_the_others() -> TestResult {
        let (drive, state) = (tempfile::tempdir()?, tempfile::tempdir()?);
        write_book(&drive.path().join("Blake/2.cbz"), &[("1.png", 20)])?;
        fs::write(drive.path().join("Blake/1.cbz"), "cut")?;
        let drives = drives(drive.path(), state.path())?;
        let series = drives.latest(None)?.series.remove(0);
        let books = drives.details(&series.key.id)?.books;
        assert_eq!(books.len(), 2);
        assert!(matches!(
            drives.pages(&books[0].key.id),
            Err(Error::Damaged(_))
        ));
        assert_eq!(drives.pages(&books[1].key.id)?.sizes.len(), 1);
        Ok(())
    }
}
