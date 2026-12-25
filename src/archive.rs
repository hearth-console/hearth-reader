//! A book in a file: the pictures of a CBZ or a CBR, or those of a directory.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Seek, Write};
use std::path::{Path, PathBuf};

use image::ImageReader;
use quick_xml::events::Event;
use rar_reader::{Format, Limits, Method, Unsupported};
use zip::ZipArchive;
use zip::result::ZipError;

use crate::naming;
use crate::shelf::{self, Error, Flow, Pages, Result, Size};

/// The extensions of the files that are books, in small letters.
const BOOKS: [&str; 4] = ["cbz", "zip", "cbr", "rar"];
/// The start of a RAR file. What a file is called does not tell: many CBR are
/// ZIP files.
const RAR: &[u8] = b"Rar!\x1a\x07";
const PICTURES: [&str; 6] = ["jpg", "jpeg", "png", "webp", "gif", "bmp"];
/// What tells about a book, among its pictures.
const ABOUT: &str = "comicinfo.xml";
/// Larger than any page, in bytes: an archive may tell any size.
const LARGEST_FILE: u64 = 256 << 20;
/// How much of the file of a page is read for its size, in bytes: before it, there
/// may be a preview, a profile and notes.
const HEAD: u64 = 1 << 20;

/// What a book tells about itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct About {
    pub authors: Vec<String>,
    pub genres: Vec<String>,
    pub summary: String,
    pub flow: Option<Flow>,
}

/// An open book.
pub struct Archive {
    inside: Inside,
    /// The names of its pictures, in order.
    pages: Vec<String>,
    /// The name of what tells about it.
    about: Option<String>,
}

enum Inside {
    Directory(PathBuf),
    Zip(Box<ZipArchive<Bytes>>),
    /// With where each file is, by its name.
    Rar(Box<rar_reader::Archive<Bytes>>, HashMap<String, usize>),
}

type Bytes = BufReader<Box<dyn Source>>;

/// What a book is read from.
pub trait Source: Read + Seek + Send {}

impl<T: Read + Seek + Send> Source for T {}

pub fn is_book(file: &Path) -> bool {
    has_extension(file, &BOOKS)
}

pub fn is_picture(file: &Path) -> bool {
    has_extension(file, &PICTURES)
}

fn has_extension(file: &Path, among: &[&str]) -> bool {
    let extension = file.extension().and_then(|it| it.to_str());
    extension.is_some_and(|it| among.contains(&it.to_ascii_lowercase().as_str()))
}

/// What systems put beside the files of the user.
pub fn is_hidden(name: &str) -> bool {
    name.starts_with('.') || name == "__MACOSX"
}

impl From<ZipError> for Error {
    fn from(error: ZipError) -> Self {
        match error {
            ZipError::Io(error) => Self::File(error),
            error => Self::Damaged(error.to_string()),
        }
    }
}

impl From<rar_reader::Error> for Error {
    fn from(error: rar_reader::Error) -> Self {
        match error {
            rar_reader::Error::Io(error) => Self::File(error),
            // A book in several files is of a kind that is not read either.
            rar_reader::Error::Unsupported(_)
            | rar_reader::Error::Limit(_)
            | rar_reader::Error::MissingVolume(_)
            | rar_reader::Error::NotFirstVolume => Self::Unsupported(error.to_string()),
            error => Self::Damaged(error.to_string()),
        }
    }
}

/// RAR files from Windows may have its separator.
fn path_of(entry: &rar_reader::Entry) -> String {
    entry.name.replace('\\', "/")
}

/// Takes the start of a file, and fails after it.
struct Start {
    bytes: Vec<u8>,
    most: usize,
}

