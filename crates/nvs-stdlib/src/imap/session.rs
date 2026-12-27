//! One IMAP session: the connection, implicit TLS or `STARTTLS`, the sign-in, and the commands
//! `Core\Imap` reads a mailbox with, over [`nvs_host`]'s parking stream.
//!
//! **Every command is written by `imap-codec`.** A folder name, a user, a password and every
//! search string reach the wire as an atom, a quoted string or a literal, chosen by the codec from
//! the bytes, so no value can end a command or start another one. A literal the codec asks to be
//! synchronized waits for the server's `+` before its bytes are sent. Folder names are modified
//! UTF-7 on the wire (RFC 3501 § 5.1.3), and [`utf7`] converts both ways.
//!
//! **Every response is read by `imap-codec` too, within bounds.** A response's lines may take at
//! most [`LINE_CEILING`] bytes beside its literals, and its literals together are checked against
//! the ceiling the caller passes, each before its bytes are read. `fetch` passes the request's
//! remaining memory, so a message that does not fit is an `IOError` before its body arrives.
//! [`Session::next_response`] finds the end of a response itself, by its line ends and the lengths
//! its literals state. So the decoder reads a response at most twice, and reads the same bytes
//! however they arrived. What a command collects from many responses has a limit too:
//! [`MAX_FOLDERS`], [`MAX_UIDS`] and [`MAX_CAPABILITIES`].
//!
//! **A request stops at its memory limit before a response is decoded.** The decoded form of short
//! items takes many times the bytes of the line, so [`affords_decoded`] asks for it first, and each
//! read and each copy asks too. The refusal is the request's `FATAL`.
//!
//! This module knows nothing about configuration or the program. [`super`] reads the block and
//! fetches an `xoauth2` token, and passes the result as a [`Server`] and a [`SignIn`]. Memory: one
//! session per `open`, with its read buffer, freed when the request or run ends.

use std::io::{Read, Write};
use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::time::Instant;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use imap_codec::decode::{Decoder, ResponseDecodeError};
use imap_codec::encode::{Encoder, Fragment};
use imap_codec::imap_types::auth::AuthMechanism;
use imap_codec::imap_types::command::{Command, CommandBody};
use imap_codec::imap_types::core::{AString, Charset, LiteralMode, NonEmptyVec};
use imap_codec::imap_types::datetime::NaiveDate;
use imap_codec::imap_types::fetch::{MessageDataItem, MessageDataItemName};
use imap_codec::imap_types::flag::{Flag, FlagNameAttribute, StoreResponse, StoreType};
use imap_codec::imap_types::mailbox::Mailbox;
use imap_codec::imap_types::response::{Capability, Code, Data, GreetingKind, Response, Status};
use imap_codec::imap_types::search::SearchKey;
use imap_codec::{CommandCodec, GreetingCodec, ResponseCodec};
use nvs_config::mail::{Auth, Tls};
use nvs_host::net::NvsTcp;
use nvs_host::tls::{CallPolicy, NvsTls};
use nvs_runtime::{Fault, ThrownClass};

/// [`crate::fuzz`]'s door to the private response reader of this module.
#[path = "../fuzz/imap.rs"]
pub(crate) mod fuzz_door;

/// The most bytes a response's lines may take, beside its literals: 8 MiB.
///
/// A `UID SEARCH` of a large folder is the longest line a server writes, at about eight bytes
/// per message, so the ceiling reads a folder of a million messages. A server that never ends a
/// line is stopped here.
pub(super) const LINE_CEILING: usize = 8 << 20;

/// The longest literal a response other than a fetched message may carry, such as a folder name
/// sent as a literal, and the longest greeting: 64 KiB.
const SMALL_LITERAL: u64 = 64 << 10;

/// [`SMALL_LITERAL`] as a length.
const GREETING_CEILING: usize = 64 << 10;

/// The most folders [`Session::folders`] keeps. Their names together have at most
/// [`LINE_CEILING`] bytes.
pub(super) const MAX_FOLDERS: usize = 10_000;

/// The most UIDs one search may find: about four million, which take 16 MiB. One response of
/// [`LINE_CEILING`] never has more, because a UID takes a digit and a space.
const MAX_UIDS: usize = LINE_CEILING / 2;

/// The most bytes the decoded form of a response may take per byte of its lines. The densest shape
/// found, nested bodies in a `FETCH`, took 159, and a table just past a doubling takes more.
const DECODED_PER_BYTE: usize = 256;

/// [`DECODED_PER_BYTE`] for a `* SEARCH` response, which is a list of numbers alone: a UID takes
/// two bytes of the line and four in a table, and a table that grows is there twice.
const FOUND_PER_BYTE: usize = 8;

/// The most capabilities [`Session::capability`] keeps.
const MAX_CAPABILITIES: usize = 1024;

/// What the block said about the server, once [`super`] has checked it.
pub(super) struct Server {
    /// The block's name, `<name>` in `[imap.<name>]`, which a message names.
    pub(super) name: String,
    /// `host`, as written. The certificate is checked against it.
    pub(super) host: String,
    /// `tls`: `implicit` or `starttls`. `none` never reaches here.
    pub(super) tls: Tls,
    /// Whose certificates the session believes: `tls_ca_file` as the bundle
    /// that replaces the compiled-in anchors for this block, and the block's
    /// relaxation keys, which boot checked against their grants. A session is
    /// never pooled, so the policy splits no key.
    pub(super) trust: CallPolicy,
    /// `auth`, or `None` for `AUTHENTICATE PLAIN` where offered, else `LOGIN`.
    pub(super) auth: Option<Auth>,
}

