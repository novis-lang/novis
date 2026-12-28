//! The fuzzing seam: thin wrappers over the parsers that read outside bytes and
//! are private to this crate, for the checks in `nvs-fuzz-checks` that the
//! targets under `fuzz/fuzz_targets/` and a plain `cargo test` both run
//! (`rule:testing/a-fuzz-search-gates-nothing`).
//!
//! **One hidden module rather than a wider visibility on each parser.** The
//! query, multipart, cookie, reply-head, XML, decompression, FTP reply and FTP
//! listing readers stay `pub(crate)` where they live, so nothing outside this
//! crate builds on them, and the fuzz crate reaches all of them through the one door here. The
//! readers of tokens, passkeys and push subscriptions are private to their modules, so their
//! doors are child modules of those, in `fuzz/`, and are named again here. Each
//! wrapper takes plain bytes and answers plain data, so a target needs no
//! knowledge of `Ctx`, `Fault` or a module's internal types. Nothing here is
//! called on a request path, and it spends nothing until a target calls it.

use nvs_runtime::{Ctx, Fault, Helper, Inbound, OwnedValue, RequestBody, Scheme, Value};
use p256::pkcs8::EncodePrivateKey as _;

mod peer;

pub(crate) use peer::Peer;

pub use crate::cache::redis::fuzz_door::*;
pub use crate::csv::fuzz_door::*;
pub use crate::http::socket::fuzz_door::*;
pub use crate::http::stream::fuzz_door::*;
pub use crate::http::transport::fuzz_door::*;
pub use crate::imap::session::fuzz_door::*;
pub use crate::jwe::fuzz_door::*;
pub use crate::jwt::fuzz_door::*;
pub use crate::mail::fuzz_doors::*;
pub use crate::passkey::fuzz_door::*;
pub use crate::queue::fuzz_door::*;
pub use crate::validate::fuzz_door::*;
pub use crate::webpush::fuzz_door::*;
pub use crate::zip::fuzz_door::*;

/// The PKCS#8 of the one fixed private key of `kind` the doors sign and agree
/// with. It protects nothing, so it is written here.
///
/// # Panics
///
/// For an RSA kind, which has no fixed key.
pub(crate) fn fixed_pkcs8(kind: crate::crypto::KeyKind) -> Vec<u8> {
    use crate::crypto::KeyKind;

    const SCALAR: [u8; 32] = [7; 32];
    // RFC 8410's PKCS#8 around a 32-octet key. The last octet of the algorithm
    // identifier names the curve.
    let rfc8410 = |curve: u8| {
        let mut der = vec![
            0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, curve, 0x04, 0x22,
            0x04, 0x20,
        ];
        der.extend_from_slice(&SCALAR);
        der
    };
    match kind {
        KeyKind::P256 => p256::SecretKey::from_slice(&SCALAR)
            .expect("the scalar is on the curve")
            .to_pkcs8_der()
            .expect("the key writes")
            .as_bytes()
            .to_vec(),
        KeyKind::X25519 => rfc8410(0x6e),
        KeyKind::Ed25519 => rfc8410(0x70),
        KeyKind::RsaPkcs1 | KeyKind::RsaPss => panic!("no fixed RSA key"),
    }
}

/// What a reader gave, or `None` where it refused the bytes.
///
/// # Panics
///
/// On a `FATAL`. No limit stops a check, so one is a state the reader says no
/// input reaches.
pub(crate) fn verdict<T>(read: Result<T, Fault>) -> Option<T> {
    match read {
        Ok(read) => Some(read),
        Err(Fault::Fatal(message)) => panic!("outside bytes reached a FATAL: {message}"),
        Err(_) => None,
    }
}

/// Whether `Core\Jwt::verify` accepts `token` with the shared `key`, by the
/// real clock.
///
/// # Panics
///
/// On a `FATAL`, which is a bug.
#[must_use]
pub fn jwt_verified(token: &str, key: &[u8]) -> bool {
    let token = Owned::text(token);
    let key = Owned(OwnedValue::bytes(nvs_runtime::NvsStr::new(key)));
    let read = called(
        crate::jwt::nvs_core_jwt_verify::HELPER,
        &mut Ctx::buffered(),
        &[token.get(), key.get()],
    );
    assert_ne!(
        read.as_ref().err(),
        Some(&nvs_runtime::FATAL),
        "outside bytes reached a FATAL"
    );
    read.is_ok()
}

/// One multipart body read to its end: the file parts it yielded and the
/// fields it buffered, or the refusal.
#[derive(Debug, PartialEq, Eq)]
pub struct Form {
    /// Each file part's field name, filename, declared type and bytes, in order.
    pub files: Vec<FilePart>,
    /// Each field part's name and value, in arrival order.
    pub fields: Vec<(Vec<u8>, Vec<u8>)>,
}

/// One file part of a [`Form`].
#[derive(Debug, PartialEq, Eq)]
pub struct FilePart {
    /// The `name` its `Content-Disposition` gave.
    pub name: Vec<u8>,
    /// The `filename` its `Content-Disposition` gave.
    pub filename: Vec<u8>,
    /// Its `Content-Type`, where it declared one.
    pub content_type: Option<Vec<u8>>,
    /// Every byte of its body.
    pub bytes: Vec<u8>,
}

/// A body that hands out `bytes` in pieces of at most `chunk` octets.
struct Pieces<'a> {
    bytes: &'a [u8],
    chunk: usize,
}