impl Write for Start {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let count = bytes.len().min(self.most - self.bytes.len());
        self.bytes.extend_from_slice(&bytes[..count]);
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Archive {
    pub fn open(path: &Path) -> Result<Self> {
        let (inside, names) = if path.is_dir() {
            let mut names = Vec::new();
            for entry in fs::read_dir(path)? {
                let entry = entry?;
                // Something else than a file may never be read to its end.
                if entry.file_type()?.is_file() {
                    names.extend(entry.file_name().into_string().ok());
                }
            }
            (Inside::Directory(path.to_owned()), names)
        } else {
            return Self::of(File::open(path)?);
        };
        Ok(Self::new(inside, names))
    }

    /// The book that this file holds.
    pub fn of(file: impl Source + 'static) -> Result<Self> {
        let file: Box<dyn Source> = Box::new(file);
        let mut file = BufReader::new(file);
        let mut start = Vec::new();
        file.by_ref()
            .take(RAR.len() as u64)
            .read_to_end(&mut start)?;
        file.rewind()?;
        if start == RAR {
            return Self::of_rar(file);
        }
        let archive = ZipArchive::new(file)?;
        let names = archive.file_names().flatten().map(Cow::into_owned);
        let names = names.collect();
        Ok(Self::new(Inside::Zip(Box::new(archive)), names))
    }

    fn of_rar(file: Bytes) -> Result<Self> {
        let mut limits = Limits::default();
        limits.max_entry_size = LARGEST_FILE;
        // A page may be read as many times as the reader wants.
        limits.max_total_size = u64::MAX;
        let archive = rar_reader::Archive::with_limits(file, limits)?;
        let is_old = archive.format() == Format::Rar4;
        let mut places = HashMap::new();
        for (index, entry) in archive.entries().iter().enumerate() {
            if !entry.is_file() {
                continue;
            }
            if entry.encrypted {
                return Err(rar_reader::Error::Unsupported(Unsupported::EncryptedData).into());
            }
            if is_old && entry.solid && entry.method != Method::Store {
                return Err(rar_reader::Error::Unsupported(Unsupported::Rar4Solid).into());
            }
            places.insert(path_of(entry), index);
        }
        let names = places.keys().cloned().collect();
        let mut book = Self::new(Inside::Rar(Box::new(archive), places), names);
        // Some ways to compress are only known from the file itself.
        if let Some(first) = book.pages.first().cloned()
            && let Err(error @ Error::Unsupported(_)) = book.read(&first, 1)
        {
            return Err(error);
        }
        Ok(book)
    }

    fn new(inside: Inside, mut pages: Vec<String>) -> Self {
        // Names that only differ by a zero or a capital always come the same way.
        pages.sort_by(|a, b| naming::order(a, b).then_with(|| a.cmp(b)));
        let is_about = |name: &&String| {
            let last = name.rsplit('/').next();
            last.is_some_and(|last| last.eq_ignore_ascii_case(ABOUT))
        };
        let about = pages.iter().find(is_about).cloned();
        pages.retain(|name| is_picture(Path::new(name)) && !name.split('/').any(is_hidden));
        Self {
            inside,
            pages,
            about,
        }
    }

    /// What it shows before its first picture is read.
    pub fn describe(&mut self) -> Result<Pages> {
        let outline = self.outline()?;
        Ok(Pages {
            sizes: self.sizes(),
            ..outline
        })
    }

    /// The same without the sizes of the pages, which takes a part of each file.
    pub fn outline(&mut self) -> Result<Pages> {
        if self.pages.is_empty() {
            return Err(Error::Damaged("there is no picture in it".to_owned()));
        }
        Ok(Pages {
            sizes: vec![None; self.pages.len()],
            flow: self.about()?.flow,
            version: None,
        })
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// The file of the picture of a page.
    pub fn page(&mut self, index: usize) -> Result<Vec<u8>> {
        let name = self.pages.get(index).ok_or(Error::Gone)?.clone();
        self.read(&name, LARGEST_FILE)
    }

    /// The size of each page, from the start of its file. Not in a solid RAR,
    /// where a file is only read after all those before it.
    fn sizes(&mut self) -> Vec<Option<Size>> {
        if matches!(&self.inside, Inside::Rar(archive, _) if archive.is_solid()) {
            return vec![None; self.pages.len()];
        }
        let pages = self.pages.clone();
        let sizes = pages.iter().map(|name| size(&self.read(name, HEAD).ok()?));
        sizes.collect()
    }

    /// What the book tells about itself; nothing when it does not.
    pub fn about(&mut self) -> Result<About> {
        match self.about.clone() {
            Some(name) => Ok(about(&self.read(&name, LARGEST_FILE)?)),
            None => Ok(About::default()),
        }
    }

    /// Reads a file of the book, up to this many bytes.
    fn read(&mut self, name: &str, most: u64) -> Result<Vec<u8>> {
        let mut content = Vec::new();
        match &mut self.inside {
            Inside::Directory(directory) => File::open(directory.join(name))?
                .take(most)
                .read_to_end(&mut content)?,
            Inside::Zip(archive) => archive
                .by_name(name)?
                .take(most)
                .read_to_end(&mut content)?,
            Inside::Rar(archive, places) => {
                let index = *places.get(name).ok_or(Error::Gone)?;
                let mut start = Start {
                    bytes: Vec::new(),
                    most: usize::try_from(most).unwrap_or(usize::MAX),
                };
                let done = archive.extract(index, &mut start);
                if start.bytes.len() < start.most {
                    done?;
                }
                return Ok(start.bytes);
            }
        };
        Ok(content)
    }
}

/// `None` when it cannot be read: the page then tells when it is shown.
fn size(head: &[u8]) -> Option<Size> {
    let reader = ImageReader::new(io::Cursor::new(head)).with_guessed_format();
    let (width, height) = reader.ok()?.into_dimensions().ok()?;
    Size::new(width, height)
}

/// Reads a `ComicInfo.xml`
/// (<https://anansi-project.github.io/docs/comicinfo/documentation>), as far as
/// it is well written.
fn about(xml: &[u8]) -> About {
    let mut about = About::default();
    let mut reader = quick_xml::Reader::from_reader(xml);
    let mut within = String::new();
    let mut text = String::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(tag)) => {
                within = tag.local_name().as_ref().to_owned();
                text.clear();
            }
            Ok(Event::Text(part)) => {
                text.push_str(&part.xml10_content());
            }
            Ok(Event::CData(part)) => {
                text.push_str(&part.xml10_content());
            }
            Ok(Event::GeneralRef(entity)) => {
                if let Ok(it) = quick_xml::escape::unescape(&format!("&{};", &*entity)) {
                    text.push_str(&it);
                }
            }
            Ok(Event::End(_)) => {
                let value = text.trim();
                match within.as_str() {
                    "Writer" | "Penciller" => {
                        let names = value.split(',').map(|name| name.trim().to_owned());
                        about.authors = shelf::once_each(about.authors.into_iter().chain(names));
                    }
                    "Genre" => {
                        let names = value.split(',').map(|name| name.trim().to_owned());
                        about.genres = shelf::once_each(names);
                    }
                    "Summary" => about.summary = value.to_owned(),
                    "Manga" => {
                        about.flow = match value {
                            "YesAndRightToLeft" => Some(Flow::RightToLeft),
                            "No" => Some(Flow::LeftToRight),
                            _ => None,
                        }
                    }
                    _ => {}
                }
                within.clear();
                text.clear();
            }
            Ok(Event::Eof) | Err(_) => return about,
            Ok(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_book_tells_about_itself() {
        let xml = b"<?xml version=\"1.0\"?><ComicInfo><Writer>Ada, Bo</Writer>\
            <Penciller>Bo</Penciller><Summary>Cats &amp; witches</Summary>\
            <Genre>Magic, Comedy</Genre><Manga>YesAndRightToLeft</Manga><Pages><Page Image=\"0\"/></Pages></ComicInfo>";
        let expected = About {
            authors: vec!["Ada".to_owned(), "Bo".to_owned()],
            genres: vec!["Magic".to_owned(), "Comedy".to_owned()],
            summary: "Cats & witches".to_owned(),
            flow: Some(Flow::RightToLeft),
        };
        assert_eq!(about(xml), expected);
        assert_eq!(about(b"<ComicInfo><Summary>Cut"), About::default());
        assert_eq!(about(b"\xff\xfe"), About::default());
    }

    #[test]
    fn pages_that_go_by_the_same_number_keep_their_order() -> Result<()> {
        let names = ["01.png", "1.png", "A1.png", "a1.png"];
        let mut files = names.map(str::to_owned).to_vec();
        for _ in 0..names.len() {
            files.rotate_left(1);
            let inside = Inside::Directory(PathBuf::new());
            assert_eq!(Archive::new(inside, files.clone()).pages, names);
        }
        Ok(())
    }

    const STORED: u8 = 0x30;
    const COMPRESSED: u8 = 0x33;

    /// A RAR 4 file that holds these files as they are, but says that they have
    /// these flags and were written this way.
    fn rar(
        files: &[(&str, &[u8])],
        flags: u8,
        method: u8,
    ) -> std::result::Result<Vec<u8>, std::num::TryFromIntError> {
        let block = |start: Vec<u8>| {
            let check = crc32(&start).to_le_bytes();
            [check[..2].to_vec(), start].concat()
        };
        let mut rar = [RAR, b"\0"].concat();
        rar.extend(block(vec![0x73, 0, 0, 13, 0, 0, 0, 0, 0, 0, 0]));
        for (name, content) in files {
            let length = u32::try_from(content.len())?.to_le_bytes();
            let mut start = vec![0x74, flags, 0x80];
            start.extend(u16::try_from(32 + name.len())?.to_le_bytes());
            start.extend([length, length].concat());
            // From Unix.
            start.push(3);
            start.extend(crc32(content).to_le_bytes());
            // When, the version and the method.
            start.extend([0, 0, 0x21, 0, 29, method]);
            start.extend(u16::try_from(name.len())?.to_le_bytes());
            start.extend([0; 4]);
            start.extend(name.as_bytes());
            rar.extend(block(start));
            rar.extend(*content);
        }
        Ok(rar)
    }

    fn crc32(bytes: &[u8]) -> u32 {
        !bytes.iter().fold(u32::MAX, |crc, byte| {
            (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
                (crc >> 1) ^ (0xEDB8_8320 * (crc & 1))
            })
        })
    }

    #[test]
    fn a_cbr_is_read_as_a_cbz_is() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let picture = |width| -> image::ImageResult<Vec<u8>> {
            let mut file = io::Cursor::new(Vec::new());
            image::GrayImage::new(width, 30).write_to(&mut file, image::ImageFormat::Png)?;
            Ok(file.into_inner())
        };
        let (first, second) = (picture(10)?, picture(20)?);
        let about = b"<ComicInfo><Manga>YesAndRightToLeft</Manga></ComicInfo>";
        let files: [(&str, &[u8]); 4] = [
            ("Blake\\p10.png", &second),
            ("Blake\\p2.png", &first),
            ("Blake\\cut.png", b"not a picture"),
            ("ComicInfo.xml", about),
        ];
        let mut book = Archive::of(io::Cursor::new(rar(&files, 0, STORED)?))?;
        let pages = book.describe()?;
        let sizes = [None, Size::new(10, 30), Size::new(20, 30)];
        assert_eq!(pages.sizes, sizes);
        assert_eq!(pages.flow, Some(Flow::RightToLeft));
        assert_eq!(book.page(1)?, first);
        assert_eq!(book.page(2)?, second);
        assert_eq!(book.read("Blake/p2.png", 8)?, first[..8]);
        Ok(())
    }