/// How the session signs in.
pub(super) enum SignIn {
    /// `user` and `password`, with `PLAIN` or `LOGIN`.
    Password { user: String, password: String },
    /// `user` and an `xoauth2` token [`crate::mail`]'s oauth module fetched.
    Token { user: String, token: String },
}

/// The filters of `Folder::search`. Every one that is set must match.
#[derive(Default)]
pub(super) struct Filter {
    /// Only messages without `\Seen`.
    pub(super) unseen: bool,
    /// Only messages received on or after this day: year, month, day.
    pub(super) since: Option<(i32, u32, u32)>,
    /// Only messages received before this day.
    pub(super) before: Option<(i32, u32, u32)>,
    /// Only messages whose `From` contains this text.
    pub(super) from: Option<String>,
    /// Only messages whose `Subject` contains this text.
    pub(super) subject: Option<String>,
    /// At most this many UIDs, the oldest first.
    pub(super) limit: Option<usize>,
}

/// What a session talks over: the socket before `STARTTLS`, and TLS after it or from the first
/// byte. The upgrade consumes the socket, so no plaintext stream is left to a secured server.
/// `Secured` is about a kilobyte wider, once per open mailbox, for `smtp`'s reason.
#[allow(clippy::large_enum_variant)]
pub(super) enum Wire {
    Plain(NvsTcp),
    Secured(NvsTls),
}

impl Read for Wire {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.read(buf),
            Self::Secured(stream) => stream.read(buf),
        }
    }
}

impl Write for Wire {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::Plain(stream) => stream.write(buf),
            Self::Secured(stream) => stream.write(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::Plain(stream) => stream.flush(),
            Self::Secured(stream) => stream.flush(),
        }
    }
}

/// An open, signed-in IMAP session.
///
/// `S` is [`Wire`] in every program. The fuzz door reads responses from bytes.
pub(super) struct Session<S = Wire> {
    stream: S,
    /// Bytes read past the last response.
    held: Vec<u8>,
    /// The number of the next command's tag, `N1`, `N2` and so on.
    next: u32,
    /// The last `CAPABILITY` list, in upper case.
    capabilities: Vec<String>,
    /// The block's host, for messages.
    host: String,
}

/// An `IOError` with `message`.
fn io(message: String) -> Fault {
    Fault::thrown_as(ThrownClass::Io, message)
}

/// The `FATAL` of a request that cannot hold what the server sent. The refusal is recorded, so the
/// request ends at its next poll also where a caller words the fault again.
fn over_memory(what: &str, member: &str) -> Fault {
    Fault::fatal(format!(
        "{member}: the server's response to {what} does not fit in the request's memory limit"
    ))
}

/// Asks the memory limit for the decoded form of a response whose lines are `lines` bytes long and
/// start with `held`. Its literals are not counted, because the decoder borrows them.
fn affords_decoded(held: &[u8], lines: usize) -> bool {
    const FOUND: &[u8] = b"* SEARCH";
    let found = held
        .get(..FOUND.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(FOUND));
    let each = if found {
        FOUND_PER_BYTE
    } else {
        DECODED_PER_BYTE
    };
    nvs_runtime::budget::affords(lines.saturating_mul(each))
}

/// A TLS session over `stream`, verified against `host` and the block's `tls_ca_file`.
fn handshake(stream: NvsTcp, server: &Server, member: &str) -> Result<NvsTls, Fault> {
    let name = server.host.as_str();
    let port = stream.peer_addr().map_or(0, |at| at.port());
    NvsTls::over_policy(stream, name, &server.trust, None).map_err(|why| {
        let block = format!("imap.{}", server.name);
        let fix = crate::tls_fix::Settings::Block {
            block: &block,
            address: "host",
            mode: Some("tls"),
        };
        io(crate::tls_fix::handshake_failed(
            member, name, port, &why, fix,
        ))
    })
}

/// What one response was, as far as the command loop needs to know.
enum Seen {
    /// The tagged status that ends the command: `Ok(())` for `OK`, `Err(text)` for `NO` or `BAD`.
    Done(Result<(), String>),
    /// A `+` continuation request.
    More,
    /// Any untagged response, already given to the handler.
    Untagged,
    /// `* BYE`.
    Bye(String),
}