impl RequestBody for Pieces<'_> {
    fn next_chunk(&mut self) -> Result<Option<&[u8]>, Box<str>> {
        if self.bytes.is_empty() {
            return Ok(None);
        }
        let (head, tail) = self.bytes.split_at(self.chunk.min(self.bytes.len()));
        self.bytes = tail;
        Ok(Some(head))
    }
}

/// The `boundary` a multipart `Content-Type` value declares, or the refusal.
///
/// # Errors
///
/// What `crate::multipart`'s own reader refuses.
pub fn multipart_boundary(content_type: &[u8]) -> Result<Vec<u8>, Box<str>> {
    crate::multipart::boundary_of(content_type)
}

/// The most bytes one part's header block may hold, which bounds what the
/// multipart reader keeps while it looks for the block's end.
pub const MULTIPART_PART_HEADERS: usize = crate::multipart::PART_HEADERS;

/// What the multipart reader held at its fullest: the wire bytes in its
/// buffer, and the form-field bytes it buffered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Held {
    /// The most wire bytes its buffer held at once.
    pub wire: usize,
    /// The form-field bytes it held when the walk ended, which only grow.
    pub fields: usize,
}

/// `body` read as a multipart body under `boundary`, arriving in pieces of at
/// most `chunk` octets, with form fields capped at `cap` bytes, and what the
/// reader held at its fullest, whether it read the body or refused it.
///
/// Every file part's bytes are read, so the whole body is walked once.
///
/// # Errors
///
/// The first half is what `crate::multipart`'s reader refuses.
pub fn multipart(
    boundary: &[u8],
    body: &[u8],
    chunk: usize,
    cap: usize,
) -> (Result<Form, Box<str>>, Held) {
    let mut wire = Pieces {
        bytes: body,
        chunk: chunk.max(1),
    };
    let mut parse = crate::multipart::Multipart::new(
        boundary,
        cap,
        nvs_config::defaults::LIMITS_MAX_MULTIPART_PARTS,
        // A context made here and dropped at once, so the deadline never passes.
        nvs_runtime::DeadlineBatch::new(&nvs_runtime::Ctx::buffered()),
    );
    let read = (|| {
        let mut files = Vec::new();
        while let Some(head) = parse.next_part(&mut wire)? {
            let mut bytes = Vec::new();
            while let Some(piece) = parse.next_chunk(&mut wire)? {
                bytes.extend_from_slice(piece);
            }
            files.push(FilePart {
                name: head.name,
                filename: head.filename,
                content_type: head.content_type,
                bytes,
            });
        }
        Ok(files)
    })();
    let (wire, fields) = parse.most_held();
    let form = read.map(|files| Form {
        files,
        fields: parse.fields().to_vec(),
    });
    (form, Held { wire, fields })
}

/// The parameters of one urlencoded text, as `Core\Request` gives them for a
/// query string and for a form body.
#[derive(Debug)]
pub struct QueryFields {
    /// Each top-level parameter's name, and its text or `None` where the name's
    /// brackets made it an array.
    pub fields: Vec<(Vec<u8>, Option<Vec<u8>>)>,
    /// How many values the arrays at every depth have, without the arrays
    /// themselves.
    pub values: usize,
    /// How many arrays the names opened, at every depth.
    pub arrays: usize,
    /// How many bytes the values have together.
    pub bytes: usize,
}

/// `encoded` read as a query string or a form body, or `None` where the reader
/// throws.
#[must_use]
pub fn query_fields(encoded: &str) -> Option<QueryFields> {
    let read = crate::uri::parse_query(
        encoded,
        "Core\\Request",
        "queryParameters",
        crate::uri::Values::Text,
    )
    .ok()?;
    let mut found = QueryFields {
        fields: Vec::new(),
        values: 0,
        arrays: 0,
        bytes: 0,
    };
    let mut nested = Vec::new();
    let mut top = true;
    // A stack and no recursion: the names in the input choose the depth.
    let mut array = std::mem::ManuallyDrop::new(read.clone());
    loop {
        let mut slot = 0;
        while let Some(live) = array.next_slot(slot) {
            slot = live + 1;
            let value = array.value_at(live).expect("a live slot has a value");
            let inner = value.array_ptr();
            let text = value.as_str_bytes();
            if let Some(inner) = inner {
                found.arrays += 1;
                nested.push(inner);
            } else {
                found.values += 1;
                found.bytes += text.map_or(0, <[u8]>::len);
            }
            if top {
                let name = array.key_at(live).expect("a live slot has a key");
                found
                    .fields
                    .push((name.as_bytes().to_vec(), text.map(<[u8]>::to_vec)));
            }
        }
        if top {
            // The clone above is a reference of its own. Every later array is
            // borrowed from `read`, which lives to the end of this function.
            drop(std::mem::ManuallyDrop::into_inner(array));
            top = false;
        }
        let Some(next) = nested.pop() else {
            return Some(found);
        };
        array = crate::arr::borrowed(next);
    }
}

/// The cookie `name` a request carrying `cookie` as its one `Cookie` field
/// sees, over HTTPS where `https` is set.
#[must_use]
pub fn request_cookie(cookie: &[u8], name: &[u8], https: bool) -> Option<Vec<u8>> {
    let mut inbound = Inbound::new("GET", "/", "");
    inbound.push_header("cookie", cookie);
    let scheme = if https { Scheme::Https } else { Scheme::Http };
    inbound.set_peer(None, scheme);
    crate::request::cookie_of(&inbound, name).map(<[u8]>::to_vec)
}

/// The name and value one `Set-Cookie` line sets, as `Core\Test` reads a
/// response, or `None` where it sets nothing.
#[must_use]
pub fn set_cookie_pair(line: &[u8]) -> Option<(&[u8], &[u8])> {
    crate::test::cookie_pair(line)
}

