//! Kavita (<https://www.kavitareader.com/docs/api/>), 0.8.9 or later, which
//! takes its keys in a header.

use std::collections::HashSet;

use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Error, Result, Site, probe, read};
use crate::naming::{Kind, Name};
use crate::shelf::{
    self, Book, Category, CategoryKind, Cover, Details, Flow, Key, Pages, Part, Progress, Series,
    Shelf, ShelfId, Size,
};

/// How many series a row of the home screen shows at most.
const ROW: usize = 20;
/// How many series are read at once from a library.
const PART: usize = 200;

/// Of the servers' own numbers: what a series is made of.
const EPUB: u32 = 3;
/// The kinds of libraries that hold manga.
const MANGA: u32 = 0;
/// What a volume or a chapter without a number has instead.
const NO_NUMBER: f64 = -100_000.0;
const SPECIAL: f64 = 100_000.0;

pub(super) fn answers(site: &Site) -> Result<Option<String>> {
    let answer = probe(site, "api/Health")?;
    // In quotes or not, as it takes the request for one of JSON or of text.
    let health = answer.filter(|(_, answer)| matches!(&**answer, b"Ok" | b"\"Ok\""));
    Ok(health.map(|(address, _)| address))
}

/// The key that the server gave to this reader.
pub(super) fn sign_in(site: &Site, name: &str, password: &str) -> Result<String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct User {
        api_key: Option<String>,
    }
    let credentials = json!({ "username": name, "password": password, "apiKey": "" });
    let user: User = read(site.send("api/Account/login", &[], &credentials)?)?;
    user.api_key
        .filter(|key| !key.is_empty())
        .ok_or(Error::TooOld)
}

pub struct Kavita {
    site: Site,
    /// The pages are only given to an address with the key in it.
    key: String,
    shelf: ShelfId,
}

#[derive(Deserialize)]
struct LibraryDto {
    id: u32,
    name: String,
    #[serde(rename = "type")]
    kind: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SeriesDto {
    id: u32,
    name: String,
    localized_name: Option<String>,
    format: u32,
    library_id: u32,
}

/// A series among the results of a search, or among those that changed.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Mention {
    series_id: u32,
    #[serde(alias = "seriesName")]
    name: String,
    format: u32,
}

