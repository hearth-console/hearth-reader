//! A server, and what is kept of it on this device: the reader does not have to
//! know which of them a page comes from.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::copies::Copies;
use crate::server;
use crate::shelf::{
    Book, Category, Cover, Details, Error, Inside, Pages, Part, Progress, Result, Series, Shelf,
};

/// How long a server that did not answer is not asked for what is here: the
/// reader would wait for nothing each time.
const AWAY_FOR: Duration = Duration::from_secs(30);

pub struct Backed {
    server: Arc<dyn Shelf>,
    copies: Arc<Copies>,
    /// When the server did not answer.
    away: Mutex<Option<Instant>>,
}

impl Backed {
    pub fn new(server: Arc<dyn Shelf>, copies: Arc<Copies>) -> Self {
        Self {
            server,
            copies,
            away: Mutex::default(),
        }
    }

    /// What the server says, or else what is here: something else may answer in its
    /// place, or it may not have it any more.
    fn ask<T>(
        &self,
        ask: impl FnOnce(&dyn Shelf) -> Result<T>,
        here: impl Fn(&Copies) -> Option<T>,
    ) -> Result<T> {
        let away = || self.away.lock().unwrap_or_else(PoisonError::into_inner);
        let is_away = away().is_some_and(|since| since.elapsed() < AWAY_FOR);
        if is_away && let Some(here) = here(&self.copies) {
            return Ok(here);
        }
        match ask(&*self.server) {
            Err(error) => {
                let is_away = matches!(error, Error::Server(server::Error::Unreachable(_)));
                *away() = is_away.then(Instant::now);
                here(&self.copies).ok_or(error)
            }
            answer => {
                *away() = None;
                answer
            }
        }
    }
}

impl Shelf for Backed {
    fn libraries(&self) -> Result<Vec<Category>> {
        self.server.libraries()
    }

    fn genres(&self) -> Result<Vec<Category>> {
        self.server.genres()
    }

    fn started(&self) -> Result<Vec<Book>> {
        self.server.started()
    }

    fn latest(&self, category: Option<&Category>) -> Result<Part> {
        self.server.latest(category)
    }

    fn all(&self, category: Option<&Category>, part: usize) -> Result<Part> {
        self.server.all(category, part)
    }

    fn search(&self, words: &str) -> Result<Vec<Series>> {
        self.server.search(words)
    }

    fn details(&self, series: &str) -> Result<Details> {
        let details = self.ask(
            |server| server.details(series),
            |copies| copies.details(series),
        );
        details.map(|details| self.copies.complete(details))
    }

    fn open(&self, series: &str) -> Result<Inside> {
        let inside = self.ask(
            |server| server.open(series),
            |copies| copies.details(series).map(Inside::Books),
        )?;
        Ok(match inside {
            Inside::Books(details) => Inside::Books(self.copies.complete(details)),
            other => other,
        })
    }

    fn pages(&self, book: &str) -> Result<Pages> {
        match self.copies.pages(book) {
            Some(pages) => Ok(pages),
            None => self.server.pages(book),
        }
    }

    fn page(&self, book: &str, index: usize) -> Result<Vec<u8>> {
        match self.copies.page(book, index) {
            Some(page) => Ok(page),
            None => self.server.page(book, index),
        }
    }

    fn cover(&self, of: &Cover) -> Result<Vec<u8>> {
        match self.copies.cover(of) {
            Some(cover) => Ok(cover),
            None => self.server.cover(of),
        }
    }

    fn mark(&self, book: &str, progress: Progress) -> Result<()> {
        self.server.mark(book, progress)
    }

    fn hold(&self, book: &str) {
        self.server.hold(book);
    }

    fn close(&self, book: &str) {
        self.server.close(book);
    }

    fn retire(&self) {
        self.server.retire();
    }
}