/// How a reply head delimits the body under it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Framing {
    /// `Transfer-Encoding` ending in `chunked`.
    Chunked,
    /// A `Content-Length` of this many octets.
    Sized(u64),
    /// The body ends with the connection.
    UntilClose,
}

/// An outbound call's reply head, as the transport reads it.
#[derive(Debug)]
pub struct ReplyHead {
    /// The status code.
    pub status: i64,
    /// Each header as its lower-cased name and its trimmed value, in order.
    pub headers: Vec<(String, String)>,
    /// Where the body under the head ends.
    pub framing: Framing,
}

/// One reference to a [`Value`], released when this is dropped.
///
/// A check that calls a `Core` member from Rust owns the reference each call
/// returns. This type holds it in an [`OwnedValue`], whose drop releases it,
/// so the check holds no `unsafe` of its own. [`Owned::text`], [`call`] and
/// [`mail_parse`] make one, and each owns exactly one reference.
#[derive(Debug)]
pub struct Owned(OwnedValue);

impl Owned {
    /// A new `string` holding `text`.
    #[must_use]
    pub fn text(text: &str) -> Self {
        Self(OwnedValue::text(text))
    }

    /// Takes over the one reference `value` owns.
    ///
    /// # Safety
    ///
    /// The caller owns exactly this reference, and nothing else releases it.
    /// The result of a call and a value that was just made are two such values.
    #[expect(
        unsafe_code,
        reason = "owning the reference is the caller's obligation to state"
    )]
    pub(crate) unsafe fn adopt(value: Value) -> Self {
        // SAFETY: the caller gives what `OwnedValue::from_raw` needs.
        Self(unsafe { OwnedValue::from_raw(value) })
    }

    /// The value, borrowed: it is valid while `self` is, and it is passed only
    /// as a call's argument, never to anything that takes the reference over.
    #[must_use]
    pub fn get(&self) -> Value {
        self.0.get()
    }
}

/// `nvs_runtime::call(helper, ctx, args)`'s result, owned, or `None` where
/// the call threw.
///
/// # Panics
///
/// When `args.len()` is not the helper's arity, as `nvs_runtime::call` does.
pub fn call(helper: Helper, ctx: &mut Ctx, args: &[Value]) -> Option<Owned> {
    called(helper, ctx, args).ok()
}

/// [`call`], with the status the call ended with where it gave no result.
fn called(helper: Helper, ctx: &mut Ctx, args: &[Value]) -> Result<Owned, i32> {
    let result = nvs_runtime::call(helper, ctx, args)?;
    #[expect(
        unsafe_code,
        reason = "a helper's result is one reference its caller owns"
    )]
    // SAFETY: as the reason says, and `result` is not used again.
    Ok(unsafe { Owned::adopt(result) })
}

/// `Ok` when `value` is not an object, or when every slot of the object fits
/// the type its class states (`nvs_runtime::NvsObj::check_fields`); otherwise
/// that check's sentence. The value is borrowed, and its reference is the
/// caller's.
///
/// # Errors
///
/// The sentence for the first slot whose value does not fit.
pub fn check_fields(value: Value) -> Result<(), String> {
    let Some(ptr) = value.obj_ptr() else {
        return Ok(());
    };
    #[expect(
        unsafe_code,
        reason = "a Tag::Object value owns a reference to a live allocation, \
                  and the handle is never dropped"
    )]
    let object = std::mem::ManuallyDrop::new(unsafe { nvs_runtime::NvsObj::from_raw(ptr) });
    object.check_fields()
}

/// `head` read as an outbound call's reply head, or `None` where it is refused.
#[must_use]
pub fn reply_head(head: &[u8]) -> Option<ReplyHead> {
    crate::http::transport::reply_head(head)
}

/// The longest FTP reply line, without its CR LF.
pub const FTP_REPLY_LINE: usize = crate::file_transfer::ftp::REPLY_LINE;

/// The longest whole FTP reply, every line together.
pub const FTP_REPLY_MAX: usize = crate::file_transfer::ftp::REPLY_MAX;

/// The most lines of one FTP reply.
pub const FTP_REPLY_LINES: usize = crate::file_transfer::ftp::REPLY_LINES;

/// The longest FTP listing line, without its CR LF.
pub const FTP_LISTING_LINE: usize = crate::file_transfer::ftp::LISTING_LINE;

/// One FTP reply: its three-digit code, and its lines as the server wrote
/// them, lossily decoded, the code still on the first and the last.
#[derive(Debug, PartialEq, Eq)]
pub struct FtpReply {
    /// The code its first line starts with.
    pub code: u16,
    /// Every line, without its CR LF.
    pub lines: Vec<String>,
}

/// Every reply in `bytes`, read one after another as an FTP control
/// connection reads them, and whether the reading stopped at the end of
/// `bytes` (`true`) or at a refused reply (`false`).
#[must_use]
pub fn ftp_replies(bytes: &[u8]) -> (Vec<FtpReply>, bool) {
    let (replies, clean) = crate::file_transfer::ftp::replies_in(bytes);
    let replies = replies
        .into_iter()
        .map(|(code, lines)| FtpReply { code, lines })
        .collect();
    (replies, clean)
}

/// The kind of an [`FtpEntry`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FtpKind {
    /// A file.
    File,
    /// A folder.
    Directory,
    /// A symbolic link.
    Link,
    /// A device, a socket or anything else.
    Other,
}

