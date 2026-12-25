//! What becomes of the reader when a server moves, fails or lies. The servers
//! here only answer what a test tells them to.

use std::cell::Cell;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use hearth_reader::copier::{Copier, Step};
use hearth_reader::copies::{Copies, Copy, Store};
use hearth_reader::drive::Drives;
use hearth_reader::marks::{Marks, Owed};
use hearth_reader::notes::Notes;
use hearth_reader::server::{self, Account};
use hearth_reader::shelf::{Cover, Key, Progress};
use hearth_reader::shelves::Shelves;
use hearth_reader::state::DRIVES;

use serde_json::json;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// What a server was asked: its first line, and then its headers.
type Asked = Vec<String>;

/// A status, a header and a body.
type Answer = (u16, String, Vec<u8>);

fn read(stream: &TcpStream) -> io::Result<Asked> {
    let mut reader = BufReader::new(stream);
    let mut asked = Vec::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let line = line.trim().to_ascii_lowercase();
        if line.is_empty() {
            break;
        }
        asked.push(line);
    }
    let length = asked
        .iter()
        .find_map(|line| line.strip_prefix("content-length: ")?.parse().ok());
    io::copy(&mut reader.take(length.unwrap_or(0)), &mut io::sink())?;
    Ok(asked)
}

/// The status of a server that does not answer.
const AWAY: u16 = 0;

/// Starts a server that lasts as long as the tests, and tells what it is asked.
fn serve(
    answer: impl Fn(&str) -> Answer + Send + 'static,
) -> io::Result<(SocketAddr, Receiver<Asked>)> {
    serve_asked(move |asked| answer(asked.first().map_or("", String::as_str)))
}

/// The same, from all that it is asked.
fn serve_asked(
    answer: impl Fn(&Asked) -> Answer + Send + 'static,
) -> io::Result<(SocketAddr, Receiver<Asked>)> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = listener.local_addr()?;
    let (asks, asked) = mpsc::channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let Ok(request) = read(&stream) else { continue };
            let (status, header, body) = answer(&request);
            let _ = asks.send(request);
            if status == AWAY {
                continue;
            }
            let length = body.len();
            let _ = write!(
                stream,
                "HTTP/1.1 {status} Any\r\n{header}\r\nContent-Length: {length}\r\n\
                 Connection: close\r\n\r\n"
            );
            let _ = stream.write_all(&body);
        }
    });
    Ok((address, asked))
}

/// What starts as a picture, and holds this.
fn picture(name: &str) -> Vec<u8> {
    format!("GIF89a{name}").into_bytes()
}

fn plain(status: u16, body: &str) -> Answer {
    (status, "X-Any: any".to_owned(), body.into())
}

