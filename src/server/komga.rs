//! Komga (<https://komga.org/docs/openapi/komga-api>), 1.20 or later, which has
//! keys that stand for a password.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};
use ureq::http::header::AUTHORIZATION;

use super::{Error, NAME, Result, Site, answered, probe, read};
use crate::naming::Name;
use crate::shelf::{
    self, Book, Category, CategoryKind, Cover, Details, Flow, Key, Pages, Part, Progress, Series,
    Shelf, ShelfId, Size,
};

/// How many books or series a row of the home screen shows at most.
const ROW: &str = "20";
/// How many series are read at once from a library.
const PART: &str = "200";

pub(super) fn answers(site: &Site) -> Result<Option<String>> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Claim {
        #[serde(rename = "isClaimed")]
        _is_claimed: bool,
    }
    let answer = probe(site, "api/v1/claim")?;
    let claim = answer.filter(|(_, answer)| serde_json::from_slice::<Claim>(answer).is_ok());
    Ok(claim.map(|(address, _)| address))
}

/// The key made for this console.
pub(super) fn sign_in(site: &Site, name: &str, password: &str) -> Result<String> {
    #[derive(Deserialize)]
    struct Made {
        key: String,
    }
    let credentials = STANDARD.encode(format!("{name}:{password}"));
    // The server refuses a second key with the same comment.
    let comment = format!("{NAME} {}", Timestamp::now().strftime("%Y-%m-%d %H:%M:%S"));
    let answer = site
        .agent
        .post(site.url("api/v2/users/me/api-keys"))
        .header(AUTHORIZATION, format!("Basic {credentials}"))
        .send_json(json!({ "comment": comment }));
    match answer {
        Err(ureq::Error::StatusCode(404 | 405)) => Err(Error::TooOld),
        answer => Ok(read::<Made>(answered(answer)?)?.key),
    }
}

pub struct Komga {
    site: Site,
    shelf: ShelfId,
}

#[derive(Deserialize)]
struct Listed<T> {
    content: Vec<T>,
    last: bool,
}

