//! Reads from real servers, which `start.py` starts:
//!
//! ```sh
//! tests/servers/start.py DIRECTORY
//! HEARTH_READER_SERVERS="localhost:25600 localhost:5000" \
//!     cargo test --test servers a_reader_reads_from_each_server -- --ignored
//! ```
//!
//! `a_reader_reads_from_each_catalogue` does the same with
//! `HEARTH_READER_CATALOGUES`.

use std::env;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use hearth_reader::copier::{Copier, Step};
use hearth_reader::copies::Store;
use hearth_reader::drive::Drives;
use hearth_reader::naming::Kind;
use hearth_reader::notes::Notes;
use hearth_reader::picture;
use hearth_reader::room::Room;
use hearth_reader::server::{self, Account, Error};
use hearth_reader::shelf::{Category, CategoryKind, Cover, Details, Flow, Inside, Progress, Shelf};
use hearth_reader::shelves::Shelves;
use hearth_reader::state::DRIVES;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const PASSWORD: &str = "potion12";

/// Reads everything that a reader does, from the first screen to the last page.
fn read(shelf: &dyn Shelf) -> TestResult {
    let libraries = shelf.libraries()?;
    let manga = libraries.iter().find(|library| library.name == "Mangas");
    let manga = Some(manga.ok_or("no library of manga")?);
    assert_eq!(shelf.latest(None)?.series.len(), 3);
    assert_eq!(shelf.all(None, 0)?.series.len(), 3);

    let all = shelf.all(manga, 0)?;
    assert!(!all.more);
    let titles: Vec<&str> = all.series.iter().map(|it| it.title.as_str()).collect();
    assert_eq!(titles, ["Harbour"]);
    assert_eq!(shelf.latest(manga)?.series.len(), 1);
    let genres = shelf.genres()?;
    let names: Vec<&str> = genres.iter().map(|it| it.name.as_str()).collect();
    assert_eq!(names, ["Mystery"]);
    assert_eq!(shelf.latest(genres.first())?.series, all.series);
    assert_eq!(shelf.all(genres.first(), 0)?.series, all.series);
    assert_eq!(shelf.search("harb")?.len(), 1);
    let series = &all.series[0].key.id;
    assert!(!shelf.cover(&Cover::Series(series.clone()))?.is_empty());

    let details = shelf.details(series)?;
    for book in &details.books {
        shelf.mark(&book.key.id, Progress::default())?;
    }
    assert_eq!(details.authors, ["Ada Writer"]);
    assert_eq!(details.genres, ["Mystery"]);
    assert!(details.summary.contains("lighthouse"));
    assert_eq!(details.flow, Some(Flow::RightToLeft));
    let numbers = details
        .books
        .iter()
        .map(|it| (it.name.kind, it.name.number.as_str()));
    let numbers: Vec<_> = numbers.collect();
    let volume = Kind::Volume;
    assert_eq!(
        numbers,
        [(volume, "1"), (volume, "2"), (volume, "3"), (volume, "4")]
    );

    let book = &details.books[0];
    let id = &book.key.id;
    let room = Room::new(0, 1);
    let pages = shelf.pages(id)?;
    assert_eq!(pages.sizes.len(), book.pages);
    assert!(pages.sizes.iter().all(Option::is_some));
    picture::decode(&shelf.page(id, 0)?, &room)?;
    picture::decode(&shelf.page(id, book.pages - 1)?, &room)?;
    assert!(!shelf.cover(&Cover::Book(id.clone()))?.is_empty());

    let at = |shelf: &dyn Shelf| {
        let details = shelf.details(series)?;
        Ok::<_, Box<dyn std::error::Error>>(details.books[0].progress)
    };
    let progress = |page, finished| Progress {
        page,
        finished,
        at: None,
    };
    shelf.mark(id, progress(7, false))?;
    assert_eq!(at(shelf)?.page, 7);
    assert!(at(shelf)?.is_started() && at(shelf)?.at.is_some());
    assert_eq!(shelf.started()?[0].key, book.key);
    shelf.mark(id, progress(book.pages - 1, true))?;
    assert!(at(shelf)?.finished);
    assert_eq!(shelf.started()?[0].key, details.books[1].key);
    shelf.mark(id, Progress::default())?;
    assert_eq!(at(shelf)?.page, 0);
    assert!(!at(shelf)?.finished);
    Ok(())
}

