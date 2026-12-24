//! What becomes of the reader when a server moves, fails or lies. The servers
//! here only answer what a test tells them to.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use hearth_reader::drive::Drives;
use hearth_reader::marks::Marks;
use hearth_reader::notes::Notes;
use hearth_reader::server::{self, Account};
use hearth_reader::shelf::Progress;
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

#[test]
fn a_place_waits_for_the_server_to_hear_it() -> TestResult {
    let state = tempfile::tempdir()?;
    let notes = |name: &str| state.path().join(name);
    let is_down = Arc::new(AtomicBool::new(true));
    let down = Arc::clone(&is_down);
    let (server, asked) = serve(move |first| {
        if first.starts_with("patch") && down.load(Ordering::Relaxed) {
            plain(502, "")
        } else {
            komga(first)
        }
    })?;
    let drives = Drives::new(DRIVES, Notes::open(notes("places.json"))?);
    let shelves = Arc::new(Shelves::new(Arc::new(drives)));
    shelves.link(&sign_in(server)?);
    asked.try_iter().for_each(drop);

    // Runs the application, until it has told all that it can.
    let run = |mark: Option<Progress>| -> TestResult {
        let (done, ended) = mpsc::channel();
        let owed = Notes::open(notes("marks.json"))?;
        let marks = Marks::open(owed, Arc::clone(&shelves), Box::new(|| ()), done)?;
        if let Some(mark) = mark {
            marks.keep(&format!("http://{server} book"), mark)?;
        }
        drop(marks);
        assert!(ended.recv_timeout(Duration::from_secs(20)).is_err());
        Ok(())
    };
    let first_lines = || -> Vec<String> {
        let asked = asked.try_iter();
        asked.filter_map(|asked| asked.into_iter().next()).collect()
    };
    let told = "patch /api/v1/books/book/read-progress http/1.1";
    run(Some(PLACE))?;
    assert!(first_lines().iter().all(|line| line == told));

    is_down.store(false, Ordering::Relaxed);
    run(None)?;
    assert_eq!(first_lines(), [told]);
    run(None)?;
    assert!(first_lines().is_empty());
    Ok(())
}
