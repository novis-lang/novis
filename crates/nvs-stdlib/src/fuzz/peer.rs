//! The other end of a connection, for the doors to the readers of a remote
//! server's replies.

use std::cell::Cell;
use std::io::{Read, Write};
use std::rc::Rc;

/// A connection that hands out its bytes in pieces of at most `chunk` octets,
/// and then is closed. What is written to it is dropped.
pub(crate) struct Peer {
    bytes: Vec<u8>,
    at: usize,
    chunk: usize,
    unread: Rc<Cell<usize>>,
}

impl Peer {
    /// The connection, and the count of its bytes that nothing has read yet.
    pub(crate) fn sending(bytes: &[u8], chunk: usize) -> (Self, Rc<Cell<usize>>) {
        let unread = Rc::new(Cell::new(bytes.len()));
        let peer = Self {
            bytes: bytes.to_vec(),
            at: 0,
            chunk: chunk.max(1),
            unread: Rc::clone(&unread),
        };
        (peer, unread)
    }
}

impl Read for Peer {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let rest = &self.bytes[self.at..];
        let take = self.chunk.min(rest.len()).min(out.len());
        out[..take].copy_from_slice(&rest[..take]);
        self.at += take;
        self.unread.set(self.bytes.len() - self.at);
        Ok(take)
    }
}

impl Write for Peer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
