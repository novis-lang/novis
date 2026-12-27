//! `Core\Mail\Message` — a received message, read once into its headers, its two bodies and its
//! attachments (`rule:core-classes/mail-receive`).
//!
//! [`parse`] reads the bytes with `mail-parser` and copies what a program can ask for into the
//! instance's slots, so the parse runs once per message and every reader is a slot read. The
//! program sees Novis types only: text, `bytes`, `Core\Mail\Address`, `Core\Time\DateTime` and
//! `Core\Mail\Attachment`.
//!
//! **One entry point reads every form of one mail.** An RFC 5322 message is the common one. Bytes
//! that start with the compound file signature are an Outlook `.msg` or `.oft` file, and a
//! `winmail.dat` part is replaced by the files and body inside it; both are read into the same
//! slots (`rule:core-classes/mail-outlook`). An opaque S/MIME signed part is opened and its content
//! replaces it, and a uuencoded block in a plain-text body becomes an attachment. Each of these
//! routes from [`parse`] to a module of its own beside this one, and an `.eml` that uses none of
//! them pays one 8-byte compare and one type check per part.
//!
//! **It never throws on a malformed message.** A program that reads a mailbox must reach every
//! message in it, so a missing header is `null` or an empty array, an undecodable part is
//! skipped, and bytes with no header at all are an empty message whose `raw()` is those bytes.
//!
//! **Every text it returns is `tainted`**, because somebody outside the program wrote all of it.
//! `html()` is a `tainted` string and never `Core\Html\Markup`, so a page shows it only through
//! `Core\Html::sanitize`.
//!
//! **A received file name is repaired, not refused.** [`file_name`] keeps the last path segment
//! and removes the control characters, as `Core\Zip` judges an entry name by its segments. A
//! name with nothing left is `null`. Refusing would leave the program unable to read the other
//! parts of a message it did not write.
//!
//! **Three bounds, each counted before the parse descends:** [`MAX_DEPTH`] levels of nesting
//! and [`MAX_PARTS`] parts, which `mail-parser` itself stops at, and [`MAX_HEADERS`] header
//! lines per part, which this module reads no further than. The depth is one count, shared by
//! nested MIME, each opened S/MIME layer and each embedded `.msg`, and uuencoded blocks count as
//! parts. A part past a bound is skipped, and the message keeps what came before it. One header
//! gives at most [`MAX_LIST`] addresses or ids, because each one read is a Novis value many times
//! the size of its bytes.
//!
//! **What is read as a value, and what is `null`.** A received address has one `@`, a local part
//! and a domain, and no space or control character; any other mailbox is left out of its list.
//! `Message-ID` is the first id the header gives. A `Date` is `null` unless its year is 1900 to
//! 3000, its zone is `+hhmm` or `-hhmm` with an hour under 24 and a minute under 60 (or a zone
//! name), and the calendar has that day and time.
//!
//! **What it spends** (`rule:programs/memory-priority`): the raw bytes, kept for `raw()`, and the
//! decoded headers, bodies and attachments beside them, so about twice the message, and about 2
//! to 3 times the file for a `.msg` or `winmail.dat`, charged to the request and freed with the
//! instance's last reference. Nothing runs for a program that never calls `parse`.

use mail_parser::{
    HeaderForm, MessageParser, MessagePart, MessageRef, PartFlags, PartKind, PartRole,
};
use nvs_runtime::budget::affords;
use nvs_runtime::{Ctx, Fault, NvsArray, NvsStr, Value};

use crate::registry::{
    ClassDoc, CoreClass, CoreMethod, CoreTy, MethodDoc, ParamDoc, Qual, TextOrigin,
};

/// The name of the class.
pub(crate) const MESSAGE_NAME: &str = r"Core\Mail\Message";

/// The most containers a part is nested in, the message itself included.
pub(crate) const MAX_DEPTH: usize = 16;

/// The most parts a message is read into, every nested message's included.
pub(crate) const MAX_PARTS: usize = 1_000;

/// The most header lines read from one part. A line past it is not read.
pub(crate) const MAX_HEADERS: usize = 1_000;

/// The most addresses read from one address header, and the most ids from one id header.
pub(crate) const MAX_LIST: usize = if cfg!(miri) { 100 } else { 1_000 };

/// The slots, in order. [`parse`] fills each, and each reader returns one.
const SLOTS: &[&str] = &[
    "messageId",
    "from",
    "to",
    "cc",
    "replyTo",
    "subject",
    "date",
    "headerNames",
    "headerValues",
    "inReplyTo",
    "references",
    "text",
    "html",
    "attachments",
    "raw",
    "kind",
    "answers",
    "report",
    "bounceTag",
    "uid",
];

/// The index of the slot `name` in [`SLOTS`].
const fn slot_of(name: &str) -> usize {
    let mut at = 0;
    while at < SLOTS.len() {
        if const_eq(SLOTS[at], name) {
            return at;
        }
        at += 1;
    }
    panic!("no such slot");
}

/// `a == b`, in a `const fn`.
const fn const_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut at = 0;
    while at < a.len() {
        if a[at] != b[at] {
            return false;
        }
        at += 1;
    }
    true
}

/// The slot `header` reads the lowercased names from.
const HEADER_NAMES: usize = slot_of("headerNames");
/// The slot `header` reads the decoded values from, one for each name.
const HEADER_VALUES: usize = slot_of("headerValues");

/// What `parse` reads: the raw message as `bytes` or a `string`, `tainted` included.
const RAW: CoreTy = CoreTy::Union(&[CoreTy::Text(Qual::Neutral), CoreTy::Blob(Qual::Neutral)]);

