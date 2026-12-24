//! Reads from real servers, which `start.py` starts:
//!
//! ```sh
//! tests/servers/start.py DIRECTORY
//! HEARTH_READER_SERVERS="localhost:25600 localhost:5000" cargo test --test servers -- --ignored
//! ```

use std::env;

use hearth_reader::naming::Kind;
use hearth_reader::picture;
use hearth_reader::room::Room;
use hearth_reader::server::{self, Error};
use hearth_reader::shelf::{Cover, Flow, Progress, Shelf};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const PASSWORD: &str = "potion12";

/// Reads everything that a reader does, from the first screen to the last page.
fn read(shelf: &dyn Shelf) -> TestResult {
    let libraries = shelf.libraries()?;
    let manga = libraries.iter().find(|library| library.name == "Mangas");
    let manga = Some(manga.ok_or("no library of manga")?.id.as_str());
    assert_eq!(shelf.latest(None)?.series.len(), 3);
    assert_eq!(shelf.all(None, 0)?.series.len(), 3);

    let all = shelf.all(manga, 0)?;
    assert!(!all.more);
    let titles: Vec<&str> = all.series.iter().map(|it| it.title.as_str()).collect();
    assert_eq!(titles, ["Harbour"]);
    assert_eq!(shelf.latest(manga)?.series.len(), 1);
    assert_eq!(shelf.search("harb")?.len(), 1);
    let series = &all.series[0].key.id;
    assert!(!shelf.cover(&Cover::Series(series.clone()))?.is_empty());

    let details = shelf.details(series)?;
    for book in &details.books {
        shelf.mark(&book.key.id, Progress::default())?;
    }
    assert_eq!(details.authors, ["Ada Writer"]);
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

#[test]
#[ignore = "needs servers"]
fn a_reader_reads_from_each_server() -> TestResult {
    for address in env::var("HEARTH_READER_SERVERS")?.split_whitespace() {
        let found = server::find(address)?;
        println!("{found:?}");
        let reader = match found.kind {
            server::Kind::Komga => "reader@example.org",
            server::Kind::Kavita => "reader",
        };
        let refused = server::sign_in(&found, reader, "wrong");
        assert!(
            matches!(refused, Err(Error::Refused)),
            "{:?}",
            refused.err()
        );
        let account = server::sign_in(&found, reader, PASSWORD)?;
        read(&*server::open(&account, 0))?;
    }
    Ok(())
}

#[test]
fn an_address_without_a_server_says_so() {
    // Nothing listens to this port.
    let found = server::find("http://127.0.0.1:9");
    assert!(matches!(found, Err(Error::Unreachable(_))), "{found:?}");
}