/// One item an FTP listing line reads as.
#[derive(Debug, PartialEq, Eq)]
pub struct FtpEntry {
    /// The name, without its folder.
    pub name: String,
    /// What it is.
    pub kind: FtpKind,
    /// The size in bytes, where the line gave one.
    pub size: Option<u64>,
    /// The modified time, where the line gave one.
    pub modified: Option<std::time::SystemTime>,
    /// The Unix permission bits, where the line gave them.
    pub permissions: Option<u32>,
}

impl From<crate::file_transfer::Item> for FtpEntry {
    fn from(item: crate::file_transfer::Item) -> Self {
        use crate::file_transfer::Kind;
        Self {
            name: item.name,
            kind: match item.kind {
                Kind::File => FtpKind::File,
                Kind::Directory => FtpKind::Directory,
                Kind::Link => FtpKind::Link,
                Kind::Other => FtpKind::Other,
            },
            size: item.size,
            modified: item.modified,
            permissions: item.permissions,
        }
    }
}

/// What an FTP listing reads as.
#[derive(Debug, PartialEq, Eq)]
pub struct FtpListing {
    /// Its lines as a data connection's reader cuts them, without CR LF.
    pub lines: Vec<Vec<u8>>,
    /// The items the lines read as in a `LIST` reply (the Unix and DOS forms).
    pub items: Vec<FtpEntry>,
    /// The lines of the `LIST` reply that are in no form the reader knows.
    pub skipped: usize,
    /// The items the lines read as in an `MLSD` reply.
    pub facts: Vec<FtpEntry>,
}

/// `bytes` read as an FTP listing with the clock at `now`, or `None` where a
/// line is longer than [`FTP_LISTING_LINE`].
#[must_use]
pub fn ftp_listing(bytes: &[u8], now: std::time::SystemTime) -> Option<FtpListing> {
    let read = crate::file_transfer::ftp::listing_in(bytes, now)?;
    Some(FtpListing {
        lines: read.lines,
        items: read.items.into_iter().map(FtpEntry::from).collect(),
        skipped: read.skipped,
        facts: read.facts.into_iter().map(FtpEntry::from).collect(),
    })
}

/// `document` parsed by `Core\Xml`'s strict reader, or the sentence saying what
/// is not well-formed about it.
///
/// # Errors
///
/// A document that is not well-formed.
pub fn xml(document: &str) -> Result<(), String> {
    crate::xml::parse(document).map(drop)
}

/// How many codecs `Core\Compress` decodes, which [`decompress`] numbers from 0.
pub const CODECS: u8 = 5;

/// `data` decoded under codec number `codec` (modulo [`CODECS`]), refused past
/// `bytes` octets of output or `ratio` octets per input octet.
#[must_use]
pub fn decompress(codec: u8, data: &[u8], bytes: u64, ratio: u64) -> Option<Vec<u8>> {
    use crate::compress::{Bound, Codec, decompress_within};
    let codec = match codec % CODECS {
        0 => Codec::Gzip,
        1 => Codec::Zlib,
        2 => Codec::Deflate,
        3 => Codec::Brotli,
        _ => Codec::Zstd,
    };
    decompress_within(codec, data, Bound { bytes, ratio }, "fuzz").ok()
}

/// `raw` read as `Core\Mail\Message::parse` reads it. The result is the new instance, owned.
#[must_use]
pub fn mail_parse(raw: &[u8]) -> Owned {
    #[expect(
        unsafe_code,
        reason = "`message_of` gives a new instance with one reference its caller owns"
    )]
    // SAFETY: as the reason says, and nothing else has the value.
    unsafe {
        Owned::adopt(crate::mail::receive::message_of(raw))
    }
}

/// What the bodies of a received mail came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MailParts {
    /// The text body.
    pub text: Option<String>,
    /// The HTML body.
    pub html: Option<String>,
    /// Each attachment's name and bytes, in order.
    pub files: Vec<(Option<String>, Vec<u8>)>,
}

/// The bodies and attachments `Core\Mail\Message::parse` reads out of `raw`.
#[must_use]
pub fn mail_parts(raw: &[u8]) -> MailParts {
    let mut parsed = crate::mail::receive::parse(raw);
    MailParts {
        text: parsed.text.take(),
        html: parsed.html.take(),
        files: std::mem::take(&mut parsed.attachments)
            .into_iter()
            .map(|file| (file.name, file.data))
            .collect(),
    }
}

/// `text` read by `pattern` as `Core\Time\DateTime::parse` reads it in UTC:
/// the time written again by the same pattern, and in full. `None` where the
/// pattern or the text is refused.
#[must_use]
pub fn datetime_read(text: &str, pattern: &str) -> Option<(String, String)> {
    let pieces = crate::cldr::compiled(pattern, false).ok()?;
    crate::cldr::civil_fields_only(&pieces).ok()?;
    let at = crate::cldr::read(&pieces, text, &jiff::tz::TimeZone::UTC).ok()?;
    Some((crate::cldr::render(&pieces, &at), at.to_string()))
}

/// `text` read by `pattern` as `Core\Time\Date::parse` reads it: the date
/// written again by the same pattern, and in full. `None` where the pattern or
/// the text is refused.
#[must_use]
pub fn date_read(text: &str, pattern: &str) -> Option<(String, String)> {
    let pieces = crate::cldr::compiled(pattern, false).ok()?;
    crate::cldr::date_parse_fields_only(&pieces).ok()?;
    let date = crate::cldr::read_date(&pieces, text).ok()?;
    let midnight = date.to_datetime(jiff::civil::Time::midnight());
    Some((crate::cldr::render_utc(&pieces, midnight), date.to_string()))
}