/// An address list reader's type.
const ADDRESSES: CoreTy = CoreTy::Array(&CoreTy::Instance(super::ADDRESS_NAME));

/// One reader: no parameter, its slot, and text that is always `tainted`.
const fn reader(
    name: &'static str,
    return_ty: CoreTy,
    symbol: &'static str,
    doc: &'static MethodDoc,
) -> CoreMethod {
    CoreMethod {
        name,
        names: &[],
        params: &[],
        defaults: &[],
        return_ty,
        text: TextOrigin::Source.on(&return_ty),
        symbol,
        doc: Some(doc),
    }
}

/// `Core\Mail\Message` — one received message.
// rank: 884
pub(crate) const MESSAGE: CoreClass = CoreClass {
    properties: &[],
    name: MESSAGE_NAME,
    doc: Some(&CARD),
    methods: &[CoreMethod {
        name: "parse",
        names: &["raw"],
        params: &[RAW],
        defaults: &[],
        return_ty: CoreTy::Instance(MESSAGE_NAME),
        text: TextOrigin::Unmarked,
        symbol: "nvs_core_mail_message_parse",
        doc: Some(&PARSE_DOC),
    }],
    instance: &[
        reader(
            "messageId",
            CoreTy::Nullable(&CoreTy::Str),
            "nvs_core_mail_message_message_id",
            &MESSAGE_ID_DOC,
        ),
        reader(
            "from",
            CoreTy::Nullable(&CoreTy::Instance(super::ADDRESS_NAME)),
            "nvs_core_mail_message_from",
            &FROM_DOC,
        ),
        reader("to", ADDRESSES, "nvs_core_mail_message_to", &TO_DOC),
        reader("cc", ADDRESSES, "nvs_core_mail_message_cc", &CC_DOC),
        reader(
            "replyTo",
            ADDRESSES,
            "nvs_core_mail_message_reply_to",
            &REPLY_TO_DOC,
        ),
        reader(
            "subject",
            CoreTy::Str,
            "nvs_core_mail_message_subject",
            &SUBJECT_DOC,
        ),
        reader(
            "date",
            CoreTy::Nullable(&CoreTy::Instance(crate::time::DATETIME_NAME)),
            "nvs_core_mail_message_date",
            &DATE_DOC,
        ),
        CoreMethod {
            name: "header",
            names: &["name"],
            params: &[CoreTy::Text(Qual::Neutral)],
            defaults: &[],
            return_ty: CoreTy::Array(&CoreTy::Str),
            text: TextOrigin::Source,
            symbol: "nvs_core_mail_message_header",
            doc: Some(&HEADER_DOC),
        },
        reader(
            "inReplyTo",
            CoreTy::Nullable(&CoreTy::Str),
            "nvs_core_mail_message_in_reply_to",
            &IN_REPLY_TO_DOC,
        ),
        reader(
            "references",
            CoreTy::Array(&CoreTy::Str),
            "nvs_core_mail_message_references",
            &REFERENCES_DOC,
        ),
        reader(
            "text",
            CoreTy::Nullable(&CoreTy::Str),
            "nvs_core_mail_message_text",
            &TEXT_DOC,
        ),
        reader(
            "html",
            CoreTy::Nullable(&CoreTy::Str),
            "nvs_core_mail_message_html",
            &HTML_DOC,
        ),
        reader(
            "attachments",
            CoreTy::Array(&CoreTy::Instance(super::ATTACHMENT_NAME)),
            "nvs_core_mail_message_attachments",
            &ATTACHMENTS_DOC,
        ),
        reader("raw", CoreTy::Bytes, "nvs_core_mail_message_raw", &RAW_DOC),
        reader(
            "kind",
            CoreTy::Enum(classify::KIND_NAME),
            "nvs_core_mail_message_kind",
            &KIND_DOC,
        ),
        reader(
            "answers",
            CoreTy::Nullable(&CoreTy::Str),
            "nvs_core_mail_message_answers",
            &ANSWERS_DOC,
        ),
        reader(
            "report",
            CoreTy::Nullable(&CoreTy::Instance(classify::REPORT_NAME)),
            "nvs_core_mail_message_report",
            &REPORT_DOC,
        ),
        reader(
            "bounceTag",
            CoreTy::Nullable(&CoreTy::Str),
            "nvs_core_mail_message_bounce_tag",
            &BOUNCE_TAG_DOC,
        ),
        reader(
            "uid",
            CoreTy::Nullable(&CoreTy::Int),
            "nvs_core_mail_message_uid",
            &UID_DOC,
        ),
    ],
    slots: SLOTS,
    constants: &[],
};

/// The slot types, for `crate::instance`'s table: [`SLOTS`]' order.
pub(crate) const SLOT_TYPES: &[CoreTy] = &[
    CoreTy::Nullable(&CoreTy::Str),
    CoreTy::Nullable(&CoreTy::Instance(super::ADDRESS_NAME)),
    ADDRESSES,
    ADDRESSES,
    ADDRESSES,
    CoreTy::Str,
    CoreTy::Nullable(&CoreTy::Instance(crate::time::DATETIME_NAME)),
    CoreTy::Array(&CoreTy::Str),
    CoreTy::Array(&CoreTy::Str),
    CoreTy::Nullable(&CoreTy::Str),
    CoreTy::Array(&CoreTy::Str),
    CoreTy::Nullable(&CoreTy::Str),
    CoreTy::Nullable(&CoreTy::Str),
    CoreTy::Array(&CoreTy::Instance(super::ATTACHMENT_NAME)),
    CoreTy::Bytes,
    CoreTy::Enum(classify::KIND_NAME),
    CoreTy::Nullable(&CoreTy::Str),
    CoreTy::Nullable(&CoreTy::Instance(classify::REPORT_NAME)),
    CoreTy::Nullable(&CoreTy::Str),
    CoreTy::Nullable(&CoreTy::Int),
];