impl Session {
    /// The connected, secured and signed-in session. Every wait ends at `until`.
    ///
    /// # Errors
    ///
    /// A catchable `IOError` for a socket that does not open, a handshake that does not complete,
    /// a greeting that is not `OK`, a server without `STARTTLS` where the block needs it, and a
    /// sign-in the server refuses.
    pub(super) fn open(
        address: SocketAddr,
        server: &Server,
        sign_in: &SignIn,
        until: Instant,
        member: &str,
    ) -> Result<Self, Fault> {
        let budget = until.saturating_duration_since(Instant::now());
        let mut stream = NvsTcp::connect_timeout(address, budget)
            .map_err(|why| io(format!("{member} could not reach {address}: {why}")))?;
        stream.set_deadline(Some(until));
        let stream = if server.tls == Tls::Implicit {
            Wire::Secured(handshake(stream, server, member)?)
        } else {
            Wire::Plain(stream)
        };
        let mut session = Self {
            stream,
            held: Vec::new(),
            next: 1,
            capabilities: Vec::new(),

            host: server.host.clone(),
        };
        session.greeting(member)?;
        session.capability(member)?;
        if server.tls == Tls::StartTls {
            if !session.offers("STARTTLS") {
                let block = format!("imap.{}", server.name);
                let fix = crate::tls_fix::Settings::Block {
                    block: &block,
                    address: "host",
                    mode: Some("tls"),
                };
                return Err(io(crate::tls_fix::upgrade_failed(
                    member,
                    &server.host,
                    address.port(),
                    nvs_host::tls::Upgrade::Imap,
                    fix,
                )));
            }
            session.command(CommandBody::StartTLS, "the upgrade", member, &mut |_| {})?;
            // Bytes sent after the server agreed and before the handshake would be read as if
            // the secured server had sent them, so any is an error.
            if !session.held.is_empty() {
                return Err(io(format!(
                    "{member}: the server sent {} more byte(s) after agreeing to `STARTTLS`",
                    session.held.len()
                )));
            }
            let Wire::Plain(plain) = session.stream else {
                return Err(io(format!("{member}: the session is already secured")));
            };
            session.stream = Wire::Secured(handshake(plain, server, member)?);
            session.capability(member)?;
        }
        if !matches!(session.stream, Wire::Secured(_)) {
            return Err(io(format!(
                "{member}: the session with {} is not secured, and a password is never sent \
                 without TLS. Nothing was sent.",
                server.host
            )));
        }
        session.sign_in(server, sign_in, member)?;
        Ok(session)
    }

    /// Bounds every later wait of the session by `until`.
    pub(super) fn set_deadline(&mut self, until: Instant) {
        match &mut self.stream {
            Wire::Plain(stream) => stream.set_deadline(Some(until)),
            Wire::Secured(stream) => stream.set_deadline(Some(until)),
        }
    }
}

impl<S: Read + Write> Session<S> {
    /// Ends the session with `LOGOUT`. Its reply is not read.
    pub(super) fn logout(&mut self) {
        let tag = self.tag();
        let _ = write!(self.stream, "{tag} LOGOUT\r\n");
    }

    /// Every folder the server lists, decoded from modified UTF-7, in the server's order.
    ///
    /// # Errors
    ///
    /// A catchable `IOError` when the server refuses `LIST` or the connection fails.
    pub(super) fn folders(&mut self, member: &str) -> Result<Vec<String>, Fault> {
        let body = CommandBody::list("", "*").map_err(|_| io(format!("{member}: `LIST`")))?;
        let mut names = Vec::new();
        let mut room = LINE_CEILING;
        self.command(body, "the folder list", member, &mut |response| {
            if let Response::Data(Data::List { items, mailbox, .. }) = response
                && names.len() < MAX_FOLDERS
                && !items.contains(&FlagNameAttribute::Noselect)
            {
                let name = name_of(mailbox);
                if let Some(left) = room.checked_sub(name.len()) {
                    room = left;
                    names.push(name);
                }
            }
        })?;
        Ok(names)
    }

    /// Selects `folder` for the commands after it, and returns its `UIDVALIDITY`.
    ///
    /// # Errors
    ///
    /// A catchable `IOError` when the folder does not exist or the server sends no `UIDVALIDITY`.
    pub(super) fn select(&mut self, folder: &str, member: &str) -> Result<u32, Fault> {
        let body = CommandBody::select(mailbox_of(folder, member)?)
            .map_err(|_| io(format!("{member}: the folder name `{folder}`")))?;
        let mut validity = None;
        self.command(body, "the folder", member, &mut |response| {
            if let Response::Status(Status::Ok {
                tag: None,
                code: Some(Code::UidValidity(value)),
                ..
            }) = response
            {
                validity = Some(value.get());
            }
        })
        .map_err(|fault| {
            if matches!(fault, Fault::Fatal(_)) {
                return fault;
            }
            io(format!(
                "{member}: {} could not open the folder `{folder}`: {}",
                self.host,
                fault_text(&fault),
                folder = nvs_runtime::quoted(folder)
            ))
        })?;
        validity.ok_or_else(|| {
            io(format!(
                "{member}: {} sent no `UIDVALIDITY` for the folder `{folder}`",
                self.host
            ))
        })
    }