/// The media type `Core\Mime::detect` finds for `data`.
#[must_use]
pub fn mime_detected(data: &[u8]) -> &'static str {
    crate::mime::detect_media(data).media_type()
}

/// How many octets from the start of its source `Core\Mime::detect` reads.
pub const MIME_DETECT_PREFIX: usize = crate::mime::DETECT_PREFIX;

/// The bounds `Core\Mail\Message::parse` reads within: nesting, parts, and header lines per
/// part.
pub const MAIL_PARSE_BOUNDS: (usize, usize, usize) = (
    crate::mail::receive::MAX_DEPTH,
    crate::mail::receive::MAX_PARTS,
    crate::mail::receive::MAX_HEADERS,
);

/// `text` rendered to HTML as `Core\Markdown::toHtml` renders it.
///
/// # Panics
///
/// Never outside a request: only a request's memory limit stops a render.
#[must_use]
pub fn markdown(text: &str) -> String {
    crate::markdown::rendered(text, r"Core\Markdown::toHtml").expect("no memory limit")
}

/// `html` written as Markdown, as `Core\Markdown::fromHtml` writes it.
///
/// # Panics
///
/// Never outside a request: only a request's memory limit stops it.
#[must_use]
pub fn from_html(html: &str) -> String {
    crate::markdown::from_html_text(html).expect("no memory limit")
}

/// Whether `text` holds raw HTML, which `Core\Markdown::toHtml` passes
/// through the sanitizer and `Core\Markdown::fromHtml` may write another way.
#[must_use]
pub fn markdown_has_raw_html(text: &str) -> bool {
    crate::markdown::has_raw_html(text)
}

/// How many bytes of output a Markdown document may add beyond its own
/// length (`rule:core-classes/markdown-cost`).
pub const MARKDOWN_ADDED_OUTPUT: usize = crate::markdown::ADDED_OUTPUT_SLACK;

/// `text` rendered as `Core\Markdown::toHtmlEach` renders a file read
/// `piece` bytes at a time: one HTML string per block group.
///
/// # Panics
///
/// Never outside a request: `text` is UTF-8, and only a request's memory
/// limit stops a render.
#[must_use]
pub fn markdown_groups(text: &str, piece: usize) -> Vec<String> {
    crate::markdown::grouped_in(text.as_bytes(), piece).expect("UTF-8 and no memory limit")
}

/// `text` pushed into a `Core\Markdown\Live` `piece` bytes at a time: each
/// push's finished part and open part, and what `finish()` returns.
///
/// # Panics
///
/// Never outside a request: only a request's memory limit stops a render.
#[must_use]
pub fn markdown_live(text: &str, piece: usize) -> (Vec<(String, String)>, String) {
    crate::markdown::live_in(text, piece).expect("no memory limit")
}

/// Whether `Core\Markdown` writes `url` into a link or an image: the
/// sanitizer's check over the URL as it is and over it percent-decoded.
#[must_use]
pub fn markdown_url_allowed(url: &str) -> bool {
    crate::markdown::url_allowed(url)
}

/// `html` sanitized, with each element's attributes in order of name, each run
/// of CSS white space (spaces, tabs and line breaks) as one space, and none
/// between two tags. A `<br>` at either end of an inline element is moved out
/// of it, and so is white space at either end of one. An inline element other
/// than a link left empty is dropped, and so is an empty paragraph and one
/// `<br>` alone at the end of a block after content, since a browser draws
/// all of these the same. The space at either end of a line
/// goes, as CSS drops it, also where inline tags stand between it and the
/// `<br>` or block tag. Two renderings that differ only in how
/// they lay out their whitespace, attributes and breaks give the same string.
/// The sanitized answer is the one
/// [`html_sanitized`] gives, which a second parse builds again, so an `li`
/// that foster parenting moved into another is compared where it ends up.
#[must_use]
pub fn html_meaning(html: &str) -> String {
    use crate::html::{parse_in_page, rebuilt, source};
    let mut tree = rebuilt(&parse_in_page(&html_sanitized(html)));
    breaks_hoisted(&mut tree);
    let mut work = vec![&mut tree];
    while let Some(node) = work.pop() {
        node.attributes.sort();
        work.extend(node.children.iter_mut());
    }
    let sanitized = source(&tree);
    let mut out = String::with_capacity(sanitized.len());
    for ch in sanitized.chars() {
        let ch = if matches!(ch, '\t' | '\n' | '\r') {
            ' '
        } else {
            ch
        };
        if !(ch == ' ' && out.ends_with(' ')) {
            out.push(ch);
        }
    }
    line_ends_trimmed(&out.trim().replace("> <", "><"))
}

/// The name of the tag `piece` is, or `None` when it is text.
fn tag_name(piece: &str) -> Option<&str> {
    let inner = piece.strip_prefix('<')?.trim_start_matches('/');
    let end = inner
        .find(|ch: char| !ch.is_ascii_alphanumeric())
        .unwrap_or(inner.len());
    Some(&inner[..end])
}

/// The elements whose tags start or end a line. `pre` is not one, because a
/// browser keeps the white space in it.
const LINE_EDGES: [&str; 21] = [
    "br",
    "p",
    "div",
    "li",
    "ul",
    "ol",
    "blockquote",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "table",
    "tr",
    "td",
    "th",
    "dl",
    "dt",
    "dd",
    "hr",
];