/// The class card — `rule:core-api/reference-card`.
const CARD: ClassDoc = ClassDoc {
    short: "A message that your program received, such as a reply or a bounce. \
            `Core\\Mail\\Message::parse` reads it from its raw bytes. Every text it returns is \
            `tainted`, because the sender wrote it.",
};

/// `parse`'s card.
const PARSE_DOC: MethodDoc = MethodDoc {
    short: "Reads a raw message, such as the content of an `.eml` file. It also reads an \
            Outlook `.msg` or `.oft` file into the same kind of message. A broken message is \
            not an error. A header that is missing is `null` or an empty array. A part (one \
            piece of a message, such as the text, the HTML or a file) that cannot be read is \
            skipped. A `winmail.dat` file in the message is replaced by the files inside it. \
            Some signed messages have their content inside a `smime.p7m` file. `parse` opens \
            that file and returns its content.",
    params: &[ParamDoc {
        name: "raw",
        desc: "The whole message, headers and body, as `bytes` or a `string`. For an Outlook \
               file, pass its bytes.",
        shape: &[],
    }],
    ret: "The message. Novis reads the first 16 levels of nesting and the first 1,000 parts, \
          and skips the rest. Only the first 1,000 header lines of a part are read.",
    errors: &[],
};

/// `messageId`'s card.
const MESSAGE_ID_DOC: MethodDoc = MethodDoc {
    short: "Returns the `Message-ID` header without its angle brackets, such as \
            `1f2e@example.com`.",
    params: &[],
    ret: "The message id, or `null` when the message has none.",
    errors: &[],
};

/// `from`'s card.
const FROM_DOC: MethodDoc = MethodDoc {
    short: "Returns the first address of the `From` header. The sender writes this header, so \
            it does not prove who sent the message.",
    params: &[],
    ret: "The address and its name, or `null` when the message has no `From` address.",
    errors: &[],
};

/// `to`'s card.
const TO_DOC: MethodDoc = MethodDoc {
    short: "Returns the addresses of the `To` header.",
    params: &[],
    ret: "One address for each recipient, in order. The array is empty when there are none.",
    errors: &[],
};

/// `cc`'s card.
const CC_DOC: MethodDoc = MethodDoc {
    short: "Returns the addresses of the `Cc` header.",
    params: &[],
    ret: "One address for each recipient, in order. The array is empty when there is none.",
    errors: &[],
};

/// `replyTo`'s card.
const REPLY_TO_DOC: MethodDoc = MethodDoc {
    short: "Returns the addresses of the `Reply-To` header. A reply goes to these addresses.",
    params: &[],
    ret: "The addresses, in order. The array is empty when the message has no `Reply-To`.",
    errors: &[],
};

/// `subject`'s card.
const SUBJECT_DOC: MethodDoc = MethodDoc {
    short: "Returns the subject. An encoded subject, such as `=?UTF-8?B?…?=`, is decoded.",
    params: &[],
    ret: "The subject, or an empty string when the message has none.",
    errors: &[],
};

/// `date`'s card.
const DATE_DOC: MethodDoc = MethodDoc {
    short: "Returns the `Date` header, in the time zone the sender wrote.",
    params: &[],
    ret: "The date, or `null` when the message has no date or the date cannot be read.",
    errors: &[],
};

/// `header`'s card.
const HEADER_DOC: MethodDoc = MethodDoc {
    short: "Returns every value of the header `$name`, decoded, in the order of the message.",
    params: &[ParamDoc {
        name: "name",
        desc: "The header name, such as `List-Id`. Upper and lower case are the same.",
        shape: &[],
    }],
    ret: "One string for each line of that header. The array is empty when there is none.",
    errors: &[],
};

/// `inReplyTo`'s card.
const IN_REPLY_TO_DOC: MethodDoc = MethodDoc {
    short: "Returns the message id in the `In-Reply-To` header, without its angle brackets. \
            A reply has this header. It is the id of the message that was answered.",
    params: &[],
    ret: "The message id, or `null` when the message has no `In-Reply-To`.",
    errors: &[],
};

/// `references`' card.
const REFERENCES_DOC: MethodDoc = MethodDoc {
    short: "Returns the message ids in the `References` header, without their angle brackets.",
    params: &[],
    ret: "The ids, oldest first. The array is empty when the message has none.",
    errors: &[],
};

/// `text`'s card.
const TEXT_DOC: MethodDoc = MethodDoc {
    short: "Returns the plain text body of the message. This is its first part of type \
            `text/plain`. A \
            uuencoded file in the text (a block from `begin` to `end`) is removed from it and is \
            an attachment. The result is tainted, because the sender wrote it.",
    params: &[],
    ret: "The text, or `null` when the message has no `text/plain` part. For an Outlook file, \
          it is the plain text body that Outlook saved, or `null`.",
    errors: &[],
};

/// `html`'s card.
const HTML_DOC: MethodDoc = MethodDoc {
    short: "Returns the HTML body of the message, as a `tainted` string. To show it on a page, \
            pass it to `Core\\Html::sanitize` first.",
    params: &[],
    ret: "The HTML, or `null` when the message has no HTML part. For an Outlook file, it is the \
          HTML body. Outlook sometimes saves the HTML inside a rich text (RTF) body instead, and \
          then it is that HTML.",
    errors: &[],
};

