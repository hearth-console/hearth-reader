//! A book in a file: the pictures of a CBZ, or those of a directory.

use std::borrow::Cow;
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Seek};
use std::path::{Path, PathBuf};

use image::ImageReader;
use quick_xml::events::Event;
use zip::ZipArchive;
use zip::result::ZipError;

use crate::naming;
use crate::shelf::{self, Error, Flow, Pages, Result, Size};

/// The extensions of the files that are books, in small letters.
const BOOKS: [&str; 2] = ["cbz", "zip"];
const PICTURES: [&str; 6] = ["jpg", "jpeg", "png", "webp", "gif", "bmp"];
/// What tells about a book, among its pictures.
const ABOUT: &str = "comicinfo.xml";
/// Larger than any page, in bytes: an archive may tell any size.
const LARGEST_FILE: u64 = 256 << 20;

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
}

enum Inside {
    Directory(PathBuf),
    Zip(Box<ZipArchive<BufReader<Box<dyn Source>>>>),
}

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
        let archive = ZipArchive::new(BufReader::new(file))?;
        let names = archive.file_names().flatten().map(Cow::into_owned);
        let names = names.collect();
        Ok(Self::new(Inside::Zip(Box::new(archive)), names))
    }

    fn new(inside: Inside, mut pages: Vec<String>) -> Self {
        pages.retain(|name| is_picture(Path::new(name)) && !name.split('/').any(is_hidden));
        pages.sort_by(|a, b| naming::order(a, b));
        Self { inside, pages }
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
        })
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    /// The file of the picture of a page.
    pub fn page(&mut self, index: usize) -> Result<Vec<u8>> {
        let name = self.pages.get(index).ok_or(Error::Gone)?.clone();
        self.read(&name)
    }

    /// The size of each page, from the start of its file.
    fn sizes(&mut self) -> Vec<Option<Size>> {
        let sizes = self.pages.iter().map(|name| match &mut self.inside {
            Inside::Directory(directory) => size(File::open(directory.join(name)).ok()?),
            Inside::Zip(archive) => size(archive.by_name(name).ok()?),
        });
        sizes.collect()
    }

    /// What the book tells about itself; nothing when it does not.
    pub fn about(&mut self) -> Result<About> {
        let name = match &self.inside {
            Inside::Directory(_) => None,
            Inside::Zip(archive) => archive
                .file_names()
                .flatten()
                .find(|name| {
                    let name = name.rsplit('/').next().unwrap_or(name);
                    name.eq_ignore_ascii_case(ABOUT)
                })
                .map(Cow::into_owned),
        };
        match name {
            Some(name) => Ok(about(&self.read(&name)?)),
            None => Ok(About::default()),
        }
    }

    fn read(&mut self, name: &str) -> Result<Vec<u8>> {
        let mut content = Vec::new();
        match &mut self.inside {
            Inside::Directory(directory) => File::open(directory.join(name))?
                .take(LARGEST_FILE)
                .read_to_end(&mut content)?,
            Inside::Zip(archive) => archive
                .by_name(name)?
                .take(LARGEST_FILE)
                .read_to_end(&mut content)?,
        };
        Ok(content)
    }
}

/// `None` when it cannot be read: the page then tells when it is shown.
fn size(file: impl Read) -> Option<Size> {
    /// Before it, a file may have a preview, a profile and notes.
    const HEAD: u64 = 1 << 20;
    let mut head = Vec::new();
    file.take(HEAD).read_to_end(&mut head).ok()?;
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
}
