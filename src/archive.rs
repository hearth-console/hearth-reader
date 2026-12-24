//! A book in a file: the pictures of a CBZ, or those of a directory.

use std::fs::{self, File};
use std::io::{self, BufReader, Read};
use std::path::{Path, PathBuf};

use image::ImageReader;
use quick_xml::events::Event;
use zip::ZipArchive;
use zip::result::ZipError;

use crate::naming;
use crate::shelf::{Error, Flow, Result, Size};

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
    Zip(Box<ZipArchive<BufReader<File>>>),
}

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
                names.extend(entry?.file_name().into_string().ok());
            }
            (Inside::Directory(path.to_owned()), names)
        } else {
            let archive = ZipArchive::new(BufReader::new(File::open(path)?))?;
            let names = archive.file_names().map(str::to_owned).collect();
            (Inside::Zip(Box::new(archive)), names)
        };
        let mut pages: Vec<String> = names;
        pages.retain(|name| is_picture(Path::new(name)) && !name.split('/').any(is_hidden));
        pages.sort_by(|a, b| naming::order(a, b));
        Ok(Self { inside, pages })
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
    pub fn sizes(&mut self) -> Result<Vec<Option<Size>>> {
        let pages = self.pages.clone();
        let sizes = pages.iter().map(|name| match &mut self.inside {
            Inside::Directory(directory) => Ok(size(File::open(directory.join(name))?)),
            Inside::Zip(archive) => Ok(size(archive.by_name(name)?)),
        });
        sizes.collect()
    }

    /// What the book tells about itself; nothing when it does not.
    pub fn about(&mut self) -> Result<About> {
        let name = match &self.inside {
            Inside::Directory(_) => None,
            Inside::Zip(archive) => archive
                .file_names()
                .find(|name| {
                    let name = name.rsplit('/').next().unwrap_or(name);
                    name.eq_ignore_ascii_case(ABOUT)
                })
                .map(str::to_owned),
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
    (width > 0 && height > 0).then_some(Size { width, height })
}

/// Reads a `ComicInfo.xml`
/// (<https://anansi-project.github.io/docs/comicinfo/documentation>), as far as
/// it is well written.
fn about(xml: &[u8]) -> About {
    let mut about = About::default();
    let mut reader = quick_xml::Reader::from_reader(xml);
    let mut within = Vec::new();
    let mut text = String::new();
    loop {
        match reader.read_event() {
            Ok(Event::Start(tag)) => {
                within = tag.local_name().as_ref().to_vec();
                text.clear();
            }
            Ok(Event::Text(part)) => {
                text.push_str(&part.decode().unwrap_or_default());
            }
            Ok(Event::CData(part)) => {
                text.push_str(&part.decode().unwrap_or_default());
            }
            Ok(Event::GeneralRef(entity)) => {
                let entity = entity.decode().unwrap_or_default();
                if let Ok(it) = quick_xml::escape::unescape(&format!("&{entity};")) {
                    text.push_str(&it);
                }
            }
            Ok(Event::End(_)) => {
                let value = text.trim();
                match within.as_slice() {
                    b"Writer" | b"Penciller" => {
                        for name in value.split(',').map(str::trim) {
                            // One who both wrote and drew it is there twice.
                            if !name.is_empty() && !about.authors.iter().any(|it| it == name) {
                                about.authors.push(name.to_owned());
                            }
                        }
                    }
                    b"Summary" => about.summary = value.to_owned(),
                    b"Manga" => {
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
            <Manga>YesAndRightToLeft</Manga><Pages><Page Image=\"0\"/></Pages></ComicInfo>";
        let expected = About {
            authors: vec!["Ada".to_owned(), "Bo".to_owned()],
            summary: "Cats & witches".to_owned(),
            flow: Some(Flow::RightToLeft),
        };
        assert_eq!(about(xml), expected);
        assert_eq!(about(b"<ComicInfo><Summary>Cut"), About::default());
        assert_eq!(about(b"\xff\xfe"), About::default());
    }
}