/// `attachments`' card.
const ATTACHMENTS_DOC: MethodDoc = MethodDoc {
    short: "Returns the files of the message and the images shown inside its HTML. The files \
            inside a `winmail.dat` file are listed in its place. An Outlook `.msg` file can \
            contain another mail. That mail is a `.msg` attachment, and `parse` can read it.",
    params: &[],
    ret: "One attachment for each file part, in order. A part is one piece of a message, such \
          as the text, the HTML or a file. The array is empty when there is none.",
    errors: &[],
};

/// `raw`'s card.
const RAW_DOC: MethodDoc = MethodDoc {
    short: "Returns the bytes exactly as `parse` read them. For an Outlook file, these are the \
            bytes of the `.msg` file.",
    params: &[],
    ret: "The raw bytes, as `tainted bytes`, because the sender wrote them.",
    errors: &[],
};

/// `kind`'s card.
const KIND_DOC: MethodDoc = MethodDoc {
    short: "Returns what the message is: a bounce, a delay, a complaint, an auto-reply, a reply \
            or something else. Only a delivery report is a bounce or a delay.",
    params: &[],
    ret: "A `Core\\Mail\\Message::Kind` case.",
    errors: &[],
};

/// `answers`' card.
const ANSWERS_DOC: MethodDoc = MethodDoc {
    short: "Returns the `Message-ID` of the mail this message is about, without angle brackets. \
            For a bounce, a delay or a complaint, it is the id of the returned message. \
            Otherwise it is `In-Reply-To`, then the last id in `References`.",
    params: &[],
    ret: "The id, or `null` when the message names none.",
    errors: &[],
};

/// `report`'s card.
const REPORT_DOC: MethodDoc = MethodDoc {
    short: "Returns the delivery report of a bounce or a delay, with the status of each \
            recipient.",
    params: &[],
    ret: "The report, or `null` when the message is not a delivery report.",
    errors: &[],
};

/// `bounceTag`'s card.
const BOUNCE_TAG_DOC: MethodDoc = MethodDoc {
    short: "Returns the tag after `+` in the address this message was sent to, such as \
            `order-42` for `bounces+order-42@example.com`. It is the tag that the `bounceTag` \
            option of `Core\\Mail::send` wrote. The address is read from `Delivered-To`, then \
            `X-Original-To`, then `To`.",
    params: &[],
    ret: "The tag, or `null` when no address has a valid tag.",
    errors: &[],
};

/// `uid`'s card.
const UID_DOC: MethodDoc = MethodDoc {
    short: "Returns the number of the message in its mailbox folder. `Core\\Imap\\Folder::fetch` \
            sets it. Pass it to the other methods of the folder.",
    params: &[],
    ret: "The UID, or `null` for a message that `parse` read.",
    errors: &[],
};

/// What [`parse`] read: owned Rust data, so the tests can check it without a value, and
/// [`built`] makes the instance from it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Parsed {
    /// The `Message-ID`, without angle brackets.
    pub message_id: Option<String>,
    /// The first `From` address.
    pub from: Option<Mailbox>,
    /// The `To` addresses.
    pub to: Vec<Mailbox>,
    /// The `Cc` addresses.
    pub cc: Vec<Mailbox>,
    /// The `Reply-To` addresses.
    pub reply_to: Vec<Mailbox>,
    /// The decoded subject, empty when there is none.
    pub subject: String,
    /// The `Date`: the civil time and its offset east of UTC in seconds.
    pub date: Option<(mail_parser::DateTime, i32)>,
    /// The root part's header lines, each a lowercased name and its decoded value.
    pub headers: Vec<(String, String)>,
    /// The first `In-Reply-To` id.
    pub in_reply_to: Option<String>,
    /// The `References` ids.
    pub references: Vec<String>,
    /// The first `text/plain` body part.
    pub text: Option<String>,
    /// The first `text/html` body part.
    pub html: Option<String>,
    /// The attachments and the inline parts.
    pub attachments: Vec<Received>,
    /// The kind, the ID it answers, the delivery report and the bounce tag.
    pub classified: classify::Classified,
}

/// One address of a received header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Mailbox {
    /// The address, as the header wrote it.
    pub address: String,
    /// The display name, empty when there is none.
    pub name: String,
}

/// One received attachment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Received {
    /// The file name, through [`file_name`].
    pub name: Option<String>,
    /// The media type, lowercased, or `application/octet-stream`.
    pub media_type: String,
    /// The decoded bytes.
    pub data: Vec<u8>,
    /// The Content-ID, without angle brackets.
    pub content_id: Option<String>,
}

/// [`parse`] for the request of `ctx`, which stops at the request's memory limit.
///
/// # Errors
///
/// The `FATAL` of [`nvs_runtime::Ctx::memory_breach`] where the message did not fit.
pub(crate) fn parse_within(ctx: &Ctx, raw: &[u8]) -> Result<Parsed, Fault> {
    let parsed = parse(raw);
    ctx.memory_breach().map_or(Ok(parsed), Err)
}

/// `raw` read into a [`Parsed`]. It never fails: bytes the parser cannot read at all are an
/// empty message. Bytes that start with the compound file signature are an Outlook `.msg` or
/// `.oft` file, which [`outlook::parsed`] reads.
///
/// Each table of the parser asks [`affords`] before it grows, and so does each copy [`bodied`]
/// makes. After a refusal the message is cut where it stands, and the refusal is kept for the
/// request's next poll. [`parse_within`] gives it as a fault.
pub(crate) fn parse(raw: &[u8]) -> Parsed {
    mail_parser::growth::with(affords, || read_message(raw))
}