    /// The UIDs in the selected folder that match `filter`, the oldest first.
    ///
    /// # Errors
    ///
    /// A catchable `IOError` when the server refuses the search, and when it sends more than
    /// [`MAX_UIDS`].
    pub(super) fn search(&mut self, filter: &Filter, member: &str) -> Result<Vec<u32>, Fault> {
        let mut keys = Vec::new();
        if filter.unseen {
            keys.push(SearchKey::Unseen);
        }
        for (day, before) in [(filter.since, false), (filter.before, true)] {
            if let Some((year, month, date)) = day {
                let day = chrono::NaiveDate::from_ymd_opt(year, month, date)
                    .and_then(|day| NaiveDate::try_from(day).ok())
                    .ok_or_else(|| io(format!("{member}: the date {year}-{month}-{date}")))?;
                keys.push(if before {
                    SearchKey::Before(day)
                } else {
                    SearchKey::Since(day)
                });
            }
        }
        let mut wide = false;
        for (text, subject) in [(&filter.from, false), (&filter.subject, true)] {
            if let Some(text) = text {
                wide |= !text.is_ascii();
                let text = AString::try_from(text.as_str())
                    .map_err(|_| io(format!("{member}: a search text has a NUL byte")))?;
                keys.push(if subject {
                    SearchKey::Subject(text)
                } else {
                    SearchKey::From(text)
                });
            }
        }
        let criteria = match keys.len() {
            0 => SearchKey::All,
            1 => keys.remove(0),
            _ => SearchKey::And(NonEmptyVec::try_from(keys).map_err(|_| io(member.to_owned()))?),
        };
        let charset = if wide {
            Some(Charset::try_from("UTF-8").map_err(|_| io(member.to_owned()))?)
        } else {
            None
        };
        let mut uids = Vec::new();
        let mut over = false;
        let mut full = false;
        self.command(
            CommandBody::search(charset, criteria, true),
            "the search",
            member,
            &mut |response| {
                if let Response::Data(Data::Search(found)) = response {
                    over |= uids.len() + found.len() > MAX_UIDS;
                    full |= !nvs_runtime::budget::affords_growth(
                        uids.len(),
                        uids.capacity(),
                        found.len(),
                        size_of::<u32>(),
                    );
                    if !over && !full {
                        uids.extend(found.iter().map(|uid| uid.get()));
                    }
                }
            },
        )?;
        if full {
            return Err(over_memory("the search", member));
        }
        if over {
            return Err(io(format!(
                "{member}: {} sent more than {MAX_UIDS} UIDs for one search",
                self.host
            )));
        }
        uids.sort_unstable();
        uids.dedup();
        if let Some(limit) = filter.limit {
            uids.truncate(limit);
        }
        Ok(uids)
    }

    /// The raw bytes of message `uid` in the selected folder, read without setting `\Seen`.
    /// `ceiling` is how many bytes the caller can still hold.
    ///
    /// # Errors
    ///
    /// A catchable `IOError` when there is no message with that UID, and when its `RFC822.SIZE`
    /// is over `ceiling`, before its body is read.
    pub(super) fn fetch(&mut self, uid: u32, ceiling: u64, member: &str) -> Result<Vec<u8>, Fault> {
        let Some(id) = NonZeroU32::new(uid) else {
            return Err(io(format!(
                "{member}: a UID is 1 or more, and this one is 0"
            )));
        };
        let body = CommandBody::fetch(
            id,
            vec![MessageDataItemName::Uid, MessageDataItemName::Rfc822Size],
            true,
        )
        .map_err(|_| io(member.to_owned()))?;
        let mut size = None;
        self.command(body, "the message size", member, &mut |response| {
            if let Response::Data(Data::Fetch { items, .. }) = response
                && items.as_ref().contains(&MessageDataItem::Uid(id))
            {
                for item in items.as_ref() {
                    if let MessageDataItem::Rfc822Size(found) = item {
                        size = Some(u64::from(*found));
                    }
                }
            }
        })?;
        let Some(size) = size else {
            return Err(io(format!(
                "{member}: the folder has no message with the UID {uid}"
            )));
        };
        if size > ceiling {
            return Err(io(format!(
                "{member}: the message with the UID {uid} is {size} bytes, and the request can \
                 hold {ceiling} more. Its body was not read."
            )));
        }
        let peek = MessageDataItemName::BodyExt {
            section: None,
            partial: None,
            peek: true,
        };
        let body = CommandBody::fetch(id, vec![MessageDataItemName::Uid, peek], true)
            .map_err(|_| io(member.to_owned()))?;
        let mut raw = None;
        let mut full = false;
        self.run(body, "the message", ceiling, member, &mut |response| {
            if let Response::Data(Data::Fetch { items, .. }) = response
                && items.as_ref().contains(&MessageDataItem::Uid(id))
            {
                for item in items.as_ref() {
                    if let MessageDataItem::BodyExt { data, .. } = item {
                        // The copy is there beside the response it is read from.
                        raw = data.0.as_ref().map(|data| {
                            let data = data.as_ref();
                            full |= !nvs_runtime::budget::affords(data.len());
                            if full { Vec::new() } else { data.to_vec() }
                        });
                    }
                }
            }
        })?;
        if full {
            return Err(over_memory("the message", member));
        }
        let raw = raw.ok_or_else(|| {
            io(format!(
                "{member}: the folder has no message with the UID {uid}"
            ))
        })?;
        // A server may send the body as a quoted string, which states no length.
        if raw.len() as u64 > ceiling {
            return Err(io(format!(
                "{member}: the message with the UID {uid} is {} bytes, and the request can hold \
                 {ceiling} more",
                raw.len()
            )));
        }
        Ok(raw)
    }

    /// Adds `flag` to message `uid` of the selected folder with `UID STORE`, or removes it when
    /// `add` is false. `flag` is already checked by [`super::flag_of`].
    ///
    /// # Errors
    ///
    /// A catchable `IOError` when the server refuses the change, and when it reports no message
    /// with that UID.
    pub(super) fn store(
        &mut self,
        uid: u32,
        flag: &str,
        add: bool,
        member: &str,
    ) -> Result<(), Fault> {
        let id = uid_number(uid, member)?;
        let written = Flag::try_from(flag)
            .map_err(|_| io(format!("{member}: `{flag}` is not a flag name")))?;
        let kind = if add {
            StoreType::Add
        } else {
            StoreType::Remove
        };
        // Not `.SILENT`: the `FETCH` the server answers with shows the message exists.
        let body = CommandBody::store(id, kind, StoreResponse::Answer, vec![written], true)
            .map_err(|_| io(member.to_owned()))?;
        let mut found = false;
        self.command(body, "the flag change", member, &mut |response| {
            if let Response::Data(Data::Fetch { items, .. }) = response {
                found |= items.as_ref().contains(&MessageDataItem::Uid(id));
            }
        })?;
        if found {
            return Ok(());
        }
        Err(io(format!(
            "{member}: the folder has no message with the UID {uid}"
        )))
    }