#[derive(Deserialize)]
struct LibraryDto {
    id: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SeriesDto {
    id: String,
    books_count: usize,
    books_read_count: usize,
    metadata: SeriesMetadata,
    books_metadata: BooksMetadata,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SeriesMetadata {
    title: String,
    summary: String,
    reading_direction: String,
    genres: Vec<String>,
}

#[derive(Deserialize)]
struct BooksMetadata {
    authors: Vec<Author>,
    summary: String,
}

#[derive(Deserialize)]
struct Author {
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BookDto {
    id: String,
    series_id: String,
    series_title: String,
    media: Media,
    metadata: BookMetadata,
    read_progress: Option<ReadProgress>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Media {
    status: String,
    media_profile: String,
    pages_count: usize,
    #[serde(default)]
    epub_divina_compatible: bool,
}

#[derive(Deserialize)]
struct BookMetadata {
    title: String,
    number: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadProgress {
    /// From 1.
    page: usize,
    completed: bool,
    read_date: Option<Timestamp>,
}

#[derive(Deserialize)]
struct PageDto {
    width: Option<u32>,
    height: Option<u32>,
}

impl BookDto {
    /// Whether it is made of pictures, and the server could open it.
    fn is_readable(&self) -> bool {
        let is_pictures = self.media.media_profile != "EPUB" || self.media.epub_divina_compatible;
        self.media.status == "READY" && is_pictures && self.media.pages_count > 0
    }
}

impl Komga {
    pub(super) fn new(site: Site, shelf: ShelfId) -> Self {
        Self { site, shelf }
    }

    fn key(&self, id: String) -> Key {
        Key {
            shelf: self.shelf,
            id,
        }
    }

    fn series(&self, series: SeriesDto) -> Series {
        Series {
            key: self.key(series.id),
            title: series.metadata.title,
            unread: Some(series.books_count.saturating_sub(series.books_read_count)),
        }
    }

    fn book(&self, book: BookDto) -> Book {
        let mut name = Name::read(&book.metadata.title, &book.series_title);
        // Its number may be told beside a title that has none.
        if name.number.is_empty() && name.title != book.series_title {
            let numbered = Name::volume(&book.metadata.number);
            if book
                .metadata
                .number
                .starts_with(|c: char| c.is_ascii_digit())
            {
                name = Name {
                    title: name.title,
                    ..numbered
                };
            }
        }
        let progress = book.read_progress.map(|read| Progress {
            page: read.page.saturating_sub(1),
            finished: read.completed,
            at: read.read_date,
        });
        Book {
            key: self.key(book.id),
            series: self.key(book.series_id),
            series_title: book.series_title,
            name,
            pages: book.media.pages_count,
            progress: progress.unwrap_or_default(),
        }
    }

    fn books(&self, listed: Listed<BookDto>) -> Vec<Book> {
        let books = listed.content.into_iter();
        books
            .filter(BookDto::is_readable)
            .map(|book| self.book(book))
            .collect()
    }

    fn list_series(&self, query: &[(&str, &str)], search: &Value) -> Result<Part> {
        let listed = self.site.post("api/v1/series/list", query, search)?;
        Ok(self.part(listed))
    }

    fn part(&self, listed: Listed<SeriesDto>) -> Part {
        Part {
            more: !listed.last,
            series: listed
                .content
                .into_iter()
                .map(|it| self.series(it))
                .collect(),
        }
    }
}

fn is(field: &str, value: &str) -> Value {
    json!({ field: { "operator": "is", "value": value } })
}

/// What leaves the series of a category alone.
fn within(category: Option<&Category>) -> Value {
    let Some(category) = category else {
        return json!({});
    };
    let field = match category.kind {
        CategoryKind::Library => "libraryId",
        CategoryKind::Genre => "genre",
    };
    json!({ "condition": is(field, &category.id) })
}

/// The server keeps the genres in small letters.
fn named(genre: &str) -> String {
    let mut letters = genre.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect()
}

fn flow(direction: &str) -> Option<Flow> {
    match direction {
        "LEFT_TO_RIGHT" => Some(Flow::LeftToRight),
        "RIGHT_TO_LEFT" => Some(Flow::RightToLeft),
        "VERTICAL" | "WEBTOON" => Some(Flow::Down),
        _ => None,
    }
}

impl Shelf for Komga {
    fn libraries(&self) -> shelf::Result<Vec<Category>> {
        let libraries: Vec<LibraryDto> = self.site.get("api/v1/libraries", &[])?;
        let libraries = libraries.into_iter();
        Ok(libraries
            .map(|LibraryDto { id, name }| Category {
                kind: CategoryKind::Library,
                id,
                name,
            })
            .collect())
    }

    fn genres(&self) -> shelf::Result<Vec<Category>> {
        let genres: Vec<String> = self.site.get("api/v1/genres", &[])?;
        let genres = genres.into_iter().map(|id| Category {
            kind: CategoryKind::Genre,
            name: named(&id),
            id,
        });
        Ok(genres.collect())
    }

    fn started(&self) -> shelf::Result<Vec<Book>> {
        let started = self.site.post(
            "api/v1/books/list",
            &[("size", ROW), ("sort", "readProgress.readDate,desc")],
            &json!({ "condition": is("readStatus", "IN_PROGRESS") }),
        )?;
        let mut books = self.books(started);
        books.extend(self.books(self.site.get("api/v1/books/ondeck", &[("size", ROW)])?));
        Ok(books)
    }

    fn latest(&self, category: Option<&Category>) -> shelf::Result<Part> {
        let query = [("size", ROW), ("sort", "lastModified,desc")];
        Ok(self.list_series(&query, &within(category))?)
    }

    fn all(&self, category: Option<&Category>, part: usize) -> shelf::Result<Part> {
        let query = [
            ("size", PART),
            ("page", &*part.to_string()),
            ("sort", "metadata.titleSort,asc"),
        ];
        Ok(self.list_series(&query, &within(category))?)
    }

    fn search(&self, words: &str) -> shelf::Result<Vec<Series>> {
        let search = json!({ "fullTextSearch": words });
        Ok(self.list_series(&[("size", PART)], &search)?.series)
    }

    fn details(&self, id: &str) -> shelf::Result<Details> {
        let series: SeriesDto = self.site.get(&format!("api/v1/series/{id}"), &[])?;
        let listed = self.site.post(
            "api/v1/books/list",
            &[("unpaged", "true"), ("sort", "metadata.numberSort,asc")],
            &json!({ "condition": is("seriesId", id) }),
        )?;
        let authors = series.books_metadata.authors.iter();
        let summary = if series.metadata.summary.is_empty() {
            series.books_metadata.summary.clone()
        } else {
            series.metadata.summary.clone()
        };
        Ok(Details {
            authors: shelf::once_each(authors.map(|author| author.name.clone())),
            summary,
            genres: series.metadata.genres.iter().map(|it| named(it)).collect(),
            flow: flow(&series.metadata.reading_direction),
            series: self.series(series),
            books: self.books(listed),
        })
    }

    fn pages(&self, book: &str) -> shelf::Result<Pages> {
        let path = format!("api/v1/books/{book}/pages");
        let pages: Vec<PageDto> = self.site.get(&path, &[])?;
        let size = |page: PageDto| Size::new(page.width?, page.height?);
        Ok(Pages {
            sizes: pages.into_iter().map(size).collect(),
            flow: None,
            version: None,
        })
    }

    fn page(&self, book: &str, index: usize) -> shelf::Result<Vec<u8>> {
        let path = format!("api/v1/books/{book}/pages/{}", index + 1);
        Ok(self.site.picture(&path, &[])?)
    }

    fn cover(&self, of: &Cover) -> shelf::Result<Vec<u8>> {
        let path = match of {
            Cover::Series(id) => format!("api/v1/series/{id}/thumbnail"),
            Cover::Book(id) => format!("api/v1/books/{id}/thumbnail"),
        };
        Ok(self.site.picture(&path, &[])?)
    }

    fn mark(&self, book: &str, progress: Progress) -> shelf::Result<()> {
        let path = format!("api/v1/books/{book}/read-progress");
        let url = self.site.url(&path);
        let done = if progress == Progress::default() {
            self.site.signed(self.site.agent.delete(url)).call()
        } else {
            let read = json!({ "page": progress.page + 1, "completed": progress.finished });
            self.site.signed(self.site.agent.patch(url)).send_json(read)
        };
        answered(done)?;
        Ok(())
    }
}
