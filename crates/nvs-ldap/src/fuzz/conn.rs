//! The door to the reader of a directory server's messages and to the pages of
//! a search, which are private to `crate::conn`. This module is that one's
//! child, so it reads them without a wider visibility.

use std::io::{self, Read};

use super::{Cursor, Incoming, Kind, Paging, SearchRequest, answer_to, next_message};
use crate::error::Error;
use crate::proto::{Entry, Filter, Scope, Window};

/// What an error names.
const OPERATION: &str = "a fuzz check";

/// A connection that hands out its bytes in pieces of at most `chunk` octets,
/// and then is closed.
struct Sent<'a> {
    rest: &'a [u8],
    chunk: usize,
}

impl<'a> Sent<'a> {
    fn over(bytes: &'a [u8], chunk: usize) -> Self {
        Self {
            rest: bytes,
            chunk: chunk.max(1),
        }
    }
}

impl Read for Sent<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let take = self.chunk.min(self.rest.len()).min(out.len());
        let (now, rest) = self.rest.split_at(take);
        out[..take].copy_from_slice(now);
        self.rest = rest;
        Ok(take)
    }
}

/// Every message of `sent`, which arrives in pieces of at most `chunk` octets,
/// and the kind of the error that ends the read. The end of `sent` is a closed
/// connection, so there always is one.
#[must_use]
pub fn messages(sent: &[u8], chunk: usize) -> (Vec<Incoming>, Kind) {
    let mut wire = Sent::over(sent, chunk);
    let mut inbox = Vec::new();
    let mut read = Vec::new();
    loop {
        match next_message(&mut wire, &mut inbox, OPERATION) {
            Ok(message) => read.push(message),
            Err(error) => return (read, error.kind()),
        }
    }
}

/// How a search asks for its answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchKind {
    /// Page after page, with the paged results control.
    Paged,
    /// Once, with the virtual list view control.
    Window,
    /// Answer after answer, with the DirSync control.
    Sync,
}

/// What a search read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// The entries of every page that was read to its end.
    pub entries: Vec<Entry>,
    /// The continuation references.
    pub references: Vec<String>,
    /// The cookie a later sync starts from.
    pub cookie: Vec<u8>,
    /// The count a window's answer carries.
    pub total: Option<u32>,
    /// How many pages the server ended.
    pub pages: u32,
    /// The kind of the error that stopped the search, or `None` for a search
    /// that read its last page.
    pub stopped: Option<Kind>,
}

/// What a search of `kind` reads from `sent`, which arrives in pieces of at
/// most `chunk` octets. The search's first request has the ID 1, and each page
/// after it has the next ID. A ranged attribute stays as the server sent it.
#[must_use]
pub fn search(sent: &[u8], chunk: usize, kind: SearchKind) -> Found {
    let every = Filter::Present("objectClass".to_owned());
    let request = SearchRequest {
        base: "DC=example,DC=test",
        scope: Scope::Subtree,
        filter: &every,
        attributes: &[],
        page_size: 100,
        size_limit: 0,
        time_limit: 0,
        sort: None,
        window: (kind == SearchKind::Window).then_some(Window {
            offset: 0,
            count: 100,
        }),
        show_deleted: false,
    };
    let mut cursor = match kind {
        SearchKind::Sync => Cursor::changes(&request, &[]),
        SearchKind::Paged | SearchKind::Window => Cursor::new(&request),
    };
    let mut wire = Sent::over(sent, chunk);
    let mut inbox = Vec::new();
    let mut entries = Vec::new();
    let mut stopped = None;
    let mut id = 1;
    while cursor.state != Paging::Done {
        match page(&mut cursor, &mut wire, &mut inbox, id) {
            Ok(next) => cursor.state = next,
            Err(error) => {
                cursor.page.clear();
                stopped = Some(error.kind());
                break;
            }
        }
        entries.extend(cursor.page.drain(..));
        id += 1;
    }
    Found {
        entries,
        cookie: cursor.cookie().to_vec(),
        total: cursor.total(),
        pages: cursor.pages(),
        references: cursor.references,
        stopped,
    }
}

/// Reads the answer to request `id` whole, and gives where the search goes next.
fn page(
    cursor: &mut Cursor,
    wire: &mut Sent<'_>,
    inbox: &mut Vec<u8>,
    id: i32,
) -> Result<Paging, Error> {
    loop {
        if let Some(next) = cursor.take(answer_to(wire, inbox, id, OPERATION)?)? {
            return Ok(next);
        }
    }
}