    /// Moves message `uid` of the selected folder to `folder`: `UID MOVE` when the server
    /// offers `MOVE` (RFC 6851), and otherwise `UID COPY`, `\Deleted` and `UID EXPUNGE` of that
    /// one UID (RFC 4315).
    ///
    /// # Errors
    ///
    /// A catchable `IOError` when the server offers neither `MOVE` nor `UIDPLUS`, before anything
    /// is sent, when it refuses a step, and when there is no message with that UID.
    pub(super) fn move_to(&mut self, uid: u32, folder: &str, member: &str) -> Result<(), Fault> {
        let id = uid_number(uid, member)?;
        let target = mailbox_of(folder, member)?;
        if self.offers("MOVE") {
            let body = CommandBody::Move {
                sequence_set: id.into(),
                mailbox: target,
                uid: true,
            };
            let mut moved = false;
            self.command(body, "the move", member, &mut |response| {
                moved |= matches!(response, Response::Data(Data::Expunge(_)));
            })?;
            if moved {
                return Ok(());
            }
            return Err(io(format!(
                "{member}: the folder has no message with the UID {uid}"
            )));
        }
        self.needs_uidplus("move a message", member)?;
        let body = CommandBody::copy(id, target, true)
            .map_err(|_| io(format!("{member}: the folder name `{folder}`")))?;
        self.command(body, "the copy", member, &mut |_| {})?;
        self.store(uid, "\\Deleted", true, member)?;
        self.uid_expunge(id, member)
    }

    /// Deletes message `uid` of the selected folder: `\Deleted`, then `UID EXPUNGE` of that one
    /// UID, so no other message marked `\Deleted` is removed.
    ///
    /// # Errors
    ///
    /// A catchable `IOError` when the server does not offer `UIDPLUS`, before anything is sent,
    /// when it refuses a step, and when there is no message with that UID.
    pub(super) fn delete(&mut self, uid: u32, member: &str) -> Result<(), Fault> {
        let id = uid_number(uid, member)?;
        self.needs_uidplus("delete a message", member)?;
        self.store(uid, "\\Deleted", true, member)?;
        self.uid_expunge(id, member)
    }

    /// An `IOError` unless the server offers `UIDPLUS`. A plain `EXPUNGE` removes every message
    /// marked `\Deleted`, including ones this program did not mark, so it is never sent.
    fn needs_uidplus(&self, what: &str, member: &str) -> Result<(), Fault> {
        if self.offers("UIDPLUS") {
            return Ok(());
        }
        Err(io(format!(
            "{member}: {} does not offer `UIDPLUS`, so it cannot {what} without removing other \
             messages too. Nothing was changed.",
            self.host
        )))
    }

    /// `UID EXPUNGE <uid>`. `imap-codec` 1.x has no such command, and the line has no text in it
    /// but the tag and a number, so it is written here.
    fn uid_expunge(&mut self, id: NonZeroU32, member: &str) -> Result<(), Fault> {
        let what = "the expunge";
        let tag = self.tag();
        self.write(
            format!("{tag} UID EXPUNGE {id}\r\n").as_bytes(),
            what,
            member,
        )?;
        self.finish(&tag, what, SMALL_LITERAL, member, &mut |_| {})
    }

    /// The server's greeting, which must be `OK`. `PREAUTH` is refused, because the session
    /// would be signed in as somebody the block did not name.
    fn greeting(&mut self, member: &str) -> Result<(), Fault> {
        loop {
            if let Some(end) = self.held.iter().position(|byte| *byte == b'\n') {
                if !affords_decoded(&self.held, end + 1) {
                    return Err(over_memory("the greeting", member));
                }
                let kind = GreetingCodec::default()
                    .decode(&self.held[..=end])
                    .map(|(_, greeting)| greeting.kind);
                self.held.drain(..=end);
                return match kind {
                    Ok(GreetingKind::Ok) => Ok(()),
                    Ok(GreetingKind::PreAuth) => Err(io(format!(
                        "{member}: {} signed the session in before the block's user did",
                        self.host
                    ))),
                    _ => Err(io(format!(
                        "{member}: {} did not greet with `* OK`",
                        self.host
                    ))),
                };
            }
            if self.held.len() > GREETING_CEILING {
                return Err(io(format!("{member}: the greeting has no end")));
            }
            self.fill("the greeting", member)?;
        }
    }

    /// `CAPABILITY`, kept in upper case for [`Self::offers`].
    fn capability(&mut self, member: &str) -> Result<(), Fault> {
        let mut found = Vec::new();
        self.command(
            CommandBody::Capability,
            "the capabilities",
            member,
            &mut |response| {
                if let Response::Data(Data::Capability(list)) = response {
                    let room = MAX_CAPABILITIES - found.len();
                    found.extend(list.as_ref().iter().take(room).map(capability_word));
                }
            },
        )?;
        self.capabilities = found;
        Ok(())
    }

    /// Whether the last `CAPABILITY` list has `word`.
    fn offers(&self, word: &str) -> bool {
        self.capabilities.iter().any(|each| each == word)
    }

