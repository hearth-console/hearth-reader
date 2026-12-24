//! What a feed of a catalogue says, as far as the application uses it.

use quick_xml::XmlVersion;
use quick_xml::events::{BytesStart, Event};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::shelf;

const FEED: &str = "application/atom+xml";
/// Of a link to a single entry, which says no more than the entry where it is.
const ALONE: &str = "type=entry";
const IMAGE: &str = "http://opds-spec.org/image";
const THUMBNAIL: &str = "http://opds-spec.org/image/thumbnail";
const ACQUISITION: &str = "http://opds-spec.org/acquisition";
const OPEN_ACCESS: &str = "http://opds-spec.org/acquisition/open-access";
const STREAM: &str = "http://vaemendis.net/opds-pse/stream";
/// The types of a CBZ and of a CBR, as servers write them.
const BOOKS: [&str; 8] = [
    "application/vnd.comicbook+zip",
    "application/x-cbz",
    "application/x-zip-compressed",
    "application/zip",
    "application/vnd.comicbook-rar",
    "application/x-cbr",
    "application/x-rar-compressed",
    "application/vnd.rar",
];

/// More pages than any book, and elements within one another than any feed.
const MOST_PAGES: usize = 20_000;
const DEEPEST: usize = 64;

/// An address with names between braces, for something else to take their place.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Template {
    /// The feed that it comes from.
    base: Url,
    text: String,
}

impl Template {
    pub fn fill(&self, value: impl Fn(&str) -> String) -> Option<Url> {
        let mut filled = String::new();
        let mut left = self.text.as_str();
        while let Some((before, after)) = left.split_once('{') {
            let (name, after) = after.split_once('}')?;
            filled.push_str(before);
            filled.push_str(&value(name.trim_end_matches('?')));
            left = after;
        }
        filled.push_str(left);
        self.base.join(&filled).ok()
    }
}

/// The pages of a book, one by one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stream {
    pub pages: Template,
    pub count: usize,
    /// The page where the server knows the reader to be, from 1.
    pub last_read: Option<usize>,
}

/// A book when it has a stream or a file, and else what leads to a feed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub authors: Vec<String>,
    pub cover: Option<Url>,
    pub stream: Option<Stream>,
    pub file: Option<Url>,
    pub feed: Option<Url>,
}