/// Keeps a book on this device, and compares it with that of the server.
fn copy(account: &Account) -> TestResult {
    let state = tempfile::tempdir()?;
    let within = |name: &str| state.path().join(name);
    let drives = Drives::new(DRIVES, Notes::open(within("places.json"))?);
    let store = Store::new(within("books"));
    let shelves = Arc::new(Shelves::new(Arc::new(drives), store, within("read.json")));
    let id = shelves.link(account)?;
    let (server, copies) = shelves.copied().ok_or("no server")?;
    let details = first_series(&*server)?;
    let book = details.books[0].key.clone();
    copies.want(&details, std::slice::from_ref(&book))?;
    let (tells, told) = mpsc::channel();
    let _copier = Copier::start(
        Arc::clone(&shelves),
        Box::new(move |_, step| step == Step::UnderWay || tells.send(()).is_ok()),
    )?;
    told.recv_timeout(Duration::from_secs(60))?;
    assert_eq!(copies.copied().series[0].key, details.series.key);
    let pages = shelves.of(id)?.pages(&book.id)?;
    assert_eq!(pages.sizes.len(), details.books[0].pages);
    for index in 0..pages.sizes.len() {
        let copy = copies.page(&book.id, index).ok_or("no page")?;
        assert_eq!(copy, server.page(&book.id, index)?);
    }
    Ok(())
}

/// The first series with books, below as many others as there are.
fn first_series(shelf: &dyn Shelf) -> Result<Details, Box<dyn std::error::Error>> {
    for library in shelf.libraries()? {
        let mut within = library;
        while let Some(series) = shelf.all(Some(&within), 0)?.series.into_iter().next() {
            match shelf.open(&series.key.id)? {
                Inside::Books(details) if details.books.is_empty() => break,
                Inside::Books(details) => return Ok(details),
                Inside::Series(_) => {
                    within = Category {
                        kind: CategoryKind::Library,
                        id: series.key.id,
                        name: series.title,
                    };
                }
            }
        }
    }
    Err("no series".into())
}

/// Each address is that of a catalogue, with the name and the password if any.
#[test]
#[ignore = "needs servers"]
fn a_reader_reads_from_each_catalogue() -> TestResult {
    for address in env::var("HEARTH_READER_CATALOGUES")?.split_whitespace() {
        let found = server::find(address)?;
        assert_eq!(found.kind, server::Kind::Opds);
        let name = if found.is_open {
            ""
        } else {
            "reader@example.org"
        };
        let account = server::sign_in(&found, name, PASSWORD)?;
        let state = tempfile::tempdir()?;
        let shelf = server::open(&account, 0, &state.path().join("read.json"))?;
        let details = first_series(&*shelf)?;
        let book = &details.books[0];
        println!(
            "{}, {} pages: {}",
            details.series.title, book.pages, book.name.number
        );
        let room = Room::new(0, 1);
        let pages = shelf.pages(&book.key.id)?;
        picture::decode(&shelf.page(&book.key.id, 0)?, &room)?;
        picture::decode(&shelf.page(&book.key.id, pages.sizes.len() - 1)?, &room)?;
        for cover in [
            Cover::Series(details.series.key.id.clone()),
            Cover::Book(book.key.id.clone()),
        ] {
            assert!(!shelf.cover(&cover)?.is_empty());
        }
        let place = Progress {
            page: 1,
            finished: false,
            at: None,
        };
        shelf.mark(&book.key.id, place)?;
        assert_eq!(shelf.started()?[0].progress, place);
        let word = details.series.title.split(' ').next();
        assert!(!shelf.search(word.unwrap_or_default())?.is_empty());
        copy(&account)?;
    }
    Ok(())
}

#[test]
#[ignore = "needs servers"]
fn a_reader_reads_from_each_server() -> TestResult {
    for address in env::var("HEARTH_READER_SERVERS")?.split_whitespace() {
        let found = server::find(address)?;
        println!("{found:?}");
        let reader = match found.kind {
            server::Kind::Komga => "reader@example.org",
            server::Kind::Kavita => "reader",
            server::Kind::Opds => continue,
        };
        let refused = server::sign_in(&found, reader, "wrong");
        assert!(
            matches!(refused, Err(Error::Refused)),
            "{:?}",
            refused.err()
        );
        let account = server::sign_in(&found, reader, PASSWORD)?;
        let state = tempfile::tempdir()?;
        let shelf = server::open(&account, 0, &state.path().join("read.json"))?;
        read(&*shelf)?;
        copy(&account)?;
    }
    Ok(())
}

#[test]
fn an_address_without_a_server_says_so() {
    // Nothing listens to this port.
    let found = server::find("http://127.0.0.1:9");
    assert!(matches!(found, Err(Error::Unreachable(_))), "{found:?}");
}
