//! What becomes of the reader when a server moves, fails or lies. The servers
//! here only answer what a test tells them to.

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
use hearth_reader::copies::{Copy, Store};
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

fn plain(status: u16, body: &str) -> Answer {
    (status, "X-Any: any".to_owned(), body.into())
}

/// A Komga that lets anyone in.
fn komga(first: &str) -> Answer {
    if first.starts_with("get /api/v1/claim") {
        plain(200, r#"{"isClaimed":true}"#)
    } else if first.starts_with("post /api/v2/users/me/api-keys") {
        plain(200, r#"{"key":"the key"}"#)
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
        let state = tempfile::tempdir()?;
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
            plain(500, "")
        } else {
            komga(first)
        }
    })?;
    let (reader, owing) = (sign_in(server)?, Owing::new()?);
    owing.run(&reader, &["a", "b"])?;
    assert!(marked(&asked).iter().any(|book| book == "b"));
    owing.run(&reader, &[])?;
    assert_eq!(marked(&asked), ["a"]);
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
            "metadata": { "title": "Blake", "summary": "", "readingDirection": "" },
            "booksMetadata": { "authors": [], "summary": "" },
        }),
        "/api/v1/books/list" => json!({ "content": [book(1), book(2)], "last": true }),
        path if path.ends_with("/pages") => {
            let page = json!({ "width": 100, "height": 150 });
            json!([page, page, page])
        }
        path if path.contains("/pages/") || path.ends_with("/thumbnail") => {
            return plain(200, path);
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
    told.recv_timeout(within)?;
    assert_eq!(copies.states()[&book], Copy::Whole);
    // What was there already was not asked for again.
    let again = asked.try_iter().any(|asked| asked[0].contains("/pages/1 "));
    assert!(!again);

    is_away.store(true, Ordering::Relaxed);
    copies.mark(&book.id, PLACE)?;
    let here = shelf.details("blake")?;
    assert_eq!(here.books.len(), 1);
    assert_eq!(here.books[0].progress, PLACE);
    assert_eq!(shelf.pages(&book.id)?.sizes.len(), 3);
    assert_eq!(shelf.page(&book.id, 1)?, b"/api/v1/books/book-1/pages/2");
    let cover = shelf.cover(&Cover::Series("blake".to_owned()))?;
    assert_eq!(cover, b"/api/v1/series/blake/thumbnail");
    assert_eq!(shelf.search("bla")?.len(), 1);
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
                book.write_all(page.as_bytes())?;
            }
            let book = book.finish()?.into_inner();
            (200, "X-Any: any".to_owned(), book)
        }
        _ => plain(404, ""),
    })
}

#[test]
fn a_catalogue_is_read_from_its_files() -> TestResult {
    let (server, asked) = serve_asked(|asked| {
        let is_password = |line: &&String| line.starts_with("authorization");
        let password = asked.iter().find(is_password).map_or("", String::as_str);
        catalogue(&asked[0], password).unwrap_or_else(|_| plain(500, ""))
    })?;
    let account = sign_in(server)?;
    assert_eq!(account.address, format!("http://{server}/opds"));
    assert_eq!(account.kind, server::Kind::Opds);

    let state = tempfile::tempdir()?;
    let places = state.path().join("read.json");
    let shelf = server::open(&account, 1, &places)?;
    let libraries = shelf.libraries()?;
    assert_eq!(libraries[0].name, "All");
    let series = shelf.latest(Some(&libraries[0].id))?.series;
    let details = shelf.details(&series[0].key.id)?;
    let book = &details.books[0].key.id;
    assert_eq!(shelf.pages(book)?.sizes, [None, None]);
    assert_eq!(shelf.page(book, 1)?, b"2.png");
    let downloads = asked.try_iter().filter(|it| it[0].starts_with("get /1 "));
    assert_eq!(downloads.count(), 1);
    assert!(shelf.started()?.is_empty());

    // Where the reader is stays here, for when the application starts again.
    let place = Progress { page: 1, ..PLACE };
    shelf.mark(book, place)?;
    let shelf = server::open(&account, 1, &places)?;
    let started = shelf.started()?;
    assert_eq!((&started[0].key.id, started[0].progress), (book, place));
    assert_eq!(shelf.page(book, 0)?, b"1.png");
    Ok(())
}