    #[test]
    fn a_cbr_that_cannot_be_read_says_so_when_it_opens()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        const ENCRYPTED: u8 = 0x04;
        const SOLID: u8 = 0x10;
        const UNKNOWN: u8 = 0x36;
        let files: [(&str, &[u8]); 1] = [("1.png", b"a page")];
        for (flags, method) in [(ENCRYPTED, STORED), (SOLID, COMPRESSED), (0, UNKNOWN)] {
            let book = Archive::of(io::Cursor::new(rar(&files, flags, method)?));
            assert!(matches!(book, Err(Error::Unsupported(_))));
        }
        assert!(Archive::of(io::Cursor::new(rar(&files, SOLID, STORED)?)).is_ok());
        // One damaged page does not hide the others.
        assert!(Archive::of(io::Cursor::new(rar(&files, 0, COMPRESSED)?)).is_ok());
        Ok(())
    }

    #[test]
    fn compressed_cbr_are_read_in_any_order() -> Result<()> {
        let old: &[u8] = include_bytes!("../tests/rar/compressed.rar");
        let solid: &[u8] = include_bytes!("../tests/rar/solid.rar");
        for file in [old, solid] {
            let mut book = Archive::of(io::Cursor::new(file))?;
            let Inside::Rar(_, places) = &book.inside else {
                return Err(Error::Gone);
            };
            let mut names: Vec<String> = places.keys().cloned().collect();
            names.sort();
            assert!(names.len() > 2);
            let read = |book: &mut Archive, name: &String| book.read(name, LARGEST_FILE);
            let forth: Result<Vec<_>> = names.iter().map(|it| read(&mut book, it)).collect();
            let back: Result<Vec<_>> = names.iter().rev().map(|it| read(&mut book, it)).collect();
            let mut back = back?;
            back.reverse();
            assert_eq!(forth?, back);
            assert!(back.iter().all(|it| !it.is_empty()));
        }
        Ok(())
    }
}
