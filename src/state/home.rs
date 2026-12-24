//! The home screen: what the shelves brought, by rows, and where the focus is.

use std::collections::HashMap;

use super::HomeRows;
use crate::server;
use crate::shelf::{self, Book, Library, Part, ShelfId};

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
    /// The last series of a library, or all those of the drives.
    Latest(Option<Library>, Part),
    /// Something for the reader to do, in place of what is not there.
    Notice(Notice),
}

impl Row {
    pub fn len(&self) -> usize {
        match self {
            Self::Started(books) => books.len(),
            // When there are more, the last card opens them all.
            Self::Latest(_, part) => part.series.len() + usize::from(part.more),
            Self::Notice(_) => 1,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn is_like(&self, other: &Self) -> bool {
        match (self, other) {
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

#[derive(Debug, Default)]
pub struct Home {
    /// What each shelf brought.
    pub(super) brought: HashMap<ShelfId, HomeRows>,
    pub(super) trouble: Option<Notice>,
    /// The shelves that have not answered yet.
    pub(super) awaited: Vec<ShelfId>,
    pub rows: Vec<Row>,
    /// `None` while the top has the focus.
    pub row: Option<usize>,
    pub top: usize,
    /// Where the focus is in each row, or comes back to.
    pub columns: Vec<usize>,
}

impl Home {
    /// Makes the rows of the home screen, and leaves the focus on the same one.
    pub(super) fn arrange(&mut self, shelves: &[ShelfId]) {
        let of = |shelf: &ShelfId| self.brought.get(shelf);
        let mut started: Vec<Book> = shelves
            .iter()
            .filter_map(of)
            .flat_map(|rows| rows.started.clone())
            .collect();
        // Those that were never opened stay after the others, in their order.
        started.sort_by_key(|book| std::cmp::Reverse(book.progress.at));
        let mut rows = vec![Row::Started(started)];
        // What was just plugged in comes first.
        for shelf in shelves.iter().rev() {
            let latest = of(shelf).into_iter().flat_map(|rows| rows.latest.clone());
            rows.extend(
                latest
                    .filter(|(_, part)| !part.series.is_empty())
                    .map(|(library, part)| Row::Latest(library, part)),
            );
        }
        rows.retain(|row| !row.is_empty());
        if let Some(trouble) = self.trouble {
            rows.push(Row::Notice(trouble));
        } else if rows.is_empty() && self.awaited.is_empty() {
            rows.push(Row::Notice(Notice::Link));
        }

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
    }
}

pub(super) fn notice(error: &shelf::Error) -> Notice {
    match error {
        shelf::Error::Server(server::Error::Unreachable(_)) => Notice::Unreachable,
        shelf::Error::Server(server::Error::Refused) => Notice::SignInAgain,
        _ => Notice::Failed,
    }
}