#[derive(Deserialize)]
struct Search {
    series: Vec<Mention>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Contents {
    specials: Vec<Chapter>,
    chapters: Vec<Chapter>,
    volumes: Vec<Volume>,
    library_type: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Volume {
    min_number: f64,
    name: String,
    chapters: Vec<Chapter>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Chapter {
    id: u32,
    volume_id: u32,
    range: String,
    min_number: f64,
    title: String,
    title_name: Option<String>,
    pages: usize,
    pages_read: usize,
    /// In UTC, without saying so.
    last_reading_progress_utc: Option<DateTime>,
    format: Option<u32>,
}

#[derive(Deserialize)]
struct Metadata {
    summary: Option<String>,
    writers: Vec<Person>,
    pencillers: Vec<Person>,
    genres: Vec<Genre>,
}

#[derive(Deserialize)]
struct Genre {
    id: u32,
    title: String,
}

#[derive(Deserialize)]
struct Person {
    name: String,
}

#[derive(Deserialize)]
struct Dimension {
    width: u32,
    height: u32,
}

/// What the server asks for to remember a page, all of it in the id of a book.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BookId {
    library: u32,
    series: u32,
    volume: u32,
    chapter: u32,
}

impl BookId {
    fn read(id: &str) -> Option<Self> {
        let mut numbers = id.split('-').map(|number| number.parse().ok());
        let mut number = || numbers.next().flatten();
        Some(Self {
            library: number()?,
            series: number()?,
            volume: number()?,
            chapter: number()?,
        })
    }

    fn write(self) -> String {
        format!(
            "{}-{}-{}-{}",
            self.library, self.series, self.volume, self.chapter
        )
    }
}

impl Chapter {
    fn number(&self) -> Option<&str> {
        (self.min_number > NO_NUMBER && self.min_number < SPECIAL).then_some(&*self.range)
    }

    fn title(&self) -> &str {
        self.title_name.as_deref().unwrap_or_default()
    }

    fn progress(&self) -> Progress {
        let at = self.last_reading_progress_utc;
        Progress {
            page: self.pages_read.min(self.pages.saturating_sub(1)),
            finished: self.pages > 0 && self.pages_read >= self.pages,
            at: at
                .filter(|at| at.year() > 1)
                .and_then(|at| at.to_zoned(TimeZone::UTC).ok())
                .map(|at| at.timestamp()),
        }
    }
}

impl Contents {
    /// The chapters in the order in which they are read, each with its name.
    fn books(self) -> Vec<(Name, Chapter)> {
        let mut books = Vec::new();
        for volume in self.volumes {
            let is_number = volume.min_number > NO_NUMBER && volume.min_number < SPECIAL;
            // "Volume 3", or "3".
            let number = volume.name.rsplit(' ').next().unwrap_or_default();
            let is_alone = volume.chapters.len() == 1;
            for chapter in volume.chapters {
                // The chapters outside of any volume are in one without a number.
                let mut name = match chapter.number() {
                    Some(number) if !is_alone || !is_number => Name::chapter(number),
                    _ if is_number => Name::volume(number),
                    _ => Name::titled(&chapter.title),
                };
                if name.kind != Kind::Other {
                    name.title = chapter.title().to_owned();
                }
                books.push((name, chapter));
            }
        }
        let known: HashSet<u32> = books.iter().map(|(_, chapter)| chapter.id).collect();
        let loose = self.chapters.into_iter().chain(self.specials);
        for chapter in loose.filter(|chapter| !known.contains(&chapter.id)) {
            let name = match chapter.number() {
                Some(number) => Name {
                    title: chapter.title().to_owned(),
                    ..Name::chapter(number)
                },
                None => Name::titled(match chapter.title() {
                    "" => &chapter.title,
                    title => title,
                }),
            };
            books.push((name, chapter));
        }
        books
    }
}

impl Kavita {
    pub(super) fn new(site: Site, key: &str, shelf: ShelfId) -> Self {
        Self {
            site,
            key: key.to_owned(),
            shelf,
        }
    }

    fn key(&self, id: String) -> Key {
        Key {
            shelf: self.shelf,
            id,
        }
    }

    fn one(&self, id: u32, title: String) -> Series {
        Series {
            key: self.key(id.to_string()),
            title,
            unread: None,
        }
    }

    fn series(&self, series: Vec<SeriesDto>) -> Vec<Series> {
        let series = series.into_iter().filter(|series| series.format != EPUB);
        series.map(|it| self.one(it.id, it.title())).collect()
    }

    fn mentions(&self, series: Vec<Mention>) -> Vec<Series> {
        let series = series.into_iter().filter(|series| series.format != EPUB);
        series.map(|it| self.one(it.series_id, it.name)).collect()
    }

    fn list(
        &self,
        category: Option<&Category>,
        number: usize,
        size: usize,
        by: u32,
    ) -> Result<Part> {
        // The number of a page, from 1.
        let (number, many) = (number.to_string(), size.to_string());
        let is_by_name = by == BY_NAME;
        let filter = json!({
            "id": 0,
            "entityType": 0,
            "combination": 1,
            "limitTo": 0,
            "statements": category.map(within).into_iter().collect::<Vec<_>>(),
            "sortOptions": { "sortField": by, "isAscending": is_by_name },
        });
        let query = [("PageNumber", &*number), ("PageSize", &*many)];
        let listed: Vec<SeriesDto> = self.site.post("api/Series/all-v2", &query, &filter)?;
        Ok(Part {
            more: listed.len() == size,
            series: self.series(listed),
        })
    }

    fn books(&self, series: &SeriesDto) -> Result<(Vec<Book>, u32)> {
        let id = series.id.to_string();
        let contents: Contents = self
            .site
            .get("api/Series/series-detail", &[("seriesId", &*id)])?;
        let kind = contents.library_type;
        let books = contents.books().into_iter();
        let books = books.filter(|(_, chapter)| chapter.format != Some(EPUB) && chapter.pages > 0);
        let books = books.map(|(name, chapter)| Book {
            key: self.key(
                BookId {
                    library: series.library_id,
                    series: series.id,
                    volume: chapter.volume_id,
                    chapter: chapter.id,
                }
                .write(),
            ),
            series: self.key(id.clone()),
            series_title: series.title(),
            name,
            pages: chapter.pages,
            progress: chapter.progress(),
        });
        Ok((books.collect(), kind))
    }
}

const BY_NAME: u32 = 1;
const BY_LAST_CHAPTER: u32 = 4;

/// The series of a category, in the words of the server.
fn within(category: &Category) -> Value {
    const GENRES: u32 = 18;
    const LIBRARIES: u32 = 19;
    const EQUAL: u32 = 0;
    let field = match category.kind {
        CategoryKind::Library => LIBRARIES,
        CategoryKind::Genre => GENRES,
    };
    json!({ "field": field, "comparison": EQUAL, "value": category.id })
}

impl SeriesDto {
    /// The name in the language of the reader, where there is one.
    fn title(&self) -> String {
        let localized = self.localized_name.as_ref();
        localized
            .filter(|name| !name.is_empty())
            .unwrap_or(&self.name)
            .clone()
    }
}

fn book_id(id: &str) -> shelf::Result<BookId> {
    BookId::read(id).ok_or(shelf::Error::Gone)
}

impl Shelf for Kavita {
    fn libraries(&self) -> shelf::Result<Vec<Category>> {
        /// Those that hold novels.
        const WITHOUT_PICTURES: [u32; 2] = [2, 4];
        let libraries: Vec<LibraryDto> = self.site.get("api/Library/libraries", &[])?;
        let libraries = libraries.into_iter();
        Ok(libraries
            .filter(|library| !WITHOUT_PICTURES.contains(&library.kind))
            .map(|library| Category {
                kind: CategoryKind::Library,
                id: library.id.to_string(),
                name: library.name,
            })
            .collect())
    }

    fn genres(&self) -> shelf::Result<Vec<Category>> {
        let genres: Vec<Genre> = self.site.get("api/Metadata/genres", &[])?;
        let genres = genres.into_iter().map(|genre| Category {
            kind: CategoryKind::Genre,
            id: genre.id.to_string(),
            name: genre.title,
        });
        Ok(genres.collect())
    }

    fn started(&self) -> shelf::Result<Vec<Book>> {
        let row = ROW.to_string();
        let query = [("PageNumber", "1"), ("PageSize", &*row)];
        let series: Vec<SeriesDto> = self.site.post("api/Series/on-deck", &query, &json!({}))?;
        let mut started = Vec::new();
        for series in series.iter().filter(|series| series.format != EPUB) {
            // The server only tells which series are under way.
            let (books, _) = self.books(series)?;
            let details = Details {
                series: self.one(series.id, series.title()),
                authors: Vec::new(),
                genres: Vec::new(),
                summary: String::new(),
                flow: None,
                books,
            };
            let next = details.next();
            started.extend(next.and_then(|next| details.books.into_iter().nth(next)));
        }
        Ok(started)
    }

    fn latest(&self, category: Option<&Category>) -> shelf::Result<Part> {
        Ok(self.list(category, 1, ROW, BY_LAST_CHAPTER)?)
    }

    fn all(&self, category: Option<&Category>, part: usize) -> shelf::Result<Part> {
        Ok(self.list(category, part + 1, PART, BY_NAME)?)
    }

    fn search(&self, words: &str) -> shelf::Result<Vec<Series>> {
        let query = [("queryString", words)];
        let found: Search = self.site.get("api/Search/search", &query)?;
        Ok(self.mentions(found.series))
    }

    fn details(&self, id: &str) -> shelf::Result<Details> {
        let series: SeriesDto = self.site.get(&format!("api/Series/{id}"), &[])?;
        let about: Metadata = self.site.get("api/Series/metadata", &[("seriesId", id)])?;
        let (books, library) = self.books(&series)?;
        let people = about.writers.into_iter().chain(about.pencillers);
        Ok(Details {
            series: self.one(series.id, series.title()),
            authors: shelf::once_each(people.map(|person| person.name)),
            genres: about.genres.into_iter().map(|genre| genre.title).collect(),
            summary: about.summary.unwrap_or_default(),
            flow: (library == MANGA).then_some(Flow::RightToLeft),
            books,
        })
    }

    fn pages(&self, book: &str) -> shelf::Result<Pages> {
        let chapter = book_id(book)?.chapter.to_string();
        let query = [("chapterId", &*chapter), ("extractPdf", "true")];
        let sizes: Vec<Dimension> = self.site.get("api/Reader/file-dimensions", &query)?;
        let size = |Dimension { width, height }| Size::new(width, height);
        Ok(Pages {
            sizes: sizes.into_iter().map(size).collect(),
            flow: None,
            version: None,
        })
    }

    fn page(&self, book: &str, index: usize) -> shelf::Result<Vec<u8>> {
        let chapter = book_id(book)?.chapter.to_string();
        let query = [
            ("chapterId", &*chapter),
            ("page", &*index.to_string()),
            ("extractPdf", "true"),
            ("apiKey", &*self.key),
        ];
        Ok(self.site.picture("api/Reader/image", &query)?)
    }

    fn cover(&self, of: &Cover) -> shelf::Result<Vec<u8>> {
        Ok(match of {
            Cover::Series(id) => self
                .site
                .picture("api/Image/series-cover", &[("seriesId", id)])?,
            Cover::Book(id) => {
                let chapter = book_id(id)?.chapter.to_string();
                let query = [("chapterId", &*chapter)];
                self.site.picture("api/Image/chapter-cover", &query)?
            }
        })
    }

    fn mark(&self, book: &str, progress: Progress) -> shelf::Result<()> {
        let id = book_id(book)?;
        if progress.finished {
            let read = json!({
                "seriesId": id.series,
                "chapterId": id.chapter,
                "generateReadingSession": true,
            });
            self.site.send("api/Reader/mark-chapter-read", &[], &read)?;
            return Ok(());
        }
        let place = json!({
            "libraryId": id.library,
            "seriesId": id.series,
            "volumeId": id.volume,
            "chapterId": id.chapter,
            "pageNum": progress.page,
        });
        self.site.send("api/Reader/progress", &[], &place)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_id_of_a_book_is_read_back() {
        let id = BookId {
            library: 2,
            series: 30,
            volume: 4,
            chapter: 512,
        };
        assert_eq!(BookId::read(&id.write()), Some(id));
        assert_eq!(BookId::read("2-30-4"), None);
        assert_eq!(BookId::read("2-30-4-x"), None);
    }
}