    /// Signs in as the block says. The credential never reaches a message.
    fn sign_in(&mut self, server: &Server, sign_in: &SignIn, member: &str) -> Result<(), Fault> {
        let refused = |fault: Fault| {
            if matches!(fault, Fault::Fatal(_)) {
                return fault;
            }
            io(format!(
                "{member}: {} refused the sign-in of `[imap.{}]`: {}",
                server.host,
                server.name,
                fault_text(&fault)
            ))
        };
        match sign_in {
            SignIn::Token { user, token } => {
                if !self.offers("AUTH=XOAUTH2") {
                    return Err(io(format!(
                        "{member}: `[imap.{}]` signs in with `XOAUTH2`, and {} does not offer \
                         it. Nothing was sent.",
                        server.name, server.host
                    )));
                }
                let answer = format!("user={user}\x01auth=Bearer {token}\x01\x01");
                self.authenticate(AuthMechanism::XOAuth2, answer.as_bytes(), member)
                    .map_err(refused)
            }
            SignIn::Password { user, password } => {
                let plain = match server.auth {
                    Some(Auth::Plain) => true,
                    Some(Auth::Login) => false,
                    _ => self.offers("AUTH=PLAIN"),
                };
                if plain {
                    if !self.offers("AUTH=PLAIN") {
                        return Err(io(format!(
                            "{member}: `[imap.{}]` signs in with `PLAIN`, and {} does not \
                             offer it. Nothing was sent.",
                            server.name, server.host
                        )));
                    }
                    let answer = format!("\0{user}\0{password}");
                    return self
                        .authenticate(AuthMechanism::Plain, answer.as_bytes(), member)
                        .map_err(refused);
                }
                if self.offers("LOGINDISABLED") {
                    return Err(io(format!(
                        "{member}: {} does not allow `LOGIN`. Nothing was sent.",
                        server.host
                    )));
                }
                let body = CommandBody::login(user.as_str(), password.as_str())
                    .map_err(|_| io(format!("{member}: the user or password has a NUL byte")))?;
                self.command(body, "the sign-in", member, &mut |_| {})
                    .map_err(refused)
            }
        }
    }

    /// `AUTHENTICATE` with `answer`, sent at once with `SASL-IR` and after the server's `+`
    /// otherwise. A `+` after the answer is an error report, which gets an empty line.
    fn authenticate(
        &mut self,
        mechanism: AuthMechanism<'static>,
        answer: &[u8],
        member: &str,
    ) -> Result<(), Fault> {
        let encoded = STANDARD.encode(answer);
        let initial = self.offers("SASL-IR");
        let body = if initial {
            CommandBody::authenticate_with_ir(mechanism, answer.to_vec())
        } else {
            CommandBody::authenticate(mechanism)
        };
        let tag = self.send(body, "the sign-in", member)?;
        let mut answered = initial;
        loop {
            match self.next_response(&tag, SMALL_LITERAL, "the sign-in", member, &mut |_| {})? {
                Seen::Done(Ok(())) => return Ok(()),
                Seen::Done(Err(text)) => return Err(io(text)),
                Seen::Bye(text) => return Err(io(text)),
                Seen::More if answered => self.write(b"\r\n", "the sign-in", member)?,
                Seen::More => {
                    answered = true;
                    self.write(format!("{encoded}\r\n").as_bytes(), "the sign-in", member)?;
                }
                Seen::Untagged => {}
            }
        }
    }

    /// The next tag, `N<n>`.
    fn tag(&mut self) -> String {
        let tag = format!("N{}", self.next);
        self.next = self.next.wrapping_add(1);
        tag
    }