/// The body of [`parse`].
fn read_message(raw: &[u8]) -> Parsed {
    if raw.starts_with(&outlook::SIGNATURE) {
        return cfb::growth::with(affords, || outlook::parsed(raw));
    }
    let Some(message) = mime_parser().parse(raw) else {
        return Parsed::default();
    };
    let root = message.root();
    let mut parsed = headed(&root);
    (parsed.text, parsed.html, parsed.attachments) = bodied(&root, 1);
    parsed.classified = classify::classified(
        Some(&root),
        &parsed.headers,
        parsed.in_reply_to.as_deref(),
        &parsed.references,
        &parsed.to,
    );
    parsed
}

/// The first `text/plain` body, the first `text/html` body and the attachments of `root`, nested
/// `depth` levels, each within the parser's bounds. A forwarded message is an attachment whose
/// bytes are the whole message it forwards.
///
/// A `winmail.dat` part is replaced by the files inside it, and its body fills the text and the
/// HTML only where `root` has none ([`tnef`]). A part [`tnef::read`] cannot read to its end stays
/// as it was.
///
/// An opaque S/MIME signed part is replaced in the same way by the MIME entity it signs
/// ([`smime`]), parsed one level deeper, and a part at [`MAX_DEPTH`] stays as it was. Each
/// uuencoded block in the text is cut out of it and becomes an attachment after the parts
/// ([`uuencode`]), and every file counts toward [`MAX_PARTS`].
///
/// Each layer is opened while the outer ones are in memory, so every copy asks [`affords`] first,
/// and no part is read after a refusal.
pub(crate) fn bodied(
    root: &MessageRef<'_>,
    depth: usize,
) -> (Option<String>, Option<String>, Vec<Received>) {
    let within = |part: &MessagePart<'_>| !part.flags().contains(PartFlags::LIMIT_REACHED);
    let mut text = root
        .text_body()
        .filter(within)
        .find(|part| matches!(part.kind(), PartKind::Text))
        .filter(fits)
        .and_then(|part| part.text().map(|text| text.into_owned()));
    let mut html = root
        .html_body()
        .filter(within)
        .find(|part| matches!(part.kind(), PartKind::Html))
        .filter(fits)
        .and_then(|part| part.text().map(|html| html.into_owned()));
    let mut attachments = Vec::new();
    let parts = root
        .parts()
        .filter(within)
        .filter(|part| part.is_attachment() || matches!(part.role(), PartRole::MediaBody));
    for part in parts {
        if !fits(&part) {
            break;
        }
        let part = received(&part);
        // What opens a part copies its content, which is no longer than the part.
        let opens = tnef::is_tnef(&part) || smime::is_pkcs7(&part);
        if opens && !affords(part.data.len()) {
            break;
        }
        let inside = if tnef::is_tnef(&part) {
            tnef::read(&part.data).map(|inside| (inside.text, inside.html, inside.files))
        } else if smime::is_pkcs7(&part) && depth < MAX_DEPTH {
            smime::content(&part.data).and_then(|content| {
                let entity = mime_parser().max_depth(MAX_DEPTH - depth).parse(&content)?;
                Some(bodied(&entity.root(), depth + 1))
            })
        } else {
            None
        };
        let Some((inner_text, inner_html, files)) = inside else {
            attachments.push(part);
            continue;
        };
        attachments.extend(files);
        text = text.or(inner_text);
        html = html.or(inner_html);
    }
    // The files inside a `winmail.dat` or a signed part count toward the same bound as the parts.
    attachments.truncate(MAX_PARTS);
    let room = MAX_PARTS - attachments.len();
    let cut = text
        .as_deref()
        .filter(|text| affords(text.len()))
        .and_then(|text| uuencode::cut(text, room));
    if let Some((kept, files)) = cut {
        text = (!kept.is_empty()).then_some(kept);
        attachments.extend(files.into_iter().map(|file| {
            Received {
                media_type: crate::mime::detect_media(&file.data)
                    .media_type()
                    .to_owned(),
                name: file.name,
                data: file.data,
                content_id: None,
            }
        }));
    }
    (text, html, attachments)
}

/// A copy of `bytes`, or `None` where the request cannot hold one more.
pub(crate) fn copy_of(bytes: &[u8]) -> Option<Vec<u8>> {
    affords(bytes.len()).then(|| bytes.to_vec())
}

/// [`copy_of`] for a text.
fn text_of(text: &str) -> Option<String> {
    affords(text.len()).then(|| text.to_owned())
}

/// Whether the request can hold one more copy of the content of `part`.
fn fits(part: &MessagePart<'_>) -> bool {
    affords(part.raw_body().len())
}

/// The parser of every MIME entity this module reads, with its bounds.
pub(crate) fn mime_parser() -> MessageParser {
    MessageParser::new()
        .max_depth(MAX_DEPTH)
        .max_parts(MAX_PARTS)
}