/// A Komga that lets anyone in.
fn komga(first: &str) -> Answer {
    if first.starts_with("get /api/v1/claim") {
        plain(200, r#"{"isClaimed":true}"#)
    } else if first.starts_with("post /api/v2/users/me/api-keys") {
        plain(200, r#"{"key":"the key"}"#)
    } else if first.starts_with("get /api/v1/libraries") {
        plain(200, "[]")
    } else {
        plain(204, "")
    }
}

/// Whether anyone gave a password or a key.
fn is_told_a_secret(asked: &Receiver<Asked>) -> bool {
    asked
        .try_iter()
        .flatten()
        .any(|line| line.starts_with("authorization") || line.starts_with("x-api-key"))
}

/// Leads to the same path at another address.
fn redirect(to: SocketAddr) -> impl Fn(&str) -> Answer {
    move |first| {
        let path = first.split(' ').nth(1).unwrap_or_default();
        (302, format!("Location: http://{to}{path}"), Vec::new())
    }
}

fn sign_in(address: SocketAddr) -> server::Result<Account> {
    server::sign_in(&server::find(&address.to_string())?, "reader", "password")
}

const PLACE: Progress = Progress {
    page: 41,
    finished: false,
    at: None,
};

#[test]
fn the_password_only_goes_where_the_server_is() -> TestResult {
    let (server, asked) = serve(komga)?;
    let (old, asked_before) = serve(redirect(server))?;
    let account = sign_in(old)?;
    assert_eq!(account.address, format!("http://{server}"));
    assert!(is_told_a_secret(&asked) && !is_told_a_secret(&asked_before));
    Ok(())
}

#[test]
fn a_server_that_leads_elsewhere_does_not_give_the_key_away() -> TestResult {
    let (other, asked) = serve(komga)?;
    let is_moved = Arc::new(AtomicBool::new(false));
    let moved = Arc::clone(&is_moved);
    let elsewhere = redirect(other);
    let (server, _asked) = serve(move |first| {
        if moved.load(Ordering::Relaxed) {
            elsewhere(first)
        } else {
            komga(first)
        }
    })?;
    let shelf = server::open(&sign_in(server)?, 1, Path::new("read.json"))?;
    shelf.mark("book", PLACE)?;
    is_moved.store(true, Ordering::Relaxed);
    assert!(shelf.mark("book", PLACE).is_err());
    assert!(shelf.libraries().is_err());
    assert!(asked.try_recv().is_err());
    Ok(())
}

/// The marks that a reader owes to a server, in a directory of theirs.
struct Owing {
    state: tempfile::TempDir,
    shelves: Arc<Shelves>,
}

impl Owing {
    fn new() -> io::Result<Self> {
        Self::on(tempfile::tempdir()?)
    }

    /// As when the application starts, with what it left there.
    fn on(state: tempfile::TempDir) -> io::Result<Self> {
        let places = Notes::open(state.path().join("places.json"))?;
        let drives = Arc::new(Drives::new(DRIVES, places));
        Ok(Self {
            shelves: Arc::new(Shelves::new(
                drives,
                Store::new(state.path().join("books")),
                state.path().join("read.json"),
            )),
            state,
        })
    }

    /// Runs the application until it has told all that it can.
    fn run(&self, account: &Account, books: &[&str]) -> TestResult {
        let shelf = self.shelves.link(account)?;
        let (done, ended) = mpsc::channel();
        let owed = Owed::new(Notes::open(self.state.path().join("marks.json"))?);
        let marks = Marks::open(
            Arc::new(owed),
            Arc::clone(&self.shelves),
            Box::new(|| ()),
            done,
        )?;
        for book in books {
            let key = Key {
                shelf,
                id: (*book).to_owned(),
            };
            let name = self.shelves.lasting_name(&key).ok_or("no server")?;
            marks.keep(&name, PLACE)?;
        }
        drop(marks);
        let end = ended.recv_timeout(Duration::from_secs(20));
        assert_eq!(end, Err(RecvTimeoutError::Disconnected));
        Ok(())
    }
}

/// The books whose marks a server was told, in their order.
fn marked(asked: &Receiver<Asked>) -> Vec<String> {
    let first = asked
        .try_iter()
        .filter_map(|asked| asked.into_iter().next());
    let book = |line: String| {
        let path = line.strip_prefix("patch /api/v1/books/")?;
        Some(path.split('/').next()?.to_owned())
    };
    first.filter_map(book).collect()
}

#[test]
fn a_place_waits_for_the_server_to_hear_it() -> TestResult {
    let is_down = Arc::new(AtomicBool::new(true));
    let down = Arc::clone(&is_down);
    let (server, asked) = serve(move |first| {
        if first.starts_with("patch") && down.load(Ordering::Relaxed) {
            plain(502, "")
        } else {
            komga(first)
        }
    })?;
    let (reader, owing) = (sign_in(server)?, Owing::new()?);
    owing.run(&reader, &["book"])?;
    assert!(marked(&asked).iter().any(|book| book == "book"));

    // It is not told as the place of someone else.
    let someone = server::sign_in(&server::find(&server.to_string())?, "someone", "password")?;
    is_down.store(false, Ordering::Relaxed);
    owing.run(&someone, &[])?;
    assert!(marked(&asked).is_empty());

    owing.run(&reader, &[])?;
    assert_eq!(marked(&asked), ["book"]);
    owing.run(&reader, &[])?;
    assert!(marked(&asked).is_empty());
    Ok(())
}

#[test]
fn a_book_that_the_server_refuses_does_not_hold_the_others() -> TestResult {
    let (server, asked) = serve(|first| {
        if first.starts_with("patch /api/v1/books/a/") {
            plain(403, "")
        } else if first.starts_with("patch /api/v1/books/b/") {
            plain(500, "")
        } else {
            komga(first)
        }
    })?;
    let (reader, owing) = (sign_in(server)?, Owing::new()?);
    owing.run(&reader, &["a", "b", "c"])?;
    assert!(marked(&asked).iter().any(|book| book == "c"));
    owing.run(&reader, &[])?;
    assert_eq!(marked(&asked), ["a", "b"]);
    Ok(())
}

/// The only series of a Komga, of two books of three pages.
fn blake(first: &str) -> Answer {
    let book = |number: u8| {
        json!({
            "id": format!("book-{number}"),
            "seriesId": "blake",
            "seriesTitle": "Blake",
            "media": { "status": "READY", "mediaProfile": "DIVINA", "pagesCount": 3 },
            "metadata": { "title": format!("Blake T{number}"), "number": number.to_string() },
            "readProgress": null,
        })
    };
    let path = first.split(' ').nth(1).unwrap_or_default();
    let path = path.split('?').next().unwrap_or_default();
    let body = match path {
        "/api/v1/series/blake" => json!({
            "id": "blake",
            "booksCount": 2,
            "booksReadCount": 0,
            "metadata": { "title": "Blake", "summary": "", "readingDirection": "", "genres": [] },
            "booksMetadata": { "authors": [], "summary": "" },
        }),
        "/api/v1/books/list" => json!({ "content": [book(1), book(2)], "last": true }),
        path if path.ends_with("/pages") => {
            let page = json!({ "width": 100, "height": 150 });
            json!([page, page, page])
        }
        path if path.contains("/pages/") || path.ends_with("/thumbnail") => {
            return (200, "X-Any: any".to_owned(), picture(path));
        }
        _ => return komga(first),
    };
    plain(200, &body.to_string())
}

#[test]
fn a_copied_book_is_read_without_its_server() -> TestResult {
    let is_away = Arc::new(AtomicBool::new(false));
    // Until then, the server goes away in the middle of a book.
    let is_steady = Arc::new(AtomicBool::new(false));
    let (away, steady) = (Arc::clone(&is_away), Arc::clone(&is_steady));
    let (server, asked) = serve(move |first| {
        let is_cut = first.contains("/book-1/pages/2") && !steady.load(Ordering::Relaxed);
        if is_cut || away.load(Ordering::Relaxed) {
            plain(AWAY, "")
        } else {
            blake(first)
        }
    })?;
    let owing = Owing::new()?;
    let shelves = &owing.shelves;
    let id = shelves.link(&sign_in(server)?)?;
    let (shelf, copies) = (shelves.of(id)?, shelves.copies(id).ok_or("no copies")?);
    let details = shelf.details("blake")?;
    let book = details.books[0].key.clone();
    copies.want(&details, std::slice::from_ref(&book))?;
    assert_eq!(copies.states()[&book], Copy::Waiting);

    let (tells, told) = mpsc::channel();
    let copier = Copier::start(
        Arc::clone(shelves),
        Box::new(move |_, step| step == Step::UnderWay || tells.send(()).is_ok()),
    )?;
    let within = Duration::from_secs(10);
    let is_cut = |asked: Asked| asked[0].contains("/book-1/pages/2");
    while !is_cut(asked.recv_timeout(within)?) {}
    is_steady.store(true, Ordering::Relaxed);
    copier.wake();
    while copies.states()[&book] != Copy::Whole {
        told.recv_timeout(within)?;
    }
    // What was there already was not asked for again.
    let again = asked.try_iter().any(|asked| asked[0].contains("/pages/1 "));
    assert!(!again);

    is_away.store(true, Ordering::Relaxed);
    copies.mark(&book.id, PLACE)?;
    let here = shelf.details("blake")?;
    assert_eq!(here.books.len(), 1);
    assert_eq!(here.books[0].progress, PLACE);
    assert_eq!(shelf.pages(&book.id)?.sizes.len(), 3);
    assert_eq!(
        shelf.page(&book.id, 1)?,
        picture("/api/v1/books/book-1/pages/2")
    );
    let cover = shelf.cover(&Cover::Series("blake".to_owned()))?;
    assert_eq!(cover, picture("/api/v1/series/blake/thumbnail"));
    let (found, failure) = shelves.search("bla");
    assert!(found.len() == 1 && failure.is_some());
    assert!(shelf.page("book-2", 0).is_err());

    copies.drop_books("blake", &[book])?;
    assert!(shelf.details("blake").is_err());
    let own = fs::read_dir(owing.state.path().join("books"))?.next();
    let left = fs::read_dir(own.ok_or("no copies")??.path())?;
    let left: io::Result<Vec<_>> = left.map(|entry| Ok(entry?.file_name())).collect();
    assert_eq!(left?, ["series.json"]);
    Ok(())
}

/// A catalogue whose books are only there as files, behind a password.
fn catalogue(first: &str, password: &str) -> Result<Answer, Box<dyn std::error::Error>> {
    let path = first.split(' ').nth(1).unwrap_or_default();
    if password != "authorization: basic cmvhzgvyonbhc3n3b3jk" {
        let asks = "WWW-Authenticate: Basic realm=\"comics\"".to_owned();
        return Ok((401, asks, Vec::new()));
    }
    Ok(match path {
        "/opds" => plain(
            200,
            r#"<feed><title>Home</title><entry><id>all</id><title>All</title>
               <link type="application/atom+xml" href="/opds/all"/></entry></feed>"#,
        ),
        "/opds/all" => plain(
            200,
            r#"<feed><title>All</title><entry><id>1</id><title>Blake</title>
               <link rel="http://opds-spec.org/acquisition" type="application/x-cbz" href="/1"/>
               </entry></feed>"#,
        ),
        "/1" => {
            let mut book = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
            for page in ["1.png", "2.png"] {
                book.start_file(page, zip::write::SimpleFileOptions::default())?;
                book.write_all(&picture(page))?;
            }
            let book = book.finish()?.into_inner();
            (200, "X-Any: any".to_owned(), book)
        }
        _ => plain(404, ""),
    })
}

#[test]
fn a_catalogue_is_read_from_its_files() -> TestResult {
    let (server, asked) = serve_asked(closed_catalogue)?;
    let account = sign_in(server)?;
    assert_eq!(account.address, format!("http://{server}/opds"));
    assert_eq!(account.kind, server::Kind::Opds);

    let state = tempfile::tempdir()?;
    let places = state.path().join("read.json");
    let shelf = server::open(&account, 1, &places)?;
    let libraries = shelf.libraries()?;
    assert_eq!(libraries[0].name, "All");
    let series = shelf.latest(Some(&libraries[0]))?.series;
    let details = shelf.details(&series[0].key.id)?;
    let book = &details.books[0].key.id;
    assert!(shelf.pages(book).is_err());
    shelf.hold(book);
    assert_eq!(shelf.pages(book)?.sizes, [None, None]);
    // The file is there now.
    for _ in asked.try_iter() {}
    assert_eq!(shelf.page(book, 1)?, picture("2.png"));
    assert!(asked.try_recv().is_err());
    assert!(shelf.started()?.is_empty());

    // Where the reader is stays here, for when the application starts again.
    let place = Progress { page: 1, ..PLACE };
    shelf.mark(book, place)?;
    let shelf = server::open(&account, 1, &places)?;
    let started = shelf.started()?;
    assert_eq!((&started[0].key.id, started[0].progress), (book, place));
    assert_eq!(started[0].pages, 2);
    shelf.hold(book);
    assert_eq!(shelf.page(book, 0)?, picture("1.png"));

    // Nothing is fetched for a reader who has signed out.
    for _ in asked.try_iter() {}
    shelf.retire();
    shelf.hold(book);
    assert!(shelf.pages(book).is_err());
    assert!(asked.try_recv().is_err());
    Ok(())
}

/// The catalogue behind its password, from all that it is asked.
fn closed_catalogue(asked: &Asked) -> Answer {
    let is_password = |line: &&String| line.starts_with("authorization");
    let password = asked.iter().find(is_password).map_or("", String::as_str);
    catalogue(&asked[0], password).unwrap_or_else(|_| plain(500, ""))
}

#[test]
fn the_password_of_a_catalogue_only_goes_where_it_is() -> TestResult {
    let (server, _asked) = serve_asked(closed_catalogue)?;
    let (old, asked_before) = serve(redirect(server))?;
    let account = sign_in(old)?;
    assert_eq!(account.address, format!("http://{server}/opds"));
    assert!(!is_told_a_secret(&asked_before));
    Ok(())
}

/// Copies until nothing is left to tell for a while, or `is_done`.
fn copy_until(
    shelves: &Arc<Shelves>,
    copies: &Copies,
    is_done: impl Fn(&Copies) -> bool,
) -> TestResult {
    let (tells, told) = mpsc::channel();
    let _copier = Copier::start(
        Arc::clone(shelves),
        Box::new(move |_, _| tells.send(()).is_ok()),
    )?;
    while !is_done(copies) {
        told.recv_timeout(Duration::from_secs(10))?;
    }
    Ok(())
}

#[test]
fn a_book_without_a_cover_is_copied_from_a_catalogue() -> TestResult {
    let (server, _asked) = serve_asked(closed_catalogue)?;
    let owing = Owing::new()?;
    let id = owing.shelves.link(&sign_in(server)?)?;
    let (shelf, copies) = (owing.shelves.of(id)?, owing.shelves.copies(id));
    let copies = copies.ok_or("no copies")?;
    let library = shelf.libraries()?.remove(0);
    let series = shelf.latest(Some(&library))?.series.remove(0);
    let details = shelf.details(&series.key.id)?;
    let book = details.books[0].key.clone();
    copies.want(&details, std::slice::from_ref(&book))?;
    copy_until(&owing.shelves, &copies, |it| {
        it.states()[&book] == Copy::Whole
    })
}

#[test]
fn what_answers_in_place_of_the_server_is_not_believed() -> TestResult {
    let portals: [Answer; 2] = [
        plain(404, "not here"),
        (200, "Content-Type: text/html".to_owned(), b"<html>".into()),
    ];
    for portal in portals {
        let is_portal = Arc::new(AtomicBool::new(false));
        let is_there = Arc::clone(&is_portal);
        let (server, asked) = serve(move |first| {
            if is_there.load(Ordering::Relaxed) {
                portal.clone()
            } else {
                blake(first)
            }
        })?;
        let owing = Owing::new()?;
        let account = sign_in(server)?;
        let id = owing.shelves.link(&account)?;
        let (shelf, copies) = (owing.shelves.of(id)?, owing.shelves.copies(id));
        let copies = copies.ok_or("no copies")?;
        let details = shelf.details("blake")?;
        let book = details.books[0].key.clone();

        is_portal.store(true, Ordering::Relaxed);
        for _ in asked.try_iter() {}
        copies.want(&details, std::slice::from_ref(&book))?;
        let has_asked = Cell::new(false);
        copy_until(&owing.shelves, &copies, |it| {
            has_asked.set(has_asked.get() || asked.try_iter().count() > 0);
            has_asked.get() && !matches!(it.states()[&book], Copy::Part(..))
        })?;
        assert_eq!(copies.states()[&book], Copy::Waiting);
        owing.run(&account, &["book-1"])?;
        for _ in asked.try_iter() {}

        // Both are done once the server itself is back.
        is_portal.store(false, Ordering::Relaxed);
        owing.run(&account, &[])?;
        assert_eq!(marked(&asked), ["book-1"]);
    }
    Ok(())
}

#[test]
fn a_copy_goes_on_after_a_portal() -> TestResult {
    let is_portal = Arc::new(AtomicBool::new(false));
    let portal = Arc::clone(&is_portal);
    let (server, _asked) = serve(move |first| {
        if first.contains("/pages/2") {
            portal.store(true, Ordering::Relaxed);
        }
        if portal.load(Ordering::Relaxed) {
            return (200, "Content-Type: text/html".to_owned(), b"<html>".into());
        }
        blake(first)
    })?;
    let owing = Owing::new()?;
    let id = owing.shelves.link(&sign_in(server)?)?;
    let (shelf, copies) = (owing.shelves.of(id)?, owing.shelves.copies(id));
    let copies = copies.ok_or("no copies")?;
    let details = shelf.details("blake")?;
    let book = details.books[0].key.clone();
    copies.want(&details, std::slice::from_ref(&book))?;
    copy_until(&owing.shelves, &copies, |it| {
        is_portal.load(Ordering::Relaxed) && !matches!(it.states()[&book], Copy::Part(..))
    })?;
    assert_eq!(copies.states()[&book], Copy::Waiting);
    Ok(())
}

/// The first and the last byte that are asked for.
fn bounds(asked: &Asked) -> Option<(usize, usize)> {
    let mut lines = asked.iter();
    let (start, end) = lines
        .find_map(|it| it.strip_prefix("range: bytes="))?
        .split_once('-')?;
    Some((start.parse().ok()?, end.parse().ok()?))
}

/// These bytes of a file, as far as it goes, after the line of its version.
fn part(file: &[u8], start: usize, end: usize, tag: &str) -> Answer {
    let end = (end + 1).min(file.len());
    let header = format!(
        "{tag}Content-Range: bytes {start}-{}/{}",
        end - 1,
        file.len()
    );
    (206, header, file[start..end].to_vec())
}

#[test]
fn a_file_that_is_replaced_is_copied_from_its_start() -> TestResult {
    copy_while_replaced(false, ["ETag: \"old\"\r\n", "ETag: \"new\"\r\n"])?;
    copy_while_replaced(true, ["ETag: \"old\"\r\n", "ETag: \"new\"\r\n"])?;
    // Only their lengths tell them apart.
    copy_while_replaced(true, [""; 2])
}

/// The copy may end in the meantime, and only go on once the file is another.
fn copy_while_replaced(is_cut: bool, tags: [&'static str; 2]) -> TestResult {
    let long = |name: &str| picture(&name.repeat(3 << 19));
    let book = |names: [&str; 3]| -> io::Result<Vec<u8>> {
        let mut pictures = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (page, name) in names.iter().enumerate() {
            pictures.start_file(format!("{page}.png"), stored)?;
            pictures.write_all(&long(name))?;
        }
        Ok(pictures.finish()?.into_inner())
    };
    let (old, new) = (book(["1", "2", "3"])?, book(["a", "b", "cc"])?);
    let is_replaced = Arc::new(AtomicBool::new(false));
    let is_new = Arc::clone(&is_replaced);
    let (server, _asked) = serve_asked(move |asked| {
        if !asked[0].starts_with("get /1 ") {
            return closed_catalogue(asked);
        }
        let Some((start, end)) = bounds(asked) else {
            return (200, "X-Any: any".to_owned(), new.clone());
        };
        // The server gives less at once than it is asked for.
        let end = end.min(start + (1 << 19) - 1);
        // By then, the first page is there.
        if (2 << 20..3 << 20).contains(&start) && !is_new.swap(true, Ordering::Relaxed) && is_cut {
            return plain(AWAY, "");
        }
        if is_new.load(Ordering::Relaxed) {
            part(&new, start, end, tags[1])
        } else {
            part(&old, start, end, tags[0])
        }
    })?;
    let owing = Owing::new()?;
    let account = sign_in(server)?;
    let id = owing.shelves.link(&account)?;
    let (shelf, copies) = (owing.shelves.of(id)?, owing.shelves.copies(id));
    let copies = copies.ok_or("no copies")?;
    let library = shelf.libraries()?.remove(0);
    let series = shelf.latest(Some(&library))?.series.remove(0);
    let details = shelf.details(&series.key.id)?;
    let book = details.books[0].key.clone();
    copies.want(&details, std::slice::from_ref(&book))?;
    copy_until(&owing.shelves, &copies, |it| {
        is_replaced.load(Ordering::Relaxed) && it.states()[&book] == Copy::Waiting
    })?;
    assert!(copies.has_page(&book.id, 0));
    assert_eq!(copies.page(&book.id, 0), None);
    // It does not wait to go on when it starts again.
    let owing = Owing::on(owing.state)?;
    let id = owing.shelves.link(&account)?;
    let copies = owing.shelves.copies(id).ok_or("no copies")?;
    let book = Key { shelf: id, ..book };
    copy_until(&owing.shelves, &copies, |it| {
        it.states()[&book] == Copy::Whole
    })?;
    for (index, name) in ["a", "b", "cc"].iter().enumerate() {
        assert_eq!(copies.page(&book.id, index), Some(long(name)));
    }
    Ok(())
}

#[test]
fn a_file_is_read_whatever_the_server_says_of_its_version() -> TestResult {
    let pages = |tags: fn(usize) -> String| -> TestResult {
        let count = Cell::new(0);
        let (server, _asked) = serve_asked(move |asked| {
            let (status, header, file) = closed_catalogue(asked);
            count.set(count.get() + 1);
            match bounds(asked) {
                // By a few bytes at once.
                Some((start, _)) if start < file.len() => {
                    part(&file, start, start + 99, &tags(count.get()))
                }
                _ => (status, header, file),
            }
        })?;
        let state = tempfile::tempdir()?;
        let shelf = server::open(&sign_in(server)?, 1, &state.path().join("read.json"))?;
        let library = shelf.libraries()?.remove(0);
        let book = shelf.latest(Some(&library))?.series.remove(0).key.id;
        shelf.hold(&book);
        if shelf.pages(&book).is_err() {
            assert_eq!(shelf.pages(&book)?.sizes.len(), 2);
        }
        assert_eq!(shelf.page(&book, 1)?, picture("2.png"));
        Ok(())
    };
    pages(|_| String::new())?;
    pages(|_| "ETag: \"same\"\r\n".to_owned())?;
    pages(|count| format!("ETag: \"{count}\"\r\n"))
}

#[test]
fn what_answers_in_place_of_a_file_is_not_kept() -> TestResult {
    let is_portal = Arc::new(AtomicBool::new(true));
    let portal = Arc::clone(&is_portal);
    let (server, _asked) = serve_asked(move |asked| {
        if asked[0].starts_with("get /1 ") && portal.load(Ordering::Relaxed) {
            return plain(200, "<html>");
        }
        closed_catalogue(asked)
    })?;
    let state = tempfile::tempdir()?;
    let shelf = server::open(&sign_in(server)?, 1, &state.path().join("read.json"))?;
    let library = shelf.libraries()?.remove(0);
    let book = shelf.latest(Some(&library))?.series.remove(0).key.id;
    shelf.hold(&book);
    assert!(shelf.pages(&book).is_err());
    is_portal.store(false, Ordering::Relaxed);
    assert_eq!(shelf.pages(&book)?.sizes.len(), 2);
    Ok(())
}

#[test]
fn a_file_is_only_fetched_where_it_is_read() -> TestResult {
    let mut pictures = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    let plain_file =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let long = |name: &str| picture(&name.repeat(5 << 19));
    for name in ["1", "2", "3"] {
        pictures.start_file(format!("{name}.png"), plain_file)?;
        pictures.write_all(&long(name))?;
    }
    let file = pictures.finish()?.into_inner();
    let count = file.len().div_ceil(1 << 20);
    let has_left = AtomicBool::new(false);
    let (server, asked) = serve_asked(move |asked| {
        if !asked[0].starts_with("get /1 ") {
            return closed_catalogue(asked);
        }
        let Some((start, end)) = bounds(asked) else {
            return plain(500, "");
        };
        // Once, before the end.
        if start > 0 && !has_left.swap(true, Ordering::Relaxed) {
            return plain(AWAY, "");
        }
        part(&file, start, end, "")
    })?;
    let state = tempfile::tempdir()?;
    let shelf = server::open(&sign_in(server)?, 1, &state.path().join("read.json"))?;
    let library = shelf.libraries()?.remove(0);
    let book = shelf.latest(Some(&library))?.series.remove(0).key.id;
    shelf.hold(&book);
    assert!(shelf.pages(&book).is_err());
    // The first piece, and twice the last.
    assert_eq!(shelf.pages(&book)?.sizes, [None; 3]);
    let ranges = || {
        let is_range = |it: &Asked| it.iter().any(|line| line.starts_with("range: "));
        asked.try_iter().filter(is_range).count()
    };
    assert_eq!(ranges(), 3);
    assert_eq!(shelf.page(&book, 2)?, long("3"));
    assert!((1..=3).contains(&ranges()));
    assert_eq!(shelf.page(&book, 2)?, long("3"));
    assert_eq!(ranges(), 0);
    assert_eq!(shelf.page(&book, 0)?, long("1"));
    assert_eq!(shelf.page(&book, 1)?, long("2"));
    assert!(ranges() <= count - 3);
    Ok(())
}

#[test]
fn a_book_that_the_server_does_not_give_lets_the_others_pass() -> TestResult {
    let is_portal = Arc::new(AtomicBool::new(false));
    let portal = Arc::clone(&is_portal);
    let (server, _asked) = serve(move |first| {
        if portal.load(Ordering::Relaxed) {
            plain(502, "<html>")
        } else if first.contains("/book-1/pages/2") {
            plain(AWAY, "")
        } else {
            blake(first)
        }
    })?;
    let owing = Owing::new()?;
    // Something else may have left it.
    fs::create_dir(owing.state.path().join("books"))?;
    fs::write(owing.state.path().join("books/.directory"), "")?;
    let account = sign_in(server)?;
    let id = owing.shelves.link(&account)?;
    let (shelf, copies) = (owing.shelves.of(id)?, owing.shelves.copies(id));
    let copies = copies.ok_or("no copies")?;
    let details = shelf.details("blake")?;
    let books: Vec<Key> = details.books.iter().map(|book| book.key.clone()).collect();
    copies.want(&details, &books)?;
    copy_until(&owing.shelves, &copies, |it| {
        it.states()[&books[1]] == Copy::Whole
    })?;
    assert_ne!(copies.states()[&books[0]], Copy::Failed);

    // What answers is not the server.
    is_portal.store(true, Ordering::Relaxed);
    let here = shelf.details("blake")?;
    assert_eq!(here.books.len(), 1);

    // Nothing comes back once the reader has signed out.
    owing.shelves.unlink()?;
    assert!(copies.want(&details, &books).is_err());
    copies.put_page(&books[1].id, 0, &picture("late"))?;
    let left = fs::read_dir(owing.state.path().join("books"))?;
    assert_eq!(left.count(), 0);
    Ok(())
}
