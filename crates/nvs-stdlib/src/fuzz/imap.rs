//! The door to the reader of an IMAP server's responses, which is private to
//! `crate::imap::session`. This module is that one's child, so it reads it
//! without a wider visibility.

use super::{Filter, Session, utf7};
use crate::fuzz::{Peer, verdict};

/// What a refusal names.
const MEMBER: &str = "a fuzz check";

/// The most folders one listing gives.
pub const IMAP_MAX_FOLDERS: usize = super::MAX_FOLDERS;

/// The command a server's bytes are the response to.
#[derive(Clone, Copy, Debug)]
pub enum ImapCommand {
    /// The greeting, and then `CAPABILITY`.
    Open,
    /// The folder list.
    Folders,
    /// The selection of the folder `INBOX`.
    Select,
    /// A search with no filter.
    Search,
    /// The message with this UID, of at most `ceiling` bytes.
    Fetch {
        /// The message's UID.
        uid: u32,
        /// The most bytes the message may have.
        ceiling: u64,
    },
}

/// What a server's bytes gave.
#[derive(Debug, PartialEq, Eq)]
pub enum ImapReply {
    /// The capabilities, in upper case.
    Capabilities(Vec<String>),
    /// The folders, decoded from modified UTF-7.
    Folders(Vec<String>),
    /// The folder's `UIDVALIDITY`.
    Validity(u32),
    /// The UIDs, the smallest first.
    Uids(Vec<u32>),
    /// The message.
    Message(Vec<u8>),
}

/// What `command` gives for a server that sends `sent` in pieces of at most
/// `chunk` octets and then closes the connection. The first command has the
/// tag `N1`, and the body of a message is the second command of a `Fetch`.
///
/// # Errors
///
/// The text of the reader's error.
///
/// # Panics
///
/// On a `FATAL`, which is a bug.
pub fn imap_reply(sent: &[u8], chunk: usize, command: ImapCommand) -> Result<ImapReply, String> {
    let mut session = Session {
        stream: Peer::sending(sent, chunk).0,
        held: Vec::new(),
        next: 1,
        capabilities: Vec::new(),
        host: "example.com".to_owned(),
    };
    let read = match command {
        ImapCommand::Open => session
            .greeting(MEMBER)
            .and_then(|()| session.capability(MEMBER))
            .map(|()| ImapReply::Capabilities(std::mem::take(&mut session.capabilities))),
        ImapCommand::Folders => session.folders(MEMBER).map(ImapReply::Folders),
        ImapCommand::Select => session.select("INBOX", MEMBER).map(ImapReply::Validity),
        ImapCommand::Search => session
            .search(&Filter::default(), MEMBER)
            .map(ImapReply::Uids),
        ImapCommand::Fetch { uid, ceiling } => {
            session.fetch(uid, ceiling, MEMBER).map(ImapReply::Message)
        }
    };
    match read {
        Ok(reply) => Ok(reply),
        Err(fault) => {
            let text = super::fault_text(&fault);
            verdict::<()>(Err(fault));
            Err(text)
        }
    }
}

/// `name` in modified UTF-7, as a folder name is sent.
#[must_use]
pub fn folder_name_encoded(name: &str) -> String {
    utf7::encode(name)
}

/// The folder name a server sent as `name`.
#[must_use]
pub fn folder_name_decoded(name: &str) -> String {
    utf7::decode(name)
}