/// What the header lines of `root` give: the addresses, the subject, the date, the ids and the
/// headers themselves. The bodies, the attachments and the kind are left empty.
pub(crate) fn headed(root: &MessageRef<'_>) -> Parsed {
    let fields: Vec<mail_parser::Header<'_>> = root.headers().iter().take(MAX_HEADERS).collect();
    let field = |name: &str| {
        fields
            .iter()
            .find(|field| field.raw_name().eq_ignore_ascii_case(name))
            .map(mail_parser::Header::value)
    };
    let addresses = |name: &str| {
        field(name)
            .and_then(|value| value.as_address())
            .map(|list| {
                list.mailboxes()
                    .filter_map(|mailbox| {
                        let address = mailbox.address().filter(|a| is_address(a))?;
                        Some(Mailbox {
                            address: text_of(address)?,
                            name: text_of(mailbox.name().unwrap_or_default())?,
                        })
                    })
                    .take(MAX_LIST)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    let ids = |name: &str| {
        field(name)
            .and_then(|value| value.as_text_list())
            .map(|list| {
                list.iter()
                    .filter(|id| !id.is_empty())
                    .take(MAX_LIST)
                    .map_while(text_of)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    let date = fields
        .iter()
        .find(|field| field.raw_name().eq_ignore_ascii_case("date"))
        .and_then(|field| {
            let at = field.value().as_datetime()?;
            readable_date(&at, field.raw_value())
        });
    let headers: Vec<(String, String)> = fields
        .iter()
        .map_while(|field| {
            let parsed = field.parse_as(HeaderForm::Text);
            let value = text_of(parsed.value().as_text().unwrap_or_default())?;
            let mut name = text_of(field.raw_name())?;
            name.make_ascii_lowercase();
            Some((name, value))
        })
        .collect();
    Parsed {
        message_id: field("message-id")
            .and_then(|value| match value.as_text_list() {
                Some(list) => list.iter().find(|id| !id.is_empty()),
                None => value.as_text().filter(|id| !id.is_empty()),
            })
            .and_then(text_of),
        from: addresses("from").into_iter().next(),
        to: addresses("to"),
        cc: addresses("cc"),
        reply_to: addresses("reply-to"),
        subject: field("subject")
            .and_then(|value| value.as_text())
            .and_then(text_of)
            .unwrap_or_default(),
        date,
        headers,
        in_reply_to: ids("in-reply-to").into_iter().next(),
        references: ids("references"),
        ..Parsed::default()
    }
}

/// Whether `text` is read as a received address: one `@` with a local part before it and a
/// domain after it, and no space or control character.
pub(crate) fn is_address(text: &str) -> bool {
    text.split_once('@').is_some_and(|(local, domain)| {
        !local.is_empty() && !domain.is_empty() && !domain.contains('@')
    }) && !text
        .chars()
        .any(|each| each.is_whitespace() || each.is_control())
}

/// The `Date` `mail-parser` read as `at`, with its offset east of UTC in seconds, or `None` when
/// the date is not one: a year outside 1900 to 3000, a numeric zone in `written` that is not
/// `+hhmm` with `hh` under 24 and `mm` under 60, or a day or time the calendar does not have.
/// `mail-parser` reduces an hour of 24 or more and a minute of 60 or more, so the zone is read
/// again from the field as written.
fn readable_date(
    at: &mail_parser::DateTime,
    written: &[u8],
) -> Option<(mail_parser::DateTime, i32)> {
    if !at.is_valid() || !zone_is_readable(written) {
        return None;
    }
    let east = i32::from(at.tz_hour) * 3600 + i32::from(at.tz_minute) * 60;
    let offset = if at.tz_before_gmt { -east } else { east };
    let small = |n: u8| i8::try_from(n).ok();
    let date = jiff::civil::Date::new(
        i16::try_from(at.year).ok()?,
        small(at.month)?,
        small(at.day)?,
    )
    .ok()?;
    let time =
        jiff::civil::Time::new(small(at.hour)?, small(at.minute)?, small(at.second)?, 0).ok()?;
    let zone = jiff::tz::TimeZone::fixed(jiff::tz::Offset::from_seconds(offset).ok()?);
    jiff::civil::DateTime::from_parts(date, time)
        .to_zoned_datetime(zone)
        .ok()
        .map(|_| (*at, offset))
}

/// Whether the numeric zone of a `Date` field as `written`, if it has one, is four digits with
/// an hour under 24 and a minute under 60. A comment in parentheses is not read, and a field
/// whose last word has no `+` or `-` followed by digits has a zone name or none.
///
/// A sender chooses how long the field is, so it is read once and never copied.
fn zone_is_readable(written: &[u8]) -> bool {
    let mut depth = 0_usize;
    let mut word_ended = false;
    // The digits after the last sign of the last word: how many there are and the number they
    // write. `None` where that word has no sign, or something else behind it.
    let mut zone: Option<(usize, u32)> = None;
    let characters = written.utf8_chunks().flat_map(|chunk| {
        let broken = (!chunk.invalid().is_empty()).then_some(char::REPLACEMENT_CHARACTER);
        chunk.valid().chars().chain(broken)
    });
    for each in characters {
        match each {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ if depth > 0 => {}
            _ if each.is_whitespace() => word_ended = true,
            _ => {
                if std::mem::take(&mut word_ended) {
                    zone = None;
                }
                zone = match (each, zone) {
                    ('+' | '-', _) => Some((0, 0)),
                    (_, Some((count, number))) => each.to_digit(10).map(|digit| {
                        let number = number.saturating_mul(10).saturating_add(digit);
                        (count.saturating_add(1), number)
                    }),
                    (_, None) => None,
                };
            }
        }
    }
    match zone {
        None | Some((0, _)) => true,
        Some((count, number)) => count == 4 && number / 100 < 24 && number % 100 < 60,
    }
}

/// One attachment part as a [`Received`]. A part whose transfer encoding is uuencode is decoded
/// here, because `mail-parser` gives its bytes as written, and the name of its block is used
/// when the part names none.
fn received(part: &MessagePart<'_>) -> Received {
    let media_type = part
        .content_type()
        .and_then(|kind| {
            let (kind, sub) = (kind.ctype(), kind.subtype()?);
            // A type that is too long to be one is refused below, and it is not copied for that.
            affords(kind.len().saturating_add(sub.len()).saturating_mul(2))
                .then(|| super::parts::type_name(&format!("{kind}/{sub}")))
                .flatten()
        })
        .unwrap_or_else(|| "application/octet-stream".to_owned());
    let mut name = part.attachment_name().and_then(file_name);
    let mut data = part.decoded().into_owned();
    let uuencoded = part.content_transfer_encoding().is_some_and(|written| {
        ["x-uuencode", "x-uue", "uuencode"]
            .iter()
            .any(|each| written.trim().eq_ignore_ascii_case(each))
    });
    if let Some(file) = uuencoded.then(|| uuencode::decoded(&data)).flatten() {
        data = file.data;
        name = name.or(file.name);
    }
    Received {
        name,
        media_type,
        data,
        content_id: part.content_id().and_then(bare_id),
    }
}

/// A Content-ID or a message id as written, without its spaces and angle brackets, or `None`
/// when nothing is left or it has a control character.
pub(crate) fn bare_id(written: &str) -> Option<String> {
    let id = written.trim().trim_start_matches('<').trim_end_matches('>');
    if id.is_empty() || id.chars().any(char::is_control) {
        return None;
    }
    text_of(id)
}

/// A received file name, repaired: its last path segment with every control character
/// removed, or `None` when nothing is left or what is left is `.` or `..`.
///
/// `/` and `\` both end a segment on every platform, as `Core\Path`'s one grammar reads them, so
/// a name cannot reach another folder on any system it is saved to.
pub(crate) fn file_name(written: &str) -> Option<String> {
    let last = written.rsplit(['/', '\\']).next().unwrap_or_default();
    // The name is copied without its control characters, and then without the spaces around it.
    if !affords(last.len().saturating_mul(2)) {
        return None;
    }
    let mut name = String::with_capacity(last.len());
    name.extend(last.chars().filter(|c| !c.is_control()));
    let name = name.trim();
    match name {
        "" | "." | ".." => None,
        name => Some(name.to_owned()),
    }
}

/// `parsed` and `raw` as the instance, with the mailbox `uid` it was fetched under, if any.
fn built(parsed: Parsed, raw: &[u8], uid: Option<u32>) -> Value {
    let text = |text: Option<String>| text.as_deref().map_or_else(Value::null, Value::text);
    let list = |items: &[String]| {
        let mut out = NvsArray::new();
        for item in items {
            out.append(Value::text(item));
        }
        Value::array(out)
    };
    let mailbox = |mailbox: &Mailbox| {
        crate::instance::build(
            &super::ADDRESS,
            [Value::text(&mailbox.address), Value::text(&mailbox.name)],
        )
    };
    let mailboxes = |items: &[Mailbox]| {
        let mut out = NvsArray::new();
        for item in items {
            out.append(mailbox(item));
        }
        Value::array(out)
    };
    let date = parsed
        .date
        .and_then(|(at, offset)| {
            crate::time::datetime_at(
                &crate::time::Civil {
                    year: i32::from(at.year),
                    month: at.month,
                    day: at.day,
                    hour: at.hour,
                    minute: at.minute,
                    second: at.second,
                    nanosecond: 0,
                },
                offset,
            )
        })
        .unwrap_or_else(Value::null);
    let (names, values): (Vec<String>, Vec<String>) = parsed.headers.into_iter().unzip();
    let mut attachments = NvsArray::new();
    for part in &parsed.attachments {
        attachments.append(super::parts::received(
            part.name.as_deref(),
            &part.media_type,
            &part.data,
            part.content_id.as_deref(),
        ));
    }
    crate::instance::build(
        &MESSAGE,
        [
            text(parsed.message_id),
            parsed.from.as_ref().map_or_else(Value::null, mailbox),
            mailboxes(&parsed.to),
            mailboxes(&parsed.cc),
            mailboxes(&parsed.reply_to),
            Value::text(&parsed.subject),
            date,
            list(&names),
            list(&values),
            text(parsed.in_reply_to),
            list(&parsed.references),
            text(parsed.text),
            text(parsed.html),
            Value::array(attachments),
            Value::bytes(NvsStr::new(raw)),
            Value::enum_int(parsed.classified.kind as i64),
            text(parsed.classified.answers),
            parsed
                .classified
                .report
                .as_deref()
                .map_or_else(Value::null, classify::report_value),
            text(parsed.classified.bounce_tag),
            uid.map_or_else(Value::null, |uid| Value::int(i64::from(uid))),
        ],
    )
}

nvs_runtime::nvs_helper! {
    /// `Core\Mail\Message::parse(string|bytes $raw): Core\Mail\Message`.
    fn nvs_core_mail_message_parse(ctx, args: [1]) {
        let raw = args[0].as_bytes().or_else(|| args[0].as_str_bytes()).ok_or_else(|| {
            Fault::fatal(format!(
                "{MESSAGE_NAME}::parse expected a `string` or `bytes` for `$raw`, got tag {}",
                args[0].tag_byte()
            ))
        })?;
        Ok(built(parse_within(ctx, raw)?, raw, None))
    }
}

/// One reader's body: the slot named `name`.
fn read(args: &[Value], name: &str) -> Result<Value, Fault> {
    let index = SLOTS
        .iter()
        .position(|slot| *slot == name)
        .ok_or_else(|| Fault::fatal(format!("{MESSAGE_NAME} has no slot `{name}`")))?;
    crate::instance::read_slot(args, &MESSAGE, index, name)
}

/// Declares one slot reader per `(helper, slot)` pair.
macro_rules! readers {
    ($($helper:ident => $slot:literal,)*) => {
        $(
            nvs_runtime::nvs_helper! {
                #[doc = concat!("`$message->", $slot, "()`: the slot of the same name.")]
                fn $helper(_ctx, args: [1]) {
                    read(args, $slot)
                }
            }
        )*
    };
}

readers! {
    nvs_core_mail_message_message_id => "messageId",
    nvs_core_mail_message_from => "from",
    nvs_core_mail_message_to => "to",
    nvs_core_mail_message_cc => "cc",
    nvs_core_mail_message_reply_to => "replyTo",
    nvs_core_mail_message_subject => "subject",
    nvs_core_mail_message_date => "date",
    nvs_core_mail_message_in_reply_to => "inReplyTo",
    nvs_core_mail_message_references => "references",
    nvs_core_mail_message_text => "text",
    nvs_core_mail_message_html => "html",
    nvs_core_mail_message_attachments => "attachments",
    nvs_core_mail_message_raw => "raw",
    nvs_core_mail_message_kind => "kind",
    nvs_core_mail_message_answers => "answers",
    nvs_core_mail_message_report => "report",
    nvs_core_mail_message_bounce_tag => "bounceTag",
    nvs_core_mail_message_uid => "uid",
}

nvs_runtime::nvs_helper! {
    /// `$message->header(string $name): array<string>` — every value of that header, in order.
    fn nvs_core_mail_message_header(_ctx, args: [2]) {
        let member = format!("{MESSAGE_NAME}::header");
        let object = crate::instance::receiver(args[0], &MESSAGE, &member)?;
        let name = args[1].as_text().ok_or_else(|| {
            Fault::fatal(format!("{member} expected a `string` for `$name`"))
        })?;
        let names = crate::instance::slot(object, HEADER_NAMES);
        let values = crate::instance::slot(object, HEADER_VALUES);
        let (Some(names), Some(values)) = (names.as_array(), values.as_array()) else {
            return Err(Fault::fatal(format!("{member} expected its two header lists")));
        };
        let mut out = NvsArray::new();
        for index in 0..i64::try_from(names.count()).unwrap_or(i64::MAX) {
            let matches = names
                .get_index(index)
                .and_then(|written| written.as_text().map(|w| w.eq_ignore_ascii_case(name)))
                .unwrap_or(false);
            if let (true, Some(value)) = (matches, values.get_index(index)) {
                out.append(Value::text(value.as_text().unwrap_or_default()));
            }
        }
        Ok(Value::array(out))
    }
}

/// This module's arm of the `Core` symbol table — see [`crate::address`].
pub(super) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    let helper: nvs_runtime::Borrowed = match symbol {
        "nvs_core_mail_message_parse" => nvs_core_mail_message_parse::ENTRY,
        "nvs_core_mail_message_message_id" => nvs_core_mail_message_message_id::ENTRY,
        "nvs_core_mail_message_from" => nvs_core_mail_message_from::ENTRY,
        "nvs_core_mail_message_to" => nvs_core_mail_message_to::ENTRY,
        "nvs_core_mail_message_cc" => nvs_core_mail_message_cc::ENTRY,
        "nvs_core_mail_message_reply_to" => nvs_core_mail_message_reply_to::ENTRY,
        "nvs_core_mail_message_subject" => nvs_core_mail_message_subject::ENTRY,
        "nvs_core_mail_message_date" => nvs_core_mail_message_date::ENTRY,
        "nvs_core_mail_message_header" => nvs_core_mail_message_header::ENTRY,
        "nvs_core_mail_message_in_reply_to" => nvs_core_mail_message_in_reply_to::ENTRY,
        "nvs_core_mail_message_references" => nvs_core_mail_message_references::ENTRY,
        "nvs_core_mail_message_text" => nvs_core_mail_message_text::ENTRY,
        "nvs_core_mail_message_html" => nvs_core_mail_message_html::ENTRY,
        "nvs_core_mail_message_attachments" => nvs_core_mail_message_attachments::ENTRY,
        "nvs_core_mail_message_raw" => nvs_core_mail_message_raw::ENTRY,
        "nvs_core_mail_message_kind" => nvs_core_mail_message_kind::ENTRY,
        "nvs_core_mail_message_answers" => nvs_core_mail_message_answers::ENTRY,
        "nvs_core_mail_message_report" => nvs_core_mail_message_report::ENTRY,
        "nvs_core_mail_message_bounce_tag" => nvs_core_mail_message_bounce_tag::ENTRY,
        "nvs_core_mail_message_uid" => nvs_core_mail_message_uid::ENTRY,
        _ => return classify::address(symbol),
    };
    Some(nvs_runtime::Entry::borrowed(helper))
}

/// `raw` parsed into a new instance, with one reference the caller owns: what `parse` returns.
pub(crate) fn message_of(raw: &[u8]) -> Value {
    built(parse(raw), raw, None)
}

/// [`message_of`] for a message read from a mailbox folder, whose `uid()` is `uid`.
///
/// # Errors
///
/// [`parse_within`]'s.
pub(crate) fn fetched_message(ctx: &Ctx, raw: &[u8], uid: u32) -> Result<Value, Fault> {
    Ok(built(parse_within(ctx, raw)?, raw, Some(uid)))
}

pub(crate) mod classify;
pub(crate) mod outlook;
pub(crate) mod smime;
pub(crate) mod tnef;
pub(crate) mod uuencode;

#[cfg(test)]
mod tests;