/// Whether `pieces`, walked in their order, reach the edge of a line across
/// the tags of inline elements alone.
fn reaches_break<'a>(mut pieces: impl Iterator<Item = &'a &'a str>) -> bool {
    pieces
        .find(|piece| tag_name(piece).is_none_or(|name| !INLINE.contains(&name)))
        .and_then(|piece| tag_name(piece))
        .is_some_and(|name| LINE_EDGES.contains(&name))
}

/// `html` with the space at either end of a line removed. A line ends at a
/// `<br>` or a tag in [`LINE_EDGES`], and CSS drops the white space at either
/// end of a line, also where an inline element's tag stands between the space
/// and that tag. `html` is
/// [`source`](crate::html::source)'s output with each run of white space one
/// space, so a `<` outside an attribute's quotes always starts a tag.
fn line_ends_trimmed(html: &str) -> String {
    // Each piece is a tag or the text between two tags.
    let mut pieces: Vec<&str> = Vec::new();
    let mut start = 0;
    let mut quoted = false;
    for (at, ch) in html.char_indices() {
        match ch {
            '<' if !quoted && at > start => {
                pieces.push(&html[start..at]);
                start = at;
            }
            '"' if html[start..].starts_with('<') => quoted = !quoted,
            '>' if !quoted && html[start..].starts_with('<') => {
                pieces.push(&html[start..=at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    if start < html.len() {
        pieces.push(&html[start..]);
    }
    let mut out = String::with_capacity(html.len());
    for (at, piece) in pieces.iter().enumerate() {
        if piece.starts_with('<') {
            out.push_str(piece);
            continue;
        }
        let mut text: &str = piece;
        if reaches_break(pieces[..at].iter().rev()) {
            text = text.trim_start_matches(' ');
        }
        if reaches_break(pieces[at + 1..].iter()) {
            text = text.trim_end_matches(' ');
        }
        out.push_str(text);
    }
    out
}

/// The inline elements [`breaks_hoisted`] moves a `<br>` out of.
const INLINE: [&str; 14] = [
    "a", "em", "i", "strong", "b", "del", "s", "sup", "sub", "kbd", "mark", "ins", "u", "span",
];

/// How many of `nodes`, from the first, are `<br>`s and the white space
/// between them, up to and with the last `<br>` of that run.
fn breaks_at_edge<'a>(nodes: impl Iterator<Item = &'a crate::xml::Parsed>) -> usize {
    use crate::xml::Kind;
    let mut count = 0;
    for (at, node) in nodes.enumerate() {
        if node.kind == Kind::Element && node.name == "br" {
            count = at + 1;
        } else if !(node.kind == Kind::Text && node.text.chars().all(css_space)) {
            break;
        }
    }
    count
}

/// Whether `ch` is CSS white space. A form feed is not, as `fromHtml` reads it.
fn css_space(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\n' | '\r')
}

/// A text node of one space.
fn space() -> crate::xml::Parsed {
    let mut node = crate::xml::Parsed::new(crate::xml::Kind::Text);
    node.text.push(' ');
    node
}

/// Moves each `<br>` at either end of an inline element in `node` out of the
/// element, with the white space between two of them, children first. White
/// space at either end of an inline element moves out of it as one space, and
/// an inline element other than a link left empty is dropped. A paragraph
/// with nothing in it but white space is dropped too: a browser shows nothing
/// for it, and `fromHtml` writes it as nothing
/// (`rule:core-classes/markdown-from-html`). So is one `<br>` alone at the end
/// of a block with content before it, which shows no line and which
/// `fromHtml` drops. The tree is at most 512 elements deep, which bounds the
/// recursion.
fn breaks_hoisted(node: &mut crate::xml::Parsed) {
    use crate::xml::Kind;
    for child in &mut node.children {
        breaks_hoisted(child);
    }
    let mut out = Vec::with_capacity(node.children.len());
    for mut child in std::mem::take(&mut node.children) {
        if child.kind == Kind::Element
            && child.name == "p"
            && child
                .children
                .iter()
                .all(|node| node.kind == Kind::Text && node.text.chars().all(css_space))
        {
            continue;
        }
        if child.kind != Kind::Element || !INLINE.contains(&child.name.as_str()) {
            out.push(child);
            continue;
        }
        let lead = breaks_at_edge(child.children.iter());
        out.extend(child.children.drain(..lead));
        let trail = breaks_at_edge(child.children.iter().rev());
        let mut after: Vec<_> = child
            .children
            .drain(child.children.len() - trail..)
            .collect();
        // The end goes first, so text of white space alone moves after the
        // element, where `fromHtml` writes it.
        if let Some(last) = child.children.last_mut()
            && last.kind == Kind::Text
            && last.text.ends_with(css_space)
        {
            last.text = last.text.trim_end_matches(css_space).to_owned();
            after.insert(0, space());
        }
        if let Some(first) = child.children.first_mut()
            && first.kind == Kind::Text
            && first.text.starts_with(css_space)
        {
            first.text = first.text.trim_start_matches(css_space).to_owned();
            out.push(space());
        }
        child
            .children
            .retain(|node| node.kind != Kind::Text || !node.text.is_empty());
        if !child.children.is_empty() || child.name == "a" {
            out.push(child);
        }
        out.extend(after);
    }
    // One break alone at the end of a block, with content before it, shows no
    // line, and `fromHtml` writes it as nothing. Two or more show a line. The
    // run of breaks ends at the first node that is not one or white space.
    if node.kind == Kind::Element && !INLINE.contains(&node.name.as_str()) {
        let edge = breaks_at_edge(out.iter().rev());
        let (before, run) = out.split_at(out.len() - edge);
        let breaks = run.iter().filter(|node| node.kind == Kind::Element).count();
        let content = before
            .iter()
            .any(|node| !(node.kind == Kind::Text && node.text.chars().all(css_space)));
        if breaks == 1 && content {
            out.truncate(out.len() - edge);
        }
    }
    node.children = out;
}

/// [`markdown`]'s HTML, and the work it cost: the engine's steps
/// (`pulldown_cmark::steps`) plus one per byte of HTML written. The count is
/// `None` in a build without debug assertions, which counts nothing.
#[must_use]
pub fn markdown_counting_steps(text: &str) -> (String, Option<u64>) {
    let before = pulldown_cmark::steps::taken();
    let html = markdown(text);
    let steps = pulldown_cmark::steps::taken()
        .zip(before)
        .map(|(after, before)| after - before + html.len() as u64);
    (html, steps)
}

/// `html` parsed and rebuilt as `Core\Html::sanitize` does it, and written out.
#[must_use]
pub fn html_sanitized(html: &str) -> String {
    crate::html::settled(html, false, "html_sanitized").expect("no memory limit outside a request")
}

/// The most bytes of formatting elements one parse of [`html_sanitized`] copies
/// for a document of `len` bytes.
#[must_use]
pub const fn html_most_copied(len: usize) -> usize {
    crate::html::most_copied(len)
}

/// One element of a parsed page: its tag name, and each attribute's name and
/// decoded value.
pub type HtmlElement = (String, Vec<(String, String)>);

/// Every element a browser builds from `html`, in document order.
#[must_use]
pub fn html_elements(html: &str) -> Vec<HtmlElement> {
    let tree = crate::html::parse(html);
    let mut out = Vec::new();
    let mut work = vec![&tree];
    while let Some(node) = work.pop() {
        if node.kind == crate::xml::Kind::Element {
            out.push((node.name.clone(), node.attributes.clone()));
        }
        work.extend(node.children.iter().rev());
    }
    out
}

/// How many elements may be open at once while a page is parsed.
pub const HTML_MAX_OPEN: usize = crate::html::OPEN_ELEMENTS_CAP;

/// `html` parsed and written out with every text node removed, so only its
/// tags and their attributes are left. A search of it finds markup and never
/// the text a document shows. An attribute's value is text too, and the
/// serializer writes its `<` and `>` as they are, so they are written as `&lt;`
/// and `&gt;` here: `alt="<b>"` holds no `<b>` to find.
#[must_use]
pub fn html_tags(html: &str) -> String {
    use crate::html::{parse, source};
    use crate::xml::Kind;
    let mut tree = parse(html);
    let mut work = vec![&mut tree];
    while let Some(node) = work.pop() {
        node.children.retain(|child| child.kind != Kind::Text);
        for (_, value) in &mut node.attributes {
            *value = value.replace('<', "\u{1}lt;").replace('>', "\u{1}gt;");
        }
        work.extend(node.children.iter_mut());
    }
    source(&tree).replace('\u{1}', "&")
}

/// One token `Core\Json`'s reader gave, or `serde_json` visited, in a form two
/// reads can be compared in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JsonToken {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// An integer that fits `i64`.
    Int(i64),
    /// A positive integer past `i64::MAX` that fits `u64`.
    Uint(u64),
    /// A float, by its bits, so `-0.0` and `0.0` differ.
    Float(u64),
    /// An integer literal past both: its sign, digit count and leading digits.
    Big(bool, usize, String),
    /// A string value.
    Str(String),
    /// An object key.
    Key(String),
    /// `[`.
    StartArray,
    /// `]`.
    EndArray,
    /// `{`.
    StartObject,
    /// `}`.
    EndObject,
}

/// Every token one read gave, in order, and the error that ended it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsonRead {
    /// The tokens before the end or the error.
    pub tokens: Vec<JsonToken>,
    /// The error's message, with its line and column.
    pub error: Option<String>,
}

/// `bytes` read by `Core\Json`'s reader at the deepest `maximumDepth`, as one text,
/// or in chunks of `chunk` bytes.
#[must_use]
pub fn json_read(bytes: &[u8], chunk: Option<usize>) -> JsonRead {
    use crate::json::reader::{Cut, Reader, Text};
    let max = u32::try_from(crate::json::DEPTH_CEILING).unwrap_or(u32::MAX);
    match chunk {
        None => tokens_of(Reader::new(Text(bytes), max)),
        Some(size) => tokens_of(Reader::new(Cut::new(bytes, size), max)),
    }
}

/// Every event `reader` gives, to the end or to its error.
pub(crate) fn tokens_of<S: crate::json::reader::Source>(
    mut reader: crate::json::reader::Reader<S>,
) -> JsonRead {
    use crate::json::reader::{Event, Number};
    let mut tokens = Vec::new();
    loop {
        let token = match reader.next() {
            Ok(None) => {
                return JsonRead {
                    tokens,
                    error: None,
                };
            }
            Err(why) => {
                return JsonRead {
                    tokens,
                    error: Some(why.to_string()),
                };
            }
            Ok(Some(event)) => match event {
                Event::Null => JsonToken::Null,
                Event::Bool(value) => JsonToken::Bool(value),
                Event::Number(Number::Int(value)) => JsonToken::Int(value),
                Event::Number(Number::Uint(value)) => JsonToken::Uint(value),
                Event::Number(Number::Float(value)) => JsonToken::Float(value.to_bits()),
                Event::Number(Number::Big {
                    negative, digits, ..
                }) => JsonToken::Big(negative, digits.count(), digits.to_string()),
                Event::Str(text) => JsonToken::Str(text.to_owned()),
                Event::Key(text) => JsonToken::Key(text.to_owned()),
                Event::StartArray => JsonToken::StartArray,
                Event::EndArray => JsonToken::EndArray,
                Event::StartObject => JsonToken::StartObject,
                Event::EndObject => JsonToken::EndObject,
            },
        };
        tokens.push(token);
    }
}

/// `bytes` read by `serde_json::from_slice`, which is the oracle `Core\Json`'s
/// reader is compared with. The crate keeps its own depth limit of 128.
#[must_use]
pub fn json_oracle(bytes: &[u8]) -> JsonRead {
    use serde::de::DeserializeSeed;
    let mut tokens = Vec::new();
    let mut parser = serde_json::Deserializer::from_slice(bytes);
    let read = Record(&mut tokens)
        .deserialize(&mut parser)
        .and_then(|()| parser.end());
    JsonRead {
        tokens,
        error: read.err().map(|why| why.to_string()),
    }
}

/// The oracle's visitor: it writes each token it is given into the list.
struct Record<'a>(&'a mut Vec<JsonToken>);

impl<'de> serde::de::DeserializeSeed<'de> for Record<'_> {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, parser: D) -> Result<(), D::Error> {
        parser.deserialize_any(self)
    }
}