    /// `body`, run to its tagged status, with each untagged response given to `take`.
    fn command(
        &mut self,
        body: CommandBody<'_>,
        what: &str,
        member: &str,
        take: &mut dyn FnMut(&Response<'_>),
    ) -> Result<(), Fault> {
        self.run(body, what, SMALL_LITERAL, member, take)
    }

    /// [`Self::command`], with literals in the response up to `ceiling` bytes.
    fn run(
        &mut self,
        body: CommandBody<'_>,
        what: &str,
        ceiling: u64,
        member: &str,
        take: &mut dyn FnMut(&Response<'_>),
    ) -> Result<(), Fault> {
        let tag = self.send(body, what, member)?;
        self.finish(&tag, what, ceiling, member, take)
    }

    /// Reads the responses of the command tagged `tag` to its tagged status.
    fn finish(
        &mut self,
        tag: &str,
        what: &str,
        ceiling: u64,
        member: &str,
        take: &mut dyn FnMut(&Response<'_>),
    ) -> Result<(), Fault> {
        loop {
            match self.next_response(tag, ceiling, what, member, take)? {
                Seen::Done(Ok(())) => return Ok(()),
                Seen::Done(Err(text)) => {
                    return Err(io(format!(
                        "{member}: {} refused {what}: {text}",
                        self.host
                    )));
                }
                Seen::Bye(text) => {
                    return Err(io(format!(
                        "{member}: {} closed the session during {what}: {text}",
                        self.host
                    )));
                }
                Seen::More => {
                    return Err(io(format!(
                        "{member}: {} asked for more during {what}",
                        self.host
                    )));
                }
                Seen::Untagged => {}
            }
        }
    }

    /// Writes `body` with a new tag, and returns the tag. A synchronized literal waits for the
    /// server's `+` before its bytes are written.
    fn send(&mut self, body: CommandBody<'_>, what: &str, member: &str) -> Result<String, Fault> {
        let tag = self.tag();
        let command = Command::new(tag.as_str(), body).map_err(|_| io(member.to_owned()))?;
        for fragment in CommandCodec::default().encode(&command) {
            match fragment {
                Fragment::Line { data } => self.write(&data, what, member)?,
                Fragment::Literal { data, mode } => {
                    if mode == LiteralMode::Sync {
                        loop {
                            match self.next_response(
                                &tag,
                                SMALL_LITERAL,
                                what,
                                member,
                                &mut |_| {},
                            )? {
                                Seen::More => break,
                                Seen::Untagged => {}
                                Seen::Done(_) | Seen::Bye(_) => {
                                    return Err(io(format!(
                                        "{member}: {} refused {what}",
                                        self.host
                                    )));
                                }
                            }
                        }
                    }
                    self.write(&data, what, member)?;
                }
            }
        }
        Ok(tag)
    }

    fn write(&mut self, data: &[u8], what: &str, member: &str) -> Result<(), Fault> {
        self.stream
            .write_all(data)
            .and_then(|()| self.stream.flush())
            .map_err(|why| io(format!("{member} could not send {what}: {why}")))
    }

    /// Reads more bytes into `held`.
    fn fill(&mut self, what: &str, member: &str) -> Result<usize, Fault> {
        let mut chunk = [0_u8; 16 << 10];
        let read = self
            .stream
            .read(&mut chunk)
            .map_err(|why| io(format!("{member} could not read {what}: {why}")))?;
        if read == 0 {
            return Err(io(format!(
                "{member}: {} closed the connection during {what}",
                self.host
            )));
        }
        if !nvs_runtime::budget::affords_growth(self.held.len(), self.held.capacity(), read, 1) {
            return Err(over_memory(what, member));
        }
        self.held.extend_from_slice(&chunk[..read]);
        Ok(read)
    }

    /// The next response, decoded once all of it arrived. An untagged one is given to `take`.
    ///
    /// A response ends at a line end, unless the line states a literal's length. Then the literal
    /// and one more line follow. Text at the end of a status response may look like such a length,
    /// so the decoder decides it for the first line. A response with a second line has a literal,
    /// and none of those ends in free text.
    ///
    /// # Errors
    ///
    /// A catchable `IOError` for a response that is not IMAP, for lines over [`LINE_CEILING`], and
    /// for literals that together are over `ceiling`.
    fn next_response(
        &mut self,
        tag: &str,
        ceiling: u64,
        what: &str,
        member: &str,
        take: &mut dyn FnMut(&Response<'_>),
    ) -> Result<Seen, Fault> {
        // Where the line being read starts, where the search for its end goes on, and how many
        // bytes the literals before it have.
        let mut line = 0;
        let mut searched = 0;
        let mut literals = 0_usize;
        loop {
            while let Some(at) = self
                .held
                .get(searched..)
                .and_then(|rest| rest.iter().position(|byte| *byte == b'\n'))
            {
                let end = searched + at + 1;
                let literal = literal_length(&self.held[line..end]);
                if literal.is_none() || line == 0 {
                    if !affords_decoded(&self.held, end.saturating_sub(literals)) {
                        return Err(over_memory(what, member));
                    }
                    match ResponseCodec::default().decode(&self.held[..end]) {
                        Ok((rest, response)) => {
                            let used = end - rest.len();
                            let seen = seen_of(&response, tag, take);
                            self.held.drain(..used);
                            // A large response leaves its buffer empty, and the message read from
                            // it is parsed next.
                            if self.held.is_empty() && self.held.capacity() > GREETING_CEILING {
                                self.held = Vec::new();
                            }
                            return Ok(seen);
                        }
                        Err(
                            ResponseDecodeError::Incomplete
                            | ResponseDecodeError::LiteralFound { .. },
                        ) if literal.is_some() => {}
                        Err(_) => {
                            return Err(io(format!(
                                "{member}: {} sent a response during {what} that is not IMAP",
                                self.host
                            )));
                        }
                    }
                }
                let length = literal.unwrap_or_default();
                literals = literals.saturating_add(length);
                if literals as u64 > ceiling {
                    return Err(io(format!(
                        "{member}: {} sent {literals} bytes during {what}, and the request can \
                         hold {ceiling} more",
                        self.host
                    )));
                }
                line = end.saturating_add(length);
                searched = line;
            }
            searched = searched.max(self.held.len());
            if self.held.len().saturating_sub(literals) > LINE_CEILING {
                return Err(io(format!(
                    "{member}: a response from {} during {what} is longer than {LINE_CEILING} \
                     bytes",
                    self.host
                )));
            }
            self.fill(what, member)?;
        }
    }
}

/// The length of the literal that follows `line`, where the line ends by stating one, such as
/// `{12}` or `{12+}` before its line end.
fn literal_length(line: &[u8]) -> Option<usize> {
    let stated = line.strip_suffix(b"}\r\n")?;
    let stated = stated.strip_suffix(b"+").unwrap_or(stated);
    let open = stated.iter().rposition(|byte| !byte.is_ascii_digit())?;
    if stated[open] != b'{' {
        return None;
    }
    let digits = std::str::from_utf8(&stated[open + 1..]).ok()?;
    digits.parse::<u32>().ok()?.try_into().ok()
}

/// What `response` is, for a command tagged `tag`.
fn seen_of(response: &Response<'_>, tag: &str, take: &mut dyn FnMut(&Response<'_>)) -> Seen {
    let ours = |found: &Option<imap_codec::imap_types::core::Tag<'_>>| {
        found.as_ref().is_some_and(|found| found.as_ref() == tag)
    };
    // Each layer above copies the text into a message of its own, so only its start is kept.
    let shown = |text: &str| nvs_runtime::server_text(text).to_string();
    match response {
        Response::Status(Status::Ok { tag: found, .. }) if ours(found) => Seen::Done(Ok(())),
        Response::Status(
            Status::No {
                tag: found, text, ..
            }
            | Status::Bad {
                tag: found, text, ..
            },
        ) if ours(found) => Seen::Done(Err(shown(text.as_ref()))),
        Response::Status(Status::Bye { text, .. }) => Seen::Bye(shown(text.as_ref())),
        Response::CommandContinuationRequest(_) => Seen::More,
        untagged => {
            take(untagged);
            Seen::Untagged
        }
    }
}

/// `uid` as the number a command needs. [`super`] has checked it is 1 or more.
fn uid_number(uid: u32, member: &str) -> Result<NonZeroU32, Fault> {
    NonZeroU32::new(uid)
        .ok_or_else(|| io(format!("{member}: a UID is 1 or more, and this one is 0")))
}

/// A capability as one upper-case word: `AUTH=PLAIN`, `STARTTLS`, `SASL-IR`.
fn capability_word(capability: &Capability<'_>) -> String {
    capability.to_string().to_ascii_uppercase()
}

/// A folder name the program wrote, in modified UTF-7 for the wire.
fn mailbox_of(folder: &str, member: &str) -> Result<Mailbox<'static>, Fault> {
    Mailbox::try_from(utf7::encode(folder)).map_err(|_| {
        io(format!(
            "{member}: the folder name `{folder}` is not allowed"
        ))
    })
}

/// A listed folder's name, decoded from modified UTF-7.
fn name_of(mailbox: &Mailbox<'_>) -> String {
    match mailbox {
        Mailbox::Inbox => "INBOX".to_owned(),
        Mailbox::Other(other) => utf7::decode(&String::from_utf8_lossy(other.as_ref())),
    }
}

/// The message of a fault, for a longer message that wraps it.
fn fault_text(fault: &Fault) -> String {
    match fault {
        Fault::Thrown(_, message) | Fault::Fatal(message) => message.as_str().to_owned(),
        _ => String::new(),
    }
}

/// Modified UTF-7, the encoding of an IMAP folder name (RFC 3501 § 5.1.3).
///
/// Printable ASCII is itself, `&` is `&-`, and every other run of characters is its UTF-16 code
/// units in base64 with `,` in place of `/`, between `&` and `-`.
pub(super) mod utf7 {
    use base64::Engine as _;
    use base64::alphabet::Alphabet;
    use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};

