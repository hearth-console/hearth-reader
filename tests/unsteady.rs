//! What becomes of the reader when a server moves, fails or lies. The servers
//! here only answer what a test tells them to.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::Duration;

use hearth_reader::drive::Drives;
use hearth_reader::marks::Marks;
use hearth_reader::notes::Notes;
use hearth_reader::server::{self, Account};
use hearth_reader::shelf::{Key, Progress};
use hearth_reader::shelves::Shelves;
use hearth_reader::state::DRIVES;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// What a server was asked: its first line, and then its headers.
type Asked = Vec<String>;

/// A status, a header and a body.
type Answer = (u16, String, String);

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

/// Starts a server that lasts as long as the tests, and tells what it is asked.
fn serve(
    answer: impl Fn(&str) -> Answer + Send + 'static,
) -> io::Result<(SocketAddr, Receiver<Asked>)> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let address = listener.local_addr()?;
    let (asks, asked) = mpsc::channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let Ok(request) = read(&stream) else { continue };
            let first = request.first().cloned().unwrap_or_default();
            let (status, header, body) = answer(&first);
            let _ = asks.send(request);
            let length = body.len();
            let _ = write!(
                stream,
                "HTTP/1.1 {status} Any\r\n{header}\r\nContent-Length: {length}\r\n\
                 Connection: close\r\n\r\n{body}"
            );
        }
    });
    Ok((address, asked))
}

fn plain(status: u16, body: &str) -> Answer {
    (status, "X-Any: any".to_owned(), body.to_owned())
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
        (302, format!("Location: http://{to}{path}"), String::new())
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
    let shelf = server::open(&sign_in(server)?, 1);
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
            state,
            shelves: Arc::new(Shelves::new(drives)),
        })
    }

    /// Runs the application until it has told all that it can.
    fn run(&self, account: &Account, books: &[&str]) -> TestResult {
        let shelf = self.shelves.link(account);
        let (done, ended) = mpsc::channel();
        let owed = Notes::open(self.state.path().join("marks.json"))?;
        let marks = Marks::open(owed, Arc::clone(&self.shelves), Box::new(|| ()), done)?;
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