impl<'de> serde::de::Visitor<'de> for Record<'_> {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_unit<E>(self) -> Result<(), E> {
        self.0.push(JsonToken::Null);
        Ok(())
    }

    fn visit_bool<E>(self, value: bool) -> Result<(), E> {
        self.0.push(JsonToken::Bool(value));
        Ok(())
    }

    fn visit_i64<E>(self, value: i64) -> Result<(), E> {
        self.0.push(JsonToken::Int(value));
        Ok(())
    }

    fn visit_u64<E>(self, value: u64) -> Result<(), E> {
        self.0
            .push(i64::try_from(value).map_or(JsonToken::Uint(value), JsonToken::Int));
        Ok(())
    }

    fn visit_f64<E>(self, value: f64) -> Result<(), E> {
        self.0.push(JsonToken::Float(value.to_bits()));
        Ok(())
    }

    fn visit_str<E>(self, value: &str) -> Result<(), E> {
        self.0.push(JsonToken::Str(value.to_owned()));
        Ok(())
    }

    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        self.0.push(JsonToken::StartArray);
        while seq.next_element_seed(Record(&mut *self.0))?.is_some() {}
        self.0.push(JsonToken::EndArray);
        Ok(())
    }

    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        self.0.push(JsonToken::StartObject);
        while map.next_key_seed(KeyRecord(&mut *self.0))?.is_some() {
            map.next_value_seed(Record(&mut *self.0))?;
        }
        self.0.push(JsonToken::EndObject);
        Ok(())
    }
}