    /// The base64 of modified UTF-7: `,` for `/` and no padding.
    fn engine() -> GeneralPurpose {
        let alphabet =
            Alphabet::new("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+,")
                .expect("64 distinct characters");
        GeneralPurpose::new(
            &alphabet,
            GeneralPurposeConfig::new()
                .with_encode_padding(false)
                .with_decode_padding_mode(DecodePaddingMode::RequireNone),
        )
    }

    /// `name` in modified UTF-7.
    pub(in crate::imap) fn encode(name: &str) -> String {
        let mut out = String::with_capacity(name.len());
        let mut run: Vec<u16> = Vec::new();
        let flush = |run: &mut Vec<u16>, out: &mut String| {
            if !run.is_empty() {
                let bytes: Vec<u8> = run.iter().flat_map(|unit| unit.to_be_bytes()).collect();
                out.push('&');
                out.push_str(&engine().encode(bytes));
                out.push('-');
                run.clear();
            }
        };
        for character in name.chars() {
            if (' '..='~').contains(&character) {
                flush(&mut run, &mut out);
                out.push_str(if character == '&' { "&-" } else { "" });
                if character != '&' {
                    out.push(character);
                }
            } else {
                let mut units = [0_u16; 2];
                run.extend_from_slice(character.encode_utf16(&mut units));
            }
        }
        flush(&mut run, &mut out);
        out
    }

    /// `name` decoded from modified UTF-7. A part that is not valid stays as it was written.
    pub(in crate::imap) fn decode(name: &str) -> String {
        let mut out = String::with_capacity(name.len());
        let mut rest = name;
        while let Some(start) = rest.find('&') {
            out.push_str(&rest[..start]);
            let after = &rest[start + 1..];
            let Some(end) = after.find('-') else {
                out.push_str(&rest[start..]);
                return out;
            };
            let encoded = &after[..end];
            if encoded.is_empty() {
                out.push('&');
            } else {
                let units = engine().decode(encoded).ok().and_then(|bytes| {
                    (bytes.len() % 2 == 0).then(|| {
                        bytes
                            .as_chunks::<2>()
                            .0
                            .iter()
                            .map(|pair| u16::from_be_bytes(*pair))
                            .collect::<Vec<_>>()
                    })
                });
                match units.and_then(|units| String::from_utf16(&units).ok()) {
                    Some(text) => out.push_str(&text),
                    None => out.push_str(&rest[start..=start + 1 + end]),
                }
            }
            rest = &after[end + 1..];
        }
        out.push_str(rest);
        out
    }
}

#[cfg(test)]
mod tests;