impl Entry {
    pub fn is_book(&self) -> bool {
        self.stream.is_some() || self.file.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Search {
    /// The document that tells how.
    Told(Url),
    Here(Template),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Feed {
    pub title: String,
    /// Where the rest of it is.
    pub next: Option<Url>,
    pub search: Option<Search>,
    /// Those that can be read, or lead further.
    pub entries: Vec<Entry>,
}

struct Link {
    relation: String,
    kind: String,
    address: String,
    count: Option<usize>,
    last_read: Option<usize>,
}

/// The value of an attribute, whatever its prefix.
fn attribute(tag: &BytesStart<'_>, name: &str) -> Option<String> {
    let mut all = tag.attributes();
    let mut all = all.with_checks(false).flatten();
    let found = all.find(|it| it.key.local_name().as_ref() == name)?;
    let value = found.normalized_value(XmlVersion::Implicit1_0).ok()?;
    Some(value.into_owned())
}

impl Link {
    fn read(tag: &BytesStart<'_>) -> Option<Self> {
        let number = |name| attribute(tag, name)?.parse().ok();
        Some(Self {
            relation: attribute(tag, "rel").unwrap_or_default(),
            kind: attribute(tag, "type").unwrap_or_default(),
            address: attribute(tag, "href")?,
            count: number("count"),
            last_read: number("lastRead"),
        })
    }

    fn is_feed(&self) -> bool {
        self.kind.starts_with(FEED) && !self.kind.replace(' ', "").contains(ALONE)
    }

    fn is_book(&self, url: &Url) -> bool {
        let kind = self.kind.split(';').next().unwrap_or_default().trim();
        let path = url.path().to_ascii_lowercase();
        BOOKS.contains(&kind) || path.ends_with(".cbz") || path.ends_with(".cbr")
    }
}

impl Feed {
    /// `None` when it is something else.
    pub fn read(xml: &[u8], base: &Url) -> Option<Self> {
        let mut reader = quick_xml::Reader::from_reader(xml);
        let mut feed = Self::default();
        let mut entry: Option<Entry> = None;
        // The names of the elements that are open.
        let mut within: Vec<String> = Vec::new();
        let mut text = String::new();
        loop {
            let event = reader.read_event().ok()?;
            let (tag, is_empty) = match &event {
                Event::Start(tag) => (tag, false),
                Event::Empty(tag) => (tag, true),
                Event::Text(part) => {
                    text.push_str(&part.xml10_content());
                    continue;
                }
                Event::CData(part) => {
                    text.push_str(&part.xml10_content());
                    continue;
                }
                Event::GeneralRef(entity) => {
                    if let Ok(it) = quick_xml::escape::unescape(&format!("&{};", &**entity)) {
                        text.push_str(&it);
                    }
                    continue;
                }
                Event::End(_) => {
                    let name = within.pop()?;
                    let parents: Vec<&str> = within.iter().map(String::as_str).collect();
                    let value = || text.trim().to_owned();
                    match (parents.as_slice(), name.as_str(), &mut entry) {
                        ([], "feed", _) => return Some(feed),
                        (["feed"], "title", _) => feed.title = value(),
                        (["feed"], "entry", entry) => {
                            let read = entry.take();
                            feed.entries
                                .extend(read.filter(|it| it.is_book() || it.feed.is_some()));
                        }
                        (["feed", "entry"], "id", Some(entry)) => entry.id = value(),
                        (["feed", "entry"], "title", Some(entry)) => entry.title = value(),
                        (["feed", "entry", "author"], "name", Some(entry)) => {
                            entry.authors.push(value());
                        }
                        _ => {}
                    }
                    continue;
                }
                Event::Eof => return None,
                _ => continue,
            };
            let name = tag.local_name().as_ref().to_owned();
            match (within.len(), name.as_str()) {
                (0, "feed") => {}
                (0, _) => return None,
                (1, "entry") => entry = Some(Entry::default()),
                (1 | 2, "link") => {
                    if let Some(link) = Link::read(tag) {
                        match &mut entry {
                            Some(entry) => entry.learn(link, base),
                            None => feed.learn(link, base),
                        }
                    }
                }
                _ => {}
            }
            // A title may be written with marks in it.
            if !within.iter().any(|it| it == "title") {
                text.clear();
            }
            if !is_empty {
                if within.len() == DEEPEST {
                    return None;
                }
                within.push(name);
            }
        }
    }

    fn learn(&mut self, link: Link, base: &Url) {
        match link.relation.as_str() {
            "next" => self.next = base.join(&link.address).ok(),
            "search" if link.address.contains('{') => {
                self.search = Some(Search::Here(Template {
                    base: base.clone(),
                    text: link.address,
                }));
            }
            "search" if self.search.is_none() => {
                self.search = base.join(&link.address).ok().map(Search::Told);
            }
            _ => {}
        }
    }

    /// The names of those who made its books.
    pub fn authors(&self) -> Vec<String> {
        let entries = self.entries.iter();
        shelf::once_each(entries.flat_map(|entry| entry.authors.iter().cloned()))
    }
}

impl Entry {
    fn learn(&mut self, link: Link, base: &Url) {
        if link.relation == STREAM {
            let count = link.count.filter(|count| (1..=MOST_PAGES).contains(count));
            self.stream = count.map(|count| Stream {
                pages: Template {
                    base: base.clone(),
                    text: link.address,
                },
                count,
                last_read: link.last_read,
            });
            return;
        }
        let Ok(url) = base.join(&link.address) else {
            return;
        };
        match link.relation.as_str() {
            IMAGE => self.cover = Some(url),
            THUMBNAIL => {
                self.cover.get_or_insert(url);
            }
            ACQUISITION | OPEN_ACCESS if link.is_book(&url) => self.file = Some(url),
            _ if self.feed.is_none() && link.is_feed() => self.feed = Some(url),
            _ => {}
        }
    }
}

/// The address to search at, from the document that tells how.
pub fn search(xml: &[u8], base: &Url) -> Option<Template> {
    let mut reader = quick_xml::Reader::from_reader(xml);
    loop {
        match reader.read_event().ok()? {
            Event::Start(tag) | Event::Empty(tag) if tag.local_name().as_ref() == "Url" => {
                let is_feed = attribute(&tag, "type").is_some_and(|kind| kind.starts_with(FEED));
                if is_feed && let Some(text) = attribute(&tag, "template") {
                    return Some(Template {
                        base: base.clone(),
                        text,
                    });
                }
            }
            Event::Eof => return None,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn a_feed_has_books_and_other_feeds() -> TestResult {
        let base = Url::parse("https://comics.home/opds/blake?page=1")?;
        let xml = br#"<?xml version="1.0"?>
            <feed xmlns="http://www.w3.org/2005/Atom" xmlns:p5="http://vaemendis.net/opds-pse/ns">
              <title>Blake &amp; Mortimer</title>
              <link rel="next" type="application/atom+xml" href="?page=2"/>
              <link rel="search" type="application/opensearchdescription+xml" href="/search"/>
              <entry><id>more</id><title type="html">The <b>others</b></title>
                <link type="application/atom+xml;profile=opds-catalog" rel="subsection" href="/opds/more"/>
              </entry>
              <entry><id>1</id><title>Volume 1</title><author><uri>/edgar</uri><name>Edgar</name></author>
                <link rel="http://opds-spec.org/image/thumbnail" href="/small"/>
                <link rel="http://opds-spec.org/image" href="/cover?a=1&amp;b=2"/>
                <link rel="http://opds-spec.org/acquisition" type="application/x-cbz" href="1.cbz"/>
                <link rel="http://vaemendis.net/opds-pse/stream" type="image/jpeg"
                  href="/pages/{pageNumber}?width={maxWidth}" p5:count="62" p5:lastRead="3"/>
              </entry>
              <entry><id>2</id><title>A novel</title>
                <link rel="http://opds-spec.org/acquisition" type="application/epub+zip" href="2"/>
                <link type="application/atom+xml;type=entry;profile=opds-catalog" href="/opds/2"/>
              </entry>
            </feed>"#;
        let feed = Feed::read(xml, &base).ok_or("not a feed")?;
        assert_eq!(feed.title, "Blake & Mortimer");
        assert_eq!(feed.next, Some(base.join("?page=2")?));
        assert_eq!(feed.search, Some(Search::Told(base.join("/search")?)));
        let [more, volume] = feed.entries.as_slice() else {
            return Err("other entries".into());
        };
        assert_eq!(more.title, "The others");
        assert_eq!(more.feed, Some(base.join("/opds/more")?));
        assert!(volume.is_book() && !more.is_book());
        assert_eq!(volume.authors, ["Edgar"]);
        assert_eq!(volume.cover, Some(base.join("/cover?a=1&b=2")?));
        assert_eq!(volume.file, Some(base.join("/opds/1.cbz")?));
        let stream = volume.stream.as_ref().ok_or("no stream")?;
        assert_eq!((stream.count, stream.last_read), (62, Some(3)));
        let page = stream.pages.fill(|name| match name {
            "pageNumber" => "4".to_owned(),
            _ => String::new(),
        });
        assert_eq!(page, Some(base.join("/pages/4?width=")?));
        Ok(())
    }

    #[test]
    fn a_feed_cannot_ask_for_all_the_memory() -> TestResult {
        let base = Url::parse("http://comics.home")?;
        let book = r#"<feed><entry><link rel="http://vaemendis.net/opds-pse/stream"
            href="/{pageNumber}" count="100000000000000"/></entry></feed>"#;
        let feed = Feed::read(book.as_bytes(), &base).ok_or("not a feed")?;
        assert_eq!(feed.entries, []);
        let deep = format!("<feed>{}", "<a>".repeat(1000));
        assert_eq!(Feed::read(deep.as_bytes(), &base), None);
        Ok(())
    }

    #[test]
    fn a_page_of_the_web_is_not_a_feed() -> TestResult {
        let base = Url::parse("http://comics.home")?;
        for page in [
            "<html><title>Hello</title></html>",
            "{}",
            "",
            "<feed><title>",
        ] {
            assert_eq!(Feed::read(page.as_bytes(), &base), None);
        }
        Ok(())
    }
}