/// The oracle's visitor for an object key.
struct KeyRecord<'a>(&'a mut Vec<JsonToken>);

impl<'de> serde::de::DeserializeSeed<'de> for KeyRecord<'_> {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, parser: D) -> Result<(), D::Error> {
        parser.deserialize_any(self)
    }
}

impl<'de> serde::de::Visitor<'de> for KeyRecord<'_> {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a key")
    }

    fn visit_str<E>(self, value: &str) -> Result<(), E> {
        self.0.push(JsonToken::Key(value.to_owned()));
        Ok(())
    }
}

/// Where `Core\Json`'s reader and `serde_json` read `bytes` differently, or
/// `None` where they agree.
///
/// They agree when both give the same tokens and the same error text. Two
/// differences are named exceptions. The oracle's own depth limit of 128
/// stops it where the reader goes on. An integer literal past `u64::MAX` or
/// below `i64::MIN` is a float to the oracle, or "number out of range" once
/// it passes `f64::MAX`, and the reader gives it as a big integer.
#[must_use]
pub fn json_reader_disagreement(bytes: &[u8]) -> Option<String> {
    let read = json_read(bytes, None);
    let oracle = json_oracle(bytes);
    if oracle
        .error
        .as_deref()
        .is_some_and(|why| why.starts_with("recursion limit exceeded"))
    {
        let shared = oracle.tokens.len().min(read.tokens.len());
        return same_tokens(&read.tokens[..shared], &oracle.tokens[..shared]);
    }
    if oracle
        .error
        .as_deref()
        .is_some_and(|why| why.starts_with("number out of range"))
        && matches!(
            read.tokens.get(oracle.tokens.len()),
            Some(JsonToken::Big(..))
        )
    {
        return same_tokens(&read.tokens[..oracle.tokens.len()], &oracle.tokens);
    }
    if read.tokens.len() != oracle.tokens.len() || read.error != oracle.error {
        return Some(format!(
            "the reader gave {} tokens and {:?}, the oracle {} tokens and {:?}",
            read.tokens.len(),
            read.error,
            oracle.tokens.len(),
            oracle.error
        ));
    }
    same_tokens(&read.tokens, &oracle.tokens)
}

/// The first place two lists of the same length differ. A big integer from
/// the reader matches any float from the oracle.
fn same_tokens(read: &[JsonToken], oracle: &[JsonToken]) -> Option<String> {
    read.iter()
        .zip(oracle)
        .position(|pair| match pair {
            (JsonToken::Big(..), JsonToken::Float(_)) => false,
            (mine, theirs) => mine != theirs,
        })
        .map(|at| {
            format!(
                "token {at}: the reader gave {:?}, the oracle {:?}",
                read[at], oracle[at]
            )
        })
}
