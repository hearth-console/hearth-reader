//! The home screen: what the shelves brought, by rows, and where the focus is.

use std::collections::HashMap;

use super::{DRIVES, HomeRows, Request};
use crate::copies::Copied;
use crate::server;
use crate::shelf::{self, Book, Key, Library, Part, Series, ShelfId};

/// The buttons at the top of the home screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Top {
    Search,
    Settings,
    Quit,
}

impl Top {
    pub const ALL: [Self; 3] = [Self::Search, Self::Settings, Self::Quit];
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    Started(Vec<Book>),
    /// A line of the series of the drives, and which of them it starts with.
    Drives(usize, Vec<Series>),
    /// The series of the server that have books on this device.
    Copies(Vec<Series>),
    /// The last series of a library.
    Latest(Library, Part),
    /// Something for the reader to do, in place of what is not there.
    Notice(Notice),
}

impl Row {
    pub fn len(&self) -> usize {
        match self {
            Self::Started(books) => books.len(),
            Self::Drives(_, series) | Self::Copies(series) => series.len(),
            // When there are more, the last card opens them all.
            Self::Latest(_, part) => part.series.len() + usize::from(part.more),
            Self::Notice(_) => 1,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(super) fn is_line(&self) -> bool {
        matches!(self, Self::Drives(..))
    }

    fn is_like(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Drives(a, _), Self::Drives(b, _)) => a == b,
            (Self::Latest(a, _), Self::Latest(b, _)) => a == b,
            _ => std::mem::discriminant(self) == std::mem::discriminant(other),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    /// There is nothing to read: a server can be linked.
    Link,
    /// The server does not answer: it can be tried again.
    Unreachable,
    /// The server does not know the reader any more.
    SignInAgain,
    /// It failed otherwise.
    Failed,
}

#[derive(Debug)]
pub struct Home {
    /// What each shelf brought.
    pub(super) brought: HashMap<ShelfId, HomeRows>,
    pub(super) trouble: Option<Notice>,
    /// What is on this device of the books of the server.
    pub(super) copied: Copied,
    /// The shelves that have not answered yet, and what they were asked last.
    pub(super) awaited: HashMap<ShelfId, Request>,
    /// How many series of the drives are side by side.
    pub(super) across: usize,
    pub rows: Vec<Row>,
    /// `None` while the top has the focus.
    pub row: Option<usize>,
    pub top: usize,
    /// Where the focus is in each row, or comes back to.
    pub columns: Vec<usize>,
}

impl Default for Home {
    fn default() -> Self {
        Self {
            brought: HashMap::new(),
            trouble: None,
            copied: Copied::default(),
            awaited: HashMap::new(),
            across: 1,
            rows: Vec::new(),
            row: None,
            top: 0,
            columns: Vec::new(),
        }
    }
}

impl Home {
    /// Makes the rows of the home screen, and leaves the focus on the same one.
    pub(super) fn arrange(&mut self, shelves: &[ShelfId]) {
        let of = |shelf: &ShelfId| self.brought.get(shelf);
        let mut started: Vec<Book> = shelves
            .iter()
            .flat_map(|shelf| match of(shelf) {
                Some(rows) if self.trouble.is_none() || *shelf == DRIVES => rows.started.clone(),
                // The server does not say: only what is here can be read.
                _ if *shelf != DRIVES => self.copied.started.clone(),
                _ => Vec::new(),
            })
            .collect();
        // Those that were never opened stay after the others, in their order.
        started.sort_by_key(|book| std::cmp::Reverse(book.progress.at));
        let mut rows = vec![Row::Started(started)];
        // What was just plugged in comes first.
        for shelf in shelves.iter().rev() {
            if *shelf != DRIVES {
                rows.push(Row::Copies(self.copied.series.clone()));
            }
            for (library, part) in of(shelf).into_iter().flat_map(|rows| rows.latest.clone()) {
                match library {
                    Some(library) if !part.series.is_empty() => {
                        rows.push(Row::Latest(library, part));
                    }
                    Some(_) => {}
                    None => {
                        let lines = part.series.chunks(self.across).enumerate();
                        rows.extend(
                            lines.map(|(line, them)| Row::Drives(line * self.across, them.into())),
                        );
                    }
                }
            }
        }
        rows.retain(|row| !row.is_empty());
        if let Some(trouble) = self.trouble {
            rows.push(Row::Notice(trouble));
        } else if rows.is_empty() && self.awaited.is_empty() {
            rows.push(Row::Notice(Notice::Link));
        }

        let held = self.held();
        let before = std::mem::replace(&mut self.rows, rows);
        let columns = std::mem::take(&mut self.columns);
        let find = |row: &Row| before.iter().position(|it| it.is_like(row));
        self.columns = self
            .rows
            .iter()
            .map(|row| {
                let column = find(row).and_then(|index| columns.get(index).copied());
                column.unwrap_or_default().min(row.len() - 1)
            })
            .collect();
        let is_first = before.is_empty();
        let last = self.rows.len().checked_sub(1);
        self.row = match self.row.and_then(|row| before.get(row)) {
            Some(row) => {
                let same = self.rows.iter().position(|it| it.is_like(row));
                same.or(last.map(|last| last.min(self.row.unwrap_or_default())))
            }
            None if is_first => last.map(|_| 0),
            None => None,
        };
        if let Some(held) = held {
            self.hold(held);
        }
    }

    /// Which series of the drives has the focus, and its place among them.
    fn held(&self) -> Option<(Key, usize)> {
        let row = self.row?;
        match self.rows.get(row)? {
            Row::Drives(first, series) => {
                let column = *self.columns.get(row)?;
                Some((series.get(column)?.key.clone(), first + column))
            }
            _ => None,
        }
    }

    /// Gives the focus to this series of the drives, or to the one that took its
    /// place.
    fn hold(&mut self, (key, place): (Key, usize)) {
        let series = self.rows.iter().filter_map(|row| match row {
            Row::Drives(_, series) => Some(series),
            _ => None,
        });
        let same = series.flatten().position(|series| series.key == key);
        let place = same.unwrap_or(place);
        let rows = self.rows.iter().enumerate().rev();
        let line = rows
            .filter_map(|(row, it)| match it {
                Row::Drives(first, series) => Some((row, *first, series.len())),
                _ => None,
            })
            .find(|(_, first, _)| *first <= place);
        if let Some((row, first, count)) = line {
            self.row = Some(row);
            self.columns[row] = (place - first).min(count - 1);
        }
    }

    /// Moves the focus to another row. The lines of the drives are a grid: it
    /// goes straight up and down there.
    pub(super) fn go_to(&mut self, row: usize) {
        if let Some(from) = self.row
            && self.rows[from].is_line()
            && self.rows[row].is_line()
        {
            self.columns[row] = self.columns[from].min(self.rows[row].len() - 1);
        }
        self.row = Some(row);
    }
}

pub(super) fn notice(error: &shelf::Error) -> Notice {
    match error {
        shelf::Error::Server(server::Error::Unreachable(_)) => Notice::Unreachable,
        shelf::Error::Server(server::Error::Refused) => Notice::SignInAgain,
        _ => Notice::Failed,
    }
}
