//! `Core\Mail` — `rule:programs/framework-core-half`'s transport
//! half: one member that hands a message to an SMTP endpoint **an operator named**, and no spelling
//! anywhere for one a program chose.
//!
//! `rule:core-api/tier-roster` places the class — Native by
//! test 3, because it waits on the outside world. It is an SMTP client with structured headers,
//! replacing `mail()`. What belongs here is its roster, and the five decisions behind it.
//!
//! # `mail()`'s fourth argument is the whole bug
//!
//! PHP's `mail($to, $subject, $message, $additional_headers)` lets a program concatenate a header
//! block. Every mail header injection in twenty years is that argument: a `\r\n` inside a `$to` or a
//! `$subject` reaching it verbatim, and one more `Bcc:` arriving at the far end. There is no
//! escaping convention that fixes it, because the caller is the one holding the separator.
//!
//! So this class has **no raw header parameter at all**. Every header a program can set is a named
//! parameter of [`send`](CLASS) with a type, and [`compose`](fn@compose) is the only thing that ever writes a
//! `\r\n` — an address is parsed and refused if it is not one
//! (`rule:errors/ambiguous-input-refused`: ambiguous input is refused, never repaired), and a
//! subject is RFC 2047 encoded the moment it holds anything a header
//! line cannot carry, so a control byte becomes *content* rather than structure. That is what
//! structured headers buy, and it is why `$subject` and `$text` accept a `tainted`
//! argument freely: they are data in exactly `rule:security/log-is-not-a-sink`'s sense, and
//! mailing what a user typed is the point.
//!
//! # The endpoint is a name, not a host — `rule:core-classes/db-capabilities`'s shape
//!
//! `$endpoint` selects a `[mail.<name>]` block in root-owned `nvs.toml`, granted by name under the
//! `mail.send` capability. There is no host parameter, no port and no credential on the surface, so
//! there is nothing for an attacker-influenced value to redirect: the worst a forged `$endpoint` can
//! name is another block the same operator wrote and the same grant listed. It is a
//! [`Qual::Sink`] for that last inch — a `tainted` block name is a program letting input choose
//! between deployments — and it is the only qualifier this class refuses.
//!
//! `rule:core-classes/db-capabilities` is where that shape comes from and also why the address is **not** put through
//! `rule:security/net-address-policy`'s denied ranges: an address
//! an operator wrote into root-owned configuration carries the same authority as the grant itself,
//! and a mail relay lives at `127.0.0.1` or on a container network precisely inside the set that rule
//! denies. `Core\Http`'s launderer pins because *its* host came from the program;
//! [`resolve`] does not, because this one could not have.
//!
//! # Envelope identity is the deployment's, and the program does not get a say
//!
//! There is no `from` parameter. The envelope sender and the `From:` header are `[mail.<name>]
//! from`, and nothing at a call site can override them. SPF, DKIM and DMARC alignment are facts
//! about the domain the operator runs, not about the request being served, and a program that could
//! choose its own `From:` is a program that can forge a colleague's. `replyTo` is the option that
//! covers the real need — answer to the user — and it changes where a reply goes without claiming
//! who sent it. The DKIM signature is the same kind of fact: a block with `dkim_selector` and
//! `dkim_key_file` signs every message it sends, in [`dkim`], and no call site names a key.
//!
//! # TLS is asked for, and where it is asked for it is required and verified
//!
//! `[mail.<name>] tls` is `implicit` (TLS from the first byte, RFC 8314's port 465), `starttls`
//! (the upgrade after the first `EHLO`) or `none`. Unset, it is `implicit` on port 465,
//! `starttls` when the block sets a credential, and `none` otherwise. A credential — `user` and
//! `password`, or `password_file`, the same half arriving as an injected file
//! (`rule:config/a-secret-is-a-file-whose-content-is-the-value`) — beside `tls = "none"` is refused
//! at boot by [`nvs_config::mail::validate`], again by [`endpoint_of`], and a third time where
//! [`smtp`] writes the password. So no path sends it to a plaintext socket.
//!
//! Every TLS session is verified against the name the operator wrote as `host`, and against
//! [`nvs_host::tls`]'s compiled-in anchors or the block's `tls_ca_file`, which replaces them for
//! that block alone. An endpoint that does not offer `STARTTLS` where the block asks for it, or
//! whose certificate does not verify, is refused with nothing sent. `EHLO` is re-issued over the
//! secured stream because the extension list is the *session's*, and an endpoint offering `AUTH`
//! only to a secured client is the ordinary case. The credential goes with `AUTH PLAIN`, or
//! `AUTH LOGIN` where only that is offered or the block's `auth` names it. A block with
//! `auth = "xoauth2"` has no password: it signs `user` in with a token [`oauth`] fetches from the
//! block's `oauth_token_url`, and that token asks for TLS as a password does.
//!
//! **Declined: opportunistic TLS.** It is one of two things. Verified, an internal relay with a
//! certificate the block did not plan for stops working on a setting nobody wrote. Unverified,
//! it is a handshake nobody checked, which [`nvs_host::tls`] has no spelling for and is the false
//! confidence `rule:security/launderers-are-sink-named` refuses to sell. So `starttls` with no
//! credential is the internal-relay case, written out, and verified like any other.
//!
//! # `Core` composes the whole message, and HTML is only ever `Core\Html\Markup`
//!
//! `rule:programs/framework-core-half` gives this class the transport and the message. The rule of
//! the message is `rule:core-classes/mail-message`, and of the block that sends it
//! `rule:core-classes/mail-transport`. Every part a program can send is a typed parameter, so [`compose`](fn@compose) stays the one writer of a
//! `\r\n`. A raw MIME parameter for packages is declined, because it reopens the injection the
//! class closes.
//!
//! `$body` is a `string`, sent as `text/plain`, or a `Core\Html\Markup`, sent as HTML with a
//! plain-text alternative [`parts::read_html`] builds from it. There is no third way to send HTML,
//! so a `tainted` string, which can never become `Markup` unescaped
//! (`rule:core-classes/html-auto-escape`), is always sent as text. Attachments and inline images
//! are [`parts::ATTACHMENT`] values, and [`compose`](fn@compose) nests them `multipart/mixed` >
//! `multipart/related` > `multipart/alternative`, each level only when it is needed.
//!
//! The CSS of an HTML body is always inlined: [`css`] copies each `<style>` rule onto the
//! elements it matches, because most mail programs drop a `<style>` element and none loads a
//! stylesheet. `preview` reads a body through the same [`message_of`] as `send`, so what it
//! returns is what `send` sends.
//!
//! # A block's session is kept for its next send
//!
//! Over TLS, each new connection pays a handshake, two `EHLO`s and `AUTH` before the envelope.
//! [`pool`] keeps a session open per block per core under `[mail.<name>.pool]`, the bounds
//! `[db.<name>.pool]` has, and starts each later message on it with `RSET`. Its module doc says
//! what it spends and when a session is replaced. `pool = false` opens one connection per message.
//!
//! # Where each part lives
//!
//! This file has the class row, the reading of `[mail.<name>]` and `send`. [`compose`](mod@compose) writes the
//! message, [`parts`] the attachments and the plain text, [`css`] the inlining and `preview`'s
//! value, [`smtp`] is the session that delivers it, [`pool`] keeps that session open for the
//! block's next send, and [`oauth`] fetches and keeps an `xoauth2` block's token.
//! [`send_error`] builds the `Core\Mail\SendError` every failure of the server or the network
//! throws, and [`account`] counts each account's `[mail.<name>.limits]` in this process.

mod account;
mod capture;
mod compose;
pub(crate) mod css;
mod dkim;
/// [`crate::fuzz`]'s doors to the private reply readers under this module.
pub(crate) mod fuzz_doors {
    pub use super::oauth::fuzz_door::*;
    pub use super::smtp::fuzz_door::*;
}
pub(crate) mod oauth;
pub(crate) mod parts;
mod pool;
pub(crate) mod receive;
mod send_error;
mod shared;
mod smtp;

pub(crate) use send_error::SEND_ERROR_KIND;

/// The self-signed `localhost` certificate the SMTP tests serve, for `Core\Imap`'s tests too.
#[cfg(test)]
pub(crate) use smtp::tests::localhost;

pub(crate) use parts::{ATTACHMENT_NAME, built as attachment};
#[cfg(test)]
pub(crate) use parts::{
    nvs_core_mail_attachment_bytes, nvs_core_mail_attachment_is_inline,
    nvs_core_mail_attachment_name, nvs_core_mail_attachment_type,
};

use std::borrow::Cow;
use std::cell::Cell;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use compose::{Mailbox, address_of, compose};
use nvs_config::mail::{Auth, Tls};
use nvs_host::tls::CallPolicy;
use nvs_runtime::spool::Outcome;
use nvs_runtime::{Ctx, Fault, Tag, TraceKind, Value};
use nvs_syntax::duration;
pub(crate) use send_error::answer_code;
use send_error::{Kind, SendError};

use crate::registry::{
    ClassDoc, Const, CoreClass, CoreMethod, CoreOption, CoreTy, ErrorDoc, MethodDoc, ParamDoc,
    Qual, TextOrigin,
};

/// The class name, as `registry::CAPABILITIES` and a refusal both spell it.
pub(crate) const NAME: &str = r"Core\Mail";

/// How long the whole exchange may take — connect, banner, every command and the
/// `DATA` body together.
///
/// One bound rather than one per step, for `rule:http-server/no-spelling-for-an-unbounded-wait`'s reason: a per-step
/// timeout multiplied by the number of steps is the unbounded wait spelled
/// long-hand, and an SMTP conversation has as many steps as there are
/// recipients.
const DEFAULT_TIMEOUT: Duration = nvs_config::defaults::MAIL_TIMEOUT;

/// The submission port a block that names none is read as meaning.
///
/// 25 rather than 587, because a block that names no port is the unauthenticated
/// local-relay shape and 587 is the *authenticated* submission port. An operator
/// writing the `user` that port exists for writes `port = 587` beside it.
const DEFAULT_PORT: u16 = nvs_config::defaults::MAIL_PORT;

/// The ABI slot each parameter and each flattened option lands in — the bag
/// expands to one argument per option, in declaration order, after the four
/// positionals.
const ENDPOINT: usize = 0;
/// See [`ENDPOINT`].
const TO: usize = 1;
/// See [`ENDPOINT`].
const SUBJECT: usize = 2;
/// See [`ENDPOINT`].
const BODY: usize = 3;
/// See [`ENDPOINT`].
const CC: usize = 4;
/// See [`ENDPOINT`].
const BCC: usize = 5;
/// See [`ENDPOINT`].
const REPLY_TO: usize = 6;
/// See [`ENDPOINT`].
const TEXT: usize = 7;
/// See [`ENDPOINT`].
const FROM_NAME: usize = 8;
/// See [`ENDPOINT`].
const ATTACHMENTS: usize = 9;
/// See [`ENDPOINT`].
const IN_REPLY_TO: usize = 10;
/// See [`ENDPOINT`].
const REFERENCES: usize = 11;
/// See [`ENDPOINT`].
const UNSUBSCRIBE: usize = 12;
/// See [`ENDPOINT`].
const AUTO_SUBMITTED: usize = 13;
/// See [`ENDPOINT`].
const BOUNCE_TAG: usize = 14;

/// `$body`: a `string`, sent as plain text, or a `Core\Html\Markup`, sent as HTML. A `tainted`
/// string is a string, so it can only ever be sent as text.
const BODY_TY: CoreTy = CoreTy::Union(&[
    CoreTy::Text(Qual::Neutral),
    CoreTy::Instance(crate::html::MARKUP_NAME),
]);

/// [`send`](CLASS)'s trailing shape — every header a program may set that is not
/// required to have a message at all.
///
/// `cc` and `bcc` are arrays of [`RECIPIENT`] and `to` is one as well, because a
/// comma-separated recipient list is the parse `rule:errors/ambiguous-input-refused` refuses: `mail()` splits
/// its `$to` on commas, which makes a comma inside a display name a second
/// recipient. A list has no such reading, and a name is a [`ADDRESS`]'s own
/// argument. A single recipient writes `["a@b.c"]` and pays two characters for it.
const OPTIONS: &[CoreOption] = &[
    CoreOption {
        name: "cc",
        ty: CoreTy::Array(&RECIPIENT),
        default: Const::EmptyArray,
    },
    CoreOption {
        name: "bcc",
        ty: CoreTy::Array(&RECIPIENT),
        default: Const::EmptyArray,
    },
    CoreOption {
        name: "replyTo",
        ty: RECIPIENT,
        default: Const::Null,
    },
    CoreOption {
        name: "text",
        ty: CoreTy::Text(Qual::Neutral),
        default: Const::Null,
    },
    CoreOption {
        name: "fromName",
        ty: CoreTy::Text(Qual::Neutral),
        default: Const::Null,
    },
    CoreOption {
        name: "attachments",
        ty: CoreTy::Array(&CoreTy::Instance(parts::ATTACHMENT_NAME)),
        default: Const::EmptyArray,
    },
    CoreOption {
        name: "inReplyTo",
        ty: CoreTy::Text(Qual::Neutral),
        default: Const::Null,
    },
    CoreOption {
        name: "references",
        ty: CoreTy::Array(&CoreTy::Text(Qual::Neutral)),
        default: Const::EmptyArray,
    },
    CoreOption {
        name: "unsubscribe",
        ty: CoreTy::Text(Qual::Neutral),
        default: Const::Null,
    },
    CoreOption {
        name: "autoSubmitted",
        ty: CoreTy::Bool,
        default: Const::Bool(true),
    },
    CoreOption {
        name: "bounceTag",
        ty: CoreTy::Text(Qual::Neutral),
        default: Const::Null,
    },
];

/// `preview`'s `$body`. The `string` is a sink, unlike `send`'s: `Core\Mail\Preview::text()`
/// returns it as untainted text, so a `tainted` one is refused where it is written.
const PREVIEW_BODY_TY: CoreTy = CoreTy::Union(&[
    CoreTy::Text(Qual::Sink),
    CoreTy::Instance(crate::html::MARKUP_NAME),
]);

/// `preview`'s bag: the two options of `send` that change the body. `text` is a sink for
/// [`PREVIEW_BODY_TY`]'s reason.
const PREVIEW_OPTIONS: &[CoreOption] = &[
    CoreOption {
        name: "text",
        ty: CoreTy::Text(Qual::Sink),
        default: Const::Null,
    },
    CoreOption {
        name: "attachments",
        ty: CoreTy::Array(&CoreTy::Instance(parts::ATTACHMENT_NAME)),
        default: Const::EmptyArray,
    },
];

/// `Core\Mail::preview`'s reference card — `rule:core-api/reference-card`.
const PREVIEW_DOC: MethodDoc = MethodDoc {
    short: "Returns the body of a message exactly as `send` would send it, and sends nothing. \
            You can show it on a page, or check it in a test. It needs no `[mail.<name>]` \
            block.",
    params: &[
        ParamDoc {
            name: "body",
            desc: "The message, as for `send`. In a `Core\\Html\\Markup` body, each CSS rule of a \
                   `<style>` element is copied into the `style` attribute of each element it \
                   matches. A string from the request is `tainted`, which means it may contain \
                   anything a visitor typed. A `tainted` string does not compile here, because \
                   `text()` returns it as text that is not `tainted`.",
            shape: &[],
        },
        ParamDoc {
            name: "text",
            desc: "The plain-text version of an HTML body, as for `send`.",
            shape: &[],
        },
        ParamDoc {
            name: "attachments",
            desc: "The attachments, as for `send`. Each inline image needs its `src()` in the \
                   HTML, and each `cid:` URL in the HTML needs its inline image.",
            shape: &[],
        },
    ],
    ret: "A `Core\\Mail\\Preview` with the HTML and the plain text that `send` would send, and \
          the CSS rules that stay in a `<style>` element.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "The body or the attachments have a mistake that `send` throws for. For example, \
               the HTML has a `<link rel=\"stylesheet\">`. A mail cannot load a stylesheet, so \
               put the CSS in a `<style>` element.",
    }],
};

/// `Core\Mail`'s one row — `rule:programs/framework-core-half`'s transport half.
///
/// The SMTP class, and `rule:programs/framework-core-half`'s transport half. Registered on its own
/// rather than beside `Core\Http` because it shares nothing with it: the
/// endpoint is an operator-named block and not a program-supplied URL, so
/// `rule:http-server/allow-url-pins-the-address`'s launderer is not in the path at all. [`crate::mail`] owns why
/// `mail()`'s fourth argument has no successor here.
// rank: 880
pub(crate) const CLASS: CoreClass = CoreClass {
    properties: &[],
    name: NAME,
    doc: Some(&CARD),
    methods: &[
        CoreMethod {
            name: "send",
            names: &["endpoint", "to", "subject", "body"],
            params: &[
                CoreTy::Text(Qual::Sink),
                CoreTy::Array(&RECIPIENT),
                CoreTy::Text(Qual::Neutral),
                BODY_TY,
                CoreTy::Options(OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Clean(
                "The message id is random hex digits and the domain of the operator's `from`.",
            ),
            symbol: "nvs_core_mail_send",
            doc: Some(&SEND_DOC),
        },
        CoreMethod {
            name: "preview",
            names: &["body"],
            params: &[PREVIEW_BODY_TY, CoreTy::Options(PREVIEW_OPTIONS)],
            defaults: &[],
            return_ty: CoreTy::Instance(css::PREVIEW_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_mail_preview",
            doc: Some(&PREVIEW_DOC),
        },
    ],
    instance: &[],
    slots: &[],
    constants: &[],
};

/// The name of the class a named recipient is.
pub(crate) const ADDRESS_NAME: &str = r"Core\Mail\Address";

/// One recipient of `send`: a plain address, or a [`ADDRESS`] with a display name.
///
/// A plain string is an address only, and never read for a name: `"Ada <ada@example.com>"` is
/// refused as an address (`rule:errors/ambiguous-input-refused`), because two readers split such
/// a string differently.
const RECIPIENT: CoreTy =
    CoreTy::Union(&[CoreTy::Text(Qual::Neutral), CoreTy::Instance(ADDRESS_NAME)]);

/// Slot 0 of an [`ADDRESS`]: the address as the program wrote it. `send` reads it through
/// [`address_of`] again, so a value rebuilt from bytes is checked too.
const ADDRESS_TEXT: usize = 0;

/// Slot 1 of an [`ADDRESS`]: the display name, any text.
const ADDRESS_DISPLAY: usize = 1;

/// `Core\Mail\Address` — an address with the display name a mail reader shows for it.
///
/// A value class with one constructor and no reader: what it is for is to be passed to `send`.
/// `of` checks the address at once, so a wrong one throws where it was written. The name is
/// any text, `tainted` included, for the same reason a subject is: `compose` encodes it, so it
/// is content and never a header.
// rank: 881
pub(crate) const ADDRESS: CoreClass = CoreClass {
    properties: &[],
    name: ADDRESS_NAME,
    doc: Some(&ADDRESS_CARD),
    methods: &[CoreMethod {
        name: "of",
        names: &["address", "name"],
        params: &[CoreTy::Text(Qual::Neutral), CoreTy::Text(Qual::Neutral)],
        defaults: &[],
        return_ty: CoreTy::Instance(ADDRESS_NAME),
        text: TextOrigin::Unmarked,
        symbol: "nvs_core_mail_address_of",
        doc: Some(&ADDRESS_OF_DOC),
    }],
    // A received message's addresses are read back with these, so each is `tainted`: a reader
    // never removes a qualifier.
    instance: &[
        CoreMethod {
            name: "address",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Source,
            symbol: "nvs_core_mail_address_address",
            doc: Some(&ADDRESS_ADDRESS_DOC),
        },
        CoreMethod {
            name: "name",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Str,
            text: TextOrigin::Source,
            symbol: "nvs_core_mail_address_name",
            doc: Some(&ADDRESS_NAME_DOC),
        },
    ],
    slots: &["address", "name"],
    constants: &[],
};

/// `Core\Mail\Address::address`'s reference card.
const ADDRESS_ADDRESS_DOC: MethodDoc = MethodDoc {
    short: "Returns the email address, such as `ada@example.org`.",
    params: &[],
    ret: "The address, without the name. For a received message, the address is `tainted`, \
          because the sender wrote it.",
    errors: &[],
};

/// `Core\Mail\Address::name`'s reference card.
const ADDRESS_NAME_DOC: MethodDoc = MethodDoc {
    short: "Returns the name that is shown for the address, such as `Ada Lovelace`.",
    params: &[],
    ret: "The name, or an empty string when the address has no name.",
    errors: &[],
};

nvs_runtime::nvs_helper! {
    /// `$address->address(): string`.
    fn nvs_core_mail_address_address(_ctx, args: [1]) {
        crate::instance::read_slot(args, &ADDRESS, ADDRESS_TEXT, "address")
    }
}

nvs_runtime::nvs_helper! {
    /// `$address->name(): string`.
    fn nvs_core_mail_address_name(_ctx, args: [1]) {
        crate::instance::read_slot(args, &ADDRESS, ADDRESS_DISPLAY, "name")
    }
}

/// `Core\Mail\Address`'s class card — `rule:core-api/reference-card`.
const ADDRESS_CARD: ClassDoc = ClassDoc {
    short: "An email address with a name. A mail program shows the name in place of the address. \
            You can pass it to `Core\\Mail::send` as a recipient, a `cc`, a `bcc` or the `replyTo`.",
};

/// `Core\Mail\Address::of`'s reference card — `rule:core-api/reference-card`.
const ADDRESS_OF_DOC: MethodDoc = MethodDoc {
    short: "Returns an address with a name, such as `\"Ada Lovelace\" <ada@example.com>`.",
    params: &[
        ParamDoc {
            name: "address",
            desc: "The email address, such as `ada@example.com`. A domain with letters that are \
                   not ASCII is sent in its `xn--` form.",
            shape: &[],
        },
        ParamDoc {
            name: "name",
            desc: "The name to show, such as `Ada Lovelace`. It can be any text, including text \
                   a user typed. An empty name sends the address alone.",
            shape: &[],
        },
    ],
    ret: "The address and its name, to pass to `Core\\Mail::send`.",
    errors: &[ErrorDoc {
        error: "RuntimeError",
        desc: "`$address` is not an email address. A string such as `Ada <ada@example.com>` is \
               not an address either: pass the name as `$name`.",
    }],
};

/// `Core\Mail`'s class card — `rule:core-api/reference-card`.
const CARD: ClassDoc = ClassDoc {
    short: "Sends email. `send` gives one message to the mail server that a `[mail.<name>]` block \
            of `nvs.toml` names. The program writes the block's name. The host, the port, the \
            password and the sender address stay in the block.",
};

/// `Core\Mail::send`'s reference card — `rule:core-api/reference-card`.
const SEND_DOC: MethodDoc = MethodDoc {
    short: "Sends one message to the mail server that `[mail.$endpoint]` names. SMTP is the \
            protocol it uses. It returns when that server has accepted the message. Under `nvs test`, it sends nothing. \
            `Core\\Test::sentMail` returns the message.",
    params: &[
        ParamDoc {
            name: "endpoint",
            desc: "The name of the `[mail.<name>]` block in `nvs.toml` to send through. A \
                   value that comes from the request is `tainted`, which means it is not \
                   checked yet. A `tainted` value does not compile here. Write the name in your code.",
            shape: &[],
        },
        ParamDoc {
            name: "to",
            desc: "The recipients, one per array entry. Each is an address string, or a \
                   `Core\\Mail\\Address` to show a name with the address. A value from outside \
                   the program, such as a form field, is `tainted`. A `tainted` address compiles \
                   here. `send` checks every address and throws an error if one is not correct. \
                   A domain that is not ASCII is sent in its `xn--` form.",
            shape: &[],
        },
        ParamDoc {
            name: "subject",
            desc: "The subject. If it contains characters that a header line cannot contain, it \
                   is encoded with RFC 2047. So no subject can add a header. A long subject is \
                   split over several header lines, and a mail program joins them again.",
            shape: &[],
        },
        ParamDoc {
            name: "body",
            desc: "The message. A `string` is sent as plain text. A `Core\\Html\\Markup` is sent \
                   as HTML, together with a plain-text version made from it. A `tainted` \
                   string, such as text from the request, is always sent as plain text. It \
                   cannot add HTML to a message. In an HTML body, each CSS rule of a `<style>` \
                   element is copied into the `style` attribute of each element it matches. \
                   This is done because most mail programs ignore a `<style>` element.",
            shape: &[],
        },
        ParamDoc {
            name: "cc",
            desc: "More recipients, as strings or `Core\\Mail\\Address` values. Their addresses \
                   are shown in the message. A `tainted` address compiles here, as it does in \
                   `to`. `send` checks every address and throws on one that is not correct.",
            shape: &[],
        },
        ParamDoc {
            name: "bcc",
            desc: "More recipients, as strings or `Core\\Mail\\Address` values. Their addresses \
                   are not shown in the message. They are sent to the server only, and no \
                   header contains them. A `tainted` address compiles here, as it does in `to`.",
            shape: &[],
        },
        ParamDoc {
            name: "replyTo",
            desc: "The address that replies go to, when it is not the sender in the settings. A \
                   string or a `Core\\Mail\\Address`. A `tainted` address compiles here, such as \
                   one from a form. `send` checks it and throws if it is not correct.",
            shape: &[],
        },
        ParamDoc {
            name: "text",
            desc: "The plain-text version of an HTML body, in place of the one made from the \
                   HTML. Links become their text and the URL in parentheses, and list items \
                   start with `- `. With a `string` body, this option throws an error.",
            shape: &[],
        },
        ParamDoc {
            name: "fromName",
            desc: "The sender name that mail programs show, such as `Example Shop`. It replaces \
                   `from_name` of the block. The sender address is always `from` of the block.",
            shape: &[],
        },
        ParamDoc {
            name: "attachments",
            desc: "Files to send with the message, and images to show inside the HTML, each a \
                   `Core\\Mail\\Attachment`. An inline image needs its `src()` in the HTML.",
            shape: &[],
        },
        ParamDoc {
            name: "inReplyTo",
            desc: "The message id of the message this one replies to. Mail programs then show both \
                   in one thread. Pass the id that `send` returned, without angle brackets.",
            shape: &[],
        },
        ParamDoc {
            name: "references",
            desc: "The message ids of the earlier messages in the thread, oldest first. Each \
                   one is a message id, as `send` returns it.",
            shape: &[],
        },
        ParamDoc {
            name: "unsubscribe",
            desc: "An `https://` URL that unsubscribes the recipient with one click. Mail \
                   programs show an unsubscribe button and send a POST request to this URL.",
            shape: &[],
        },
        ParamDoc {
            name: "autoSubmitted",
            desc: "Whether the message has the header `Auto-Submitted: auto-generated`. It is \
                   `true` by default. The header tells the recipient's mail system not to send \
                   an automatic reply, such as an out-of-office message. Use `false` for a \
                   message that a person wrote.",
            shape: &[],
        },
        ParamDoc {
            name: "bounceTag",
            desc: "A short tag, such as an order number, that is added to the bounce address. A \
                   bounce is a report that a mail could not be delivered. `return_path` in the \
                   `[mail.<name>]` block sets the address that bounces go to. With `return_path = \"bounces@example.com\"` and the tag `order-42`, a bounce \
                   goes to `bounces+order-42@example.com`. The tag has 1 to 64 letters, digits, \
                   dots, underscores or hyphens.",
            shape: &[],
        },
    ],
    ret: "The message id, such as `3f2a…@example.com`, without angle brackets. The call returns \
          when the mail server has accepted the message. If the `[mail.<name>]` block has \
          `capture = true`, the message is kept and not sent, as under `nvs test`. The call then \
          returns at once. Store the id to match a reply or a bounce to the message, or to \
          pass it to `inReplyTo` later.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The settings or the arguments are wrong, and nothing is sent. The capability \
                   `mail.send` does not allow `$endpoint`, or no `[mail.<name>]` block has that \
                   name. The block sets only one of `user` and `password`. An address is not a \
                   valid address. A value in `inReplyTo` or `references` is not a message id. \
                   `unsubscribe` is not an `https://` URL. `bounceTag` has a character that is \
                   not allowed.",
        },
        ErrorDoc {
            error: "RuntimeError",
            desc: "The body or its attachments are wrong, and nothing is sent. `text` is given \
                   with a `string` body. The HTML uses a `cid:` URL (the address of an image \
                   inside the same mail) that no inline attachment has. An inline attachment is \
                   not used in the HTML. The HTML has a \
                   `<link rel=\"stylesheet\">`. A mail cannot load a stylesheet, so put the CSS \
                   in a `<style>` element. The HTML has a `<style>` element, and its elements are \
                   nested more than 256 levels deep. An attachment of a received message has no \
                   file name.",
        },
        ErrorDoc {
            error: "Core\\Mail\\SendError",
            desc: "The mail server or the network failed the send. The error is an `IOError`, so \
                   `catch (IOError $e)` also catches it. `$kind` says if the same send can work \
                   later. `TryLater` is a short problem, such as a reply that starts with 4 or a \
                   server that cannot be reached. Nothing was sent, and `$retryAfter` is the time \
                   to wait. A queued job waits at least that long and tries again. `Rejected` is \
                   a reply that starts with 5, or a server that cannot be used for this message. \
                   Examples are a TLS connection that fails, a certificate that is not trusted, \
                   and a message larger than the server allows. Another is a server without a \
                   feature the message needs, such as `AUTH` (the sign-in) or `SMTPUTF8` \
                   (addresses that are not ASCII). Nothing was sent, and a \
                   queued job does not try again. `Unknown` means the connection ended after the \
                   whole message was sent. The mail may have been delivered, so a queued job \
                   does not send it again. `$code` is the SMTP reply code, or `0` without a \
                   reply. `$status` is a status such as `4.7.1`, or `null`. If the server \
                   refuses a recipient, nobody gets the mail, and `$rejected` lists every \
                   refused address. Part of the message is text that the mail server wrote. \
                   Each control character in that text is replaced with U+FFFD (`�`).",
        },
    ],
};

/// The `retryAfter` of a send that got no connection within the pool's `acquire`
/// (`rule:core-classes/mail-send-error`): a connection frees as soon as another send ends, so the
/// wait is short.
const NO_CONNECTION_WAIT: Duration = Duration::from_secs(30);

/// The `Core` symbol table's arm for this module — see [`crate::address`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_mail_send" => return Some(nvs_core_mail_send::entry()),
        "nvs_core_mail_address_of" => nvs_core_mail_address_of::ENTRY,
        "nvs_core_mail_preview" => nvs_core_mail_preview::ENTRY,
        "nvs_core_mail_address_address" => nvs_core_mail_address_address::ENTRY,
        "nvs_core_mail_address_name" => nvs_core_mail_address_name::ENTRY,
        _ => {
            return parts::address(symbol)
                .or_else(|| css::address(symbol))
                .or_else(|| receive::address(symbol));
        }
    }))
}

/// What `[mail.<name>]` said, once every question this member asks of it has an
/// answer.
struct Endpoint {
    /// The block's name, `<name>` in `[mail.<name>]`, which a message about a setting names.
    name: String,
    /// `host`, as written — resolved but never re-read, and never pinned.
    host: String,
    /// `port`, or [`DEFAULT_PORT`].
    port: u16,
    /// `from` — the envelope sender and the `From:` header, both.
    from: String,
    /// `from_name` — the display name `From:` writes, unless a call's `fromName` replaces it.
    from_name: Option<String>,
    /// `timeout`, or [`DEFAULT_TIMEOUT`].
    timeout: Duration,
    /// `user` and `password`, both or neither — the credential `AUTH` sends,
    /// and the thing whose presence asks for TLS when `tls` is unset.
    credential: Option<(String, String)>,
    /// An `auth = "xoauth2"` block's `user` and `oauth_*` keys. It asks for TLS as a
    /// `credential` does, and a block has at most one of the two.
    oauth: Option<oauth::Grant>,
    /// `tls`, or its default for the port and the credential.
    tls: Tls,
    /// Whose certificates the relay's session believes: `tls_ca_file`, already
    /// made absolute and trust-checked by [`nvs_config::mail::canonicalize`], as
    /// the bundle that replaces the compiled-in anchors, and the block's
    /// relaxation keys, which boot checked against their grants. It never
    /// reaches the OAuth token fetch, which is another host.
    trust: CallPolicy,
    /// `auth`, or `None` for `PLAIN` when offered, else `LOGIN`.
    auth: Option<Auth>,
    /// `return_path`, or `from` — the envelope sender, where bounces go.
    return_path: String,
    /// `capture = true`: the block keeps its mail and opens no connection, and `host` is empty.
    capture: bool,
    /// What the server did that pauses the account, such as "replied `421 …`", once
    /// [`smtp`] met a throttle reply in this send (`rule:core-classes/mail-account-limits`).
    throttled: std::cell::RefCell<Option<String>>,
}

impl Endpoint {
    /// Notes that the server's answer, `said`, pauses the account. The first note of a send
    /// stays.
    fn throttle(&self, said: &str) {
        let mut throttled = self.throttled.borrow_mut();
        if throttled.is_none() {
            *throttled = Some(said.to_owned());
        }
    }
}

/// The directive `[mail.<name>] key`, with an empty value read as absent.
///
/// Absent and blank are one answer for [`crate::cache`]'s reason: `host = ""` is
/// an operator clearing a setting, and reading it as a name would produce a
/// refusal about DNS rather than about the configuration.
fn configured(ctx: &Ctx, endpoint: &str, key: &str) -> Option<String> {
    configured_in(ctx, "mail", endpoint, key)
}

/// The directive `<family>.<endpoint>.<key>`, read as [`configured`] reads a `[mail]` one.
/// `Core\Imap` reads its `[imap.<name>]` blocks with it.
pub(crate) fn configured_in(ctx: &Ctx, family: &str, endpoint: &str, key: &str) -> Option<String> {
    ctx.config()
        .and_then(|config| config.get(&format!("{family}.{endpoint}.{key}")))
        .and_then(present)
}

/// Blank read as absent, and anything else answered **verbatim**.
///
/// The two halves are separate rules and this reader used to conflate them. A
/// blank value is a cleared setting, which is the paragraph above. A *non-blank*
/// value is the operator's, byte for byte: `password = "hunter2 "` is a
/// credential that ends in a space, `rule:config/a-secret-is-a-file-whose-content-is-the-value` is explicit that such a value
/// is kept rather than trimmed, and the boot already says `W1007` about it. This
/// function trimmed the value it returned, so the one endpoint that could have
/// used that password submitted a different one — an authentication failure at
/// the far end, from a file that plainly held the right bytes. `rule:errors/ambiguous-input-refused` is the
/// general form: input is read or refused, never repaired.
fn present(text: String) -> Option<String> {
    if text.trim().is_empty() {
        None
    } else {
        Some(text)
    }
}

/// The block `endpoint` names, once `mail.send` has been shown to grant it.
///
/// The order is the point, and it is [`nvs_runtime::capability::open_read`]'s:
/// the grant is asked **first**, so a program with no grant learns nothing about
/// which blocks exist. A name outside the grant and a name with no block behind
/// it are two different messages, and only the second is reachable by a program
/// the operator already trusted with that name.
///
/// # Errors
///
/// A catchable `RuntimeError` for an ungranted name, for a block that sets no
/// `host` or no `from`, for one that sets half a credential, and for a `tls`
/// or `auth` the boot would have refused, so a configuration that skipped
/// [`nvs_config::mail::validate`] still never sends a password in the clear.
fn endpoint_of(ctx: &Ctx, endpoint: &str, member: &str) -> Result<Endpoint, Fault> {
    // The key that [`configured`] asks the configuration for, one at a time.
    nvs_runtime::affordable(Some(endpoint.len().saturating_mul(3)), member)?;
    nvs_runtime::capability::require(
        ctx,
        nvs_config::Cap::MailSend,
        nvs_config::capability::Scope::Name(endpoint),
        member,
    )?;

    // A capture block has no `host`, and the boot refused every key only a connection reads.
    let capture = capture_of(ctx, endpoint);
    let host = match configured(ctx, endpoint, "host") {
        Some(host) => host,
        None if capture => String::new(),
        None => {
            return Err(Fault::thrown(format!(
                "{member}: no `[mail.{endpoint}]` block sets `host`, so there is no endpoint of \
                 that name to send through",
                endpoint = nvs_runtime::quoted(endpoint)
            )));
        }
    };
    let Some(from) = configured(ctx, endpoint, "from") else {
        return Err(Fault::thrown(format!(
            "{member}: `[mail.{endpoint}]` sets no `from`, and the sending identity is the \
             deployment's — there is no parameter for it"
        )));
    };
    let from = address_of(&from, "the configured `from`", member)?;

    let Ok(auth) = nvs_config::mail::auth_from(configured(ctx, endpoint, "auth").as_deref()) else {
        return Err(Fault::thrown(format!(
            "{member}: `[mail.{endpoint}] auth` is not `plain`, `login` or `xoauth2`"
        )));
    };
    let oauth = if auth == Some(Auth::XOAuth2) {
        Some(oauth::grant_of(ctx, "mail", endpoint, member)?)
    } else {
        None
    };

    // Both or neither. Half a credential is a block half-written, and reading
    // one as anonymous would submit as nobody to an endpoint the operator
    // plainly meant to log in to — which fails later, further away, and with the
    // endpoint's sentence rather than this one. An `xoauth2` block's `user` is
    // in its grant, and it has no password.
    let credential = match (
        configured(ctx, endpoint, "user"),
        configured(ctx, endpoint, "password"),
    ) {
        _ if oauth.is_some() => None,
        (Some(user), Some(password)) => Some((user, password)),
        (None, None) => None,
        (user, _) => {
            let (written, missing) = if user.is_some() {
                ("user", "password")
            } else {
                ("password", "user")
            };
            return Err(Fault::thrown(format!(
                "{member}: `[mail.{endpoint}]` sets `{written}` and no `{missing}`, and half a \
                 credential is not one"
            )));
        }
    };

    let port = configured(ctx, endpoint, "port")
        .and_then(|text| text.parse::<u16>().ok())
        .filter(|port| *port != 0)
        .unwrap_or(DEFAULT_PORT);
    let timeout = configured(ctx, endpoint, "timeout")
        .and_then(|text| duration::parse(&text).ok())
        .map(|nanos| Duration::from_nanos(nanos.unsigned_abs()))
        .filter(|bound| !bound.is_zero())
        .unwrap_or(DEFAULT_TIMEOUT);

    let signs_in = credential.is_some() || oauth.is_some();
    let written_tls = configured(ctx, endpoint, "tls");
    let tls = match nvs_config::mail::tls_from(written_tls.as_deref(), port, signs_in) {
        Some(Tls::None) if signs_in => {
            return Err(Fault::thrown(format!(
                "{member}: `[mail.{endpoint}]` sets `tls = \"none\"` and a credential, and a \
                 password is never sent without TLS"
            )));
        }
        Some(tls) => tls,
        None => {
            return Err(Fault::thrown(format!(
                "{member}: `[mail.{endpoint}] tls` is not `implicit`, `starttls` or `none`"
            )));
        }
    };
    let return_path = match configured(ctx, endpoint, "return_path") {
        Some(written) => address_of(&written, "the configured `return_path`", member)?,
        None => from.clone(),
    };

    Ok(Endpoint {
        name: endpoint.to_owned(),
        host,
        port,
        from,
        from_name: configured(ctx, endpoint, "from_name"),
        timeout,
        credential,
        oauth,
        tls,
        trust: relay_trust(ctx, endpoint),
        auth,
        return_path,
        capture,
        throttled: std::cell::RefCell::new(None),
    })
}

/// The TLS policy `[mail.<endpoint>]` describes: its `tls_ca_file` as the
/// bundle, and its relaxation keys, read from the typed tree.
fn relay_trust(ctx: &Ctx, endpoint: &str) -> CallPolicy {
    let mut trust = ctx
        .config()
        .and_then(|config| config.snapshot().config.mail.get(endpoint))
        .map(|block| {
            nvs_db::sql::block_policy(&nvs_db::sql::BlockTls {
                ca_file: None,
                pin: block.tls_pin.as_ref(),
                verify_host: block.tls_verify_host,
                verify: block.tls_verify,
                min_version: block.tls_min_version.as_deref(),
            })
        })
        .unwrap_or_default();
    trust.bundle = configured(ctx, endpoint, "tls_ca_file").map(PathBuf::from);
    trust
}

/// Whether `[mail.<endpoint>] capture = true`, read from the typed tree.
fn capture_of(ctx: &Ctx, endpoint: &str) -> bool {
    ctx.config()
        .and_then(|config| config.snapshot().config.mail.get(endpoint))
        .and_then(|block| block.capture)
        == Some(true)
}

/// Where the operator's `host` resolves to.
///
/// **No `pin_host` and no `rule:security/net-address-policy` table**, which the module doc argues in full: this
/// address came out of root-owned configuration, so the authority that would
/// have granted an exception is the one that wrote it, and every ordinary relay
/// sits inside the ranges `rule:security/net-address-policy` denies by default.
///
/// The lookup runs on the blocking pool and waits no later than `until`.
///
/// # Errors
///
/// A catchable `IOError` for a name that resolves to nothing, or whose lookup
/// is still running at `until`.
fn resolve(endpoint: &Endpoint, member: &str, until: Instant) -> Result<SocketAddr, Fault> {
    nvs_runtime::capability::resolve_host(&endpoint.host, member, Some(until))
        .map(|address| SocketAddr::new(address, endpoint.port))
        .map_err(|_| {
            SendError::of(Kind::TryLater).fault(&format!(
                "{member} could not resolve {}, which `[mail]` names as an endpoint.",
                endpoint.host
            ))
        })
}

/// Every address in the `array<string>` at `slot`, each through
/// [`address_of`].
///
/// # Errors
///
/// A [`Fault::fatal`] for an argument or element that is not what the row
/// declared, which the `array<string>` rules out from source; a catchable
/// `RuntimeError` for an element that is not an address.
fn addresses_of(
    args: &[Value],
    slot: usize,
    what: &str,
    member: &str,
) -> Result<Vec<Mailbox>, Fault> {
    let Some(array) = args[slot].array_ptr() else {
        return Err(Fault::fatal(format!(
            "{member} expected {:?} for `{what}`, got tag {}",
            Tag::Array,
            args[slot].tag_byte()
        )));
    };
    let mut found = Vec::new();
    for value in crate::str::Elements::of(array) {
        push(&mut found, mailbox_of(value, what, member)?, member)?;
    }
    Ok(found)
}

/// `item` onto `items`, once the request can afford the block a full list moves into.
///
/// # Errors
///
/// The memory limit's `FATAL`.
fn push<T>(items: &mut Vec<T>, item: T, member: &str) -> Result<(), Fault> {
    if items.len() == items.capacity() {
        let slots = items.capacity().saturating_mul(2).max(4);
        nvs_runtime::affordable(slots.checked_mul(size_of::<T>()), member)?;
    }
    items.push(item);
    Ok(())
}

/// The recipient in `value`: a `string`, which is an address only, or a [`ADDRESS`].
///
/// # Errors
///
/// A [`Fault::fatal`] for any other value, which [`RECIPIENT`] rules out from source; a catchable
/// `RuntimeError` for an address [`address_of`] refuses, and the memory limit's `FATAL`.
fn mailbox_of(value: Value, what: &str, member: &str) -> Result<Mailbox, Fault> {
    if let Some(text) = value.as_text() {
        nvs_runtime::affordable(Some(text.len()), member)?;
        return Ok(Mailbox {
            address: address_of(text, what, member)?,
            name: None,
        });
    }
    let object = crate::instance::receiver(value, &ADDRESS, what)?;
    let address = crate::instance::slot(object, ADDRESS_TEXT);
    let display = crate::instance::slot(object, ADDRESS_DISPLAY);
    let (Some(address), Some(display)) = (address.as_text(), display.as_text()) else {
        return Err(Fault::fatal(format!(
            "{member} expected two strings in the `{ADDRESS_NAME}` for `{what}`"
        )));
    };
    let size = address.len().saturating_add(display.len());
    nvs_runtime::affordable(Some(size), member)?;
    Ok(Mailbox {
        address: address_of(address, what, member)?,
        name: Some(display.to_owned()),
    })
}

/// Every message id in the `array<string>` at `slot`, in order, each through
/// [`compose::message_id_of`].
///
/// # Errors
///
/// A [`Fault::fatal`] for an argument or element that is not what the row
/// declared, which the `array<string>` rules out from source, the memory
/// limit's `FATAL`, and [`compose::message_id_of`]'s.
fn message_ids_of(
    args: &[Value],
    slot: usize,
    what: &str,
    member: &str,
) -> Result<Vec<String>, Fault> {
    let Some(array) = args[slot].array_ptr() else {
        return Err(Fault::fatal(format!(
            "{member} expected {:?} for `{what}`, got tag {}",
            Tag::Array,
            args[slot].tag_byte()
        )));
    };
    let mut found = Vec::new();
    for value in crate::str::Elements::of(array) {
        let text = value.as_text().ok_or_else(|| {
            Fault::fatal(format!(
                "{member} expected a `string` in `{what}`, got tag {}",
                value.tag_byte()
            ))
        })?;
        nvs_runtime::affordable(Some(text.len()), member)?;
        push(
            &mut found,
            compose::message_id_of(text, what, member)?,
            member,
        )?;
    }
    Ok(found)
}

/// The `string` in `slot`.
///
/// # Errors
///
/// A [`Fault::fatal`], for [`crate::http`]'s `text_of` reason: the row declares
/// the slot, so another tag is compiled-code damage rather than anything a
/// program can write.
fn text_of<'a>(args: &'a [Value], slot: usize, what: &str, member: &str) -> Result<&'a str, Fault> {
    args[slot].as_text().ok_or_else(|| {
        Fault::fatal(format!(
            "{member} expected a `string` for `{what}`, got tag {}",
            args[slot].tag_byte()
        ))
    })
}

/// The `string` in `slot`, or `None` where the option was omitted.
fn optional_of(args: &[Value], slot: usize) -> Option<&str> {
    args[slot].as_text()
}

/// What `$body` and the `text` option make: the plain text and the HTML as they are sent.
struct Body<'a> {
    /// The plain text: a `string` body or the `text` option, both borrowed from the arguments, or
    /// what [`parts::read_html`] built.
    text: Cow<'a, str>,
    /// The HTML of a `Core\Html\Markup` body, with its CSS inlined by [`css::inline`].
    html: Option<String>,
}

/// Where a member's arguments have the body, the `text` option and the `attachments` option.
struct BodySlots {
    /// `$body`.
    body: usize,
    /// The `text` option.
    text: usize,
    /// The `attachments` option.
    attachments: usize,
}

/// `send`'s [`BodySlots`].
const SEND_BODY: BodySlots = BodySlots {
    body: BODY,
    text: TEXT,
    attachments: ATTACHMENTS,
};

/// `preview`'s [`BodySlots`].
const PREVIEW_BODY: BodySlots = BodySlots {
    body: 0,
    text: 1,
    attachments: 2,
};

/// The body and the attachments of a message, read and checked. `send` and `preview` both call
/// this, so a preview cannot differ from what is sent.
///
/// # Errors
///
/// [`body_of`]'s, [`attachments_of`]'s and [`parts::check_cids`]'s.
fn message_of<'a>(
    ctx: &Ctx,
    args: &'a [Value],
    slots: &BodySlots,
    member: &str,
) -> Result<(Body<'a>, Vec<parts::Part>), Fault> {
    let (body, cids) = body_of(ctx, args, slots, member)?;
    let attachments = attachments_of(args, slots.attachments, member)?;
    parts::check_cids(&cids, &attachments, member)?;
    Ok((body, attachments))
}

/// `$body` read: a `string` is the plain text, and a `Core\Html\Markup` is the HTML, its CSS
/// inlined, with the `text` option or the text built from it. The second value is every `cid:`
/// URL the HTML uses, without `cid:`.
///
/// # Errors
///
/// A catchable `RuntimeError` for a `text` option beside a `string` body, which would be a second
/// plain text with nothing to choose between the two, [`parts::read_html`]'s, [`css::inline`]'s,
/// and a [`Fault::fatal`] for a value [`BODY_TY`] rules out from source.
fn body_of<'a>(
    ctx: &Ctx,
    args: &'a [Value],
    slots: &BodySlots,
    member: &str,
) -> Result<(Body<'a>, Vec<String>), Fault> {
    let text = optional_of(args, slots.text);
    if let Some(body) = args[slots.body].as_text() {
        if text.is_some() {
            return Err(Fault::thrown(format!(
                "{member}: `text` replaces the plain text made from an HTML body, and this body \
                 is a `string`, which is plain text already. Remove `text`, or pass the HTML as \
                 `Core\\Html\\Markup`."
            )));
        }
        let body = Body {
            text: Cow::Borrowed(body),
            html: None,
        };
        return Ok((body, Vec::new()));
    }
    let markup = crate::html::markup_slot(args[slots.body], "body")?;
    let Some(html) = markup.as_text() else {
        return Err(Fault::fatal(format!(
            "{member} expected text in the `Core\\Html\\Markup` for `body`"
        )));
    };
    let read = parts::read_html(ctx, html, member)?;
    let inlined = css::inline(ctx, html, &read, member)?;
    let body = Body {
        text: text.map_or(Cow::Owned(read.text), Cow::Borrowed),
        html: Some(inlined),
    };
    Ok((body, read.cids))
}

/// Every [`parts::ATTACHMENT`] in the `attachments` option, read back and checked again.
///
/// # Errors
///
/// [`parts::part_of`]'s, and a [`Fault::fatal`] for an argument that is not an array.
fn attachments_of(args: &[Value], slot: usize, member: &str) -> Result<Vec<parts::Part>, Fault> {
    let Some(array) = args[slot].array_ptr() else {
        return Err(Fault::fatal(format!(
            "{member} expected {:?} for `attachments`, got tag {}",
            Tag::Array,
            args[slot].tag_byte()
        )));
    };
    let mut found = Vec::new();
    for value in crate::str::Elements::of(array) {
        push(&mut found, parts::part_of(value, member)?, member)?;
    }
    Ok(found)
}

nvs_runtime::nvs_helper! {
    /// `Core\Mail::send(string $endpoint, array<string|Core\Mail\Address> $to, string $subject,
    /// string|Core\Html\Markup $body, {cc?, bcc?, replyTo?, text?, fromName?, attachments?,
    /// inReplyTo?, references?, unsubscribe?, autoSubmitted?, bounceTag?}): string` —
    /// `rule:programs/framework-core-half`'s transport and message, replacing `mail()`. It returns
    /// the `Message-ID` it wrote, without angle brackets.
    ///
    /// The order below is the whole security argument, and it is the order the
    /// module doc's second section gives: the grant is asked about `$endpoint`
    /// before any block is read, every address is parsed before a socket is
    /// opened, and the message is composed before anything is sent — so a
    /// refusal costs no connection and reveals no configuration.
    ///
    /// A recorded request files one `mail` event for the call
    /// (`rule:observability/trace-events-carry-a-kind`), with the number of recipients and
    /// whether the send returned, and never an address, the subject or the body.
    fn nvs_core_mail_send(ctx, args: [15]) -> Value, owns nvs_runtime::NvsStr, at 0 {
        let member = format!("{NAME}::send");
        let recipients = Cell::new(None);
        crate::site::watched_with(
            ctx,
            Value::null(),
            TraceKind::Mail,
            &member,
            None,
            |ctx| send(ctx, args, &member, &recipients),
            |sent| Outcome {
                recipients: recipients.get(),
                ok: Some(sent.is_some()),
                peer: args[ENDPOINT]
                    .as_text()
                    .map(|name| nvs_runtime::server_text(name).to_string()),
                ..Outcome::default()
            },
        )
    } apply(result, _subject) {
        result
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Mail::preview(string|Core\Html\Markup $body, {text?, attachments?}):
    /// Core\Mail\Preview` — the body `send` would send, through the same [`message_of`], with
    /// nothing sent and no block read.
    fn nvs_core_mail_preview(ctx, args: [3]) {
        let member = format!("{NAME}::preview");
        let (body, _attachments) = message_of(ctx, args, &PREVIEW_BODY, &member)?;
        css::preview(ctx, body.html.as_deref(), &body.text, &member)
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Mail\Address::of(string $address, string $name): Core\Mail\Address` — a recipient
    /// with a display name. The address is checked here, so a wrong one throws where it was
    /// written, and checked again by `send`.
    fn nvs_core_mail_address_of(_ctx, args: [2]) {
        let member = format!("{ADDRESS_NAME}::of");
        let address = text_of(args, 0, "address", &member)?;
        let display = text_of(args, 1, "name", &member)?;
        address_of(address, "`$address`", &member)?;
        Ok(crate::instance::build(
            &ADDRESS,
            [Value::text(address), Value::text(display)],
        ))
    }
}

/// `Core\Mail::send`'s body, which [`nvs_core_mail_send`] files the event around. `recipients`
/// is set to the number of `to`, `cc` and `bcc` addresses once all of them have been parsed.
fn send(
    ctx: &mut Ctx,
    args: &[Value],
    member: &str,
    recipients: &Cell<Option<u64>>,
) -> Result<Value, Fault> {
    let endpoint = text_of(args, ENDPOINT, "endpoint", member)?;
    let to = addresses_of(args, TO, "to", member)?;
    if to.is_empty() {
        return Err(Fault::thrown(format!(
            "{member}: `$to` is empty, and a message with no recipient is not one"
        )));
    }
    let cc = addresses_of(args, CC, "cc", member)?;
    let bcc = addresses_of(args, BCC, "bcc", member)?;
    recipients.set(u64::try_from(to.len() + cc.len() + bcc.len()).ok());
    let reply_to = if args[REPLY_TO].tag() == Some(Tag::Null) {
        None
    } else {
        Some(mailbox_of(args[REPLY_TO], "replyTo", member)?)
    };
    let subject = text_of(args, SUBJECT, "subject", member)?;
    let (body, attachments) = message_of(ctx, args, &SEND_BODY, member)?;
    let in_reply_to = match optional_of(args, IN_REPLY_TO) {
        Some(id) => Some(compose::message_id_of(id, "inReplyTo", member)?),
        None => None,
    };
    let references = message_ids_of(args, REFERENCES, "references", member)?;
    let unsubscribe = match optional_of(args, UNSUBSCRIBE) {
        Some(url) => Some(compose::unsubscribe_of(url, member)?),
        None => None,
    };
    let auto_submitted = args[AUTO_SUBMITTED].as_bool().ok_or_else(|| {
        Fault::fatal(format!(
            "{member} expected a `bool` for `autoSubmitted`, got tag {}",
            args[AUTO_SUBMITTED].tag_byte()
        ))
    })?;

    let bounce_tag = optional_of(args, BOUNCE_TAG);

    let configured = endpoint_of(ctx, endpoint, member)?;
    let sender = smtp::bounce_sender(&configured.return_path, bounce_tag, member)?;
    let from_name = optional_of(args, FROM_NAME).or(configured.from_name.as_deref());
    let mut random = [0_u8; 16];
    crate::random::draw(ctx, |rng| rand::Rng::fill_bytes(rng, &mut random));
    let message_id = compose::message_id(random, &configured.from);
    // The addresses are copied once more, into the envelope or into the kept message.
    let envelope_size = to
        .iter()
        .chain(&cc)
        .chain(&bcc)
        .map(|each| each.address.len() + size_of::<String>())
        .fold(0, usize::saturating_add);

    // Under `nvs test`, and for a `capture = true` block, the message is kept and no connection
    // is opened, so a test never reaches a real person
    // (`rule:testing/a-test-reads-its-logs-and-mail`). The grant, the block and every address
    // were checked above, as they are in production.
    let test_records = ctx.test_records().cloned();
    let account = account::key(
        &configured.host,
        configured_in(ctx, "mail", endpoint, "user").as_deref(),
        &configured.from,
    );
    // A reply `Core\Test::answerMail` gave is the server's answer to this message, so the send
    // throws its `SendError` and keeps nothing. Once every answer is taken, sends are kept again.
    // A throttle reply after the final `.` pauses the account for the rest of the test, as it
    // does in production: a `421`, a `451` or a 4xx with a `4.7.x` status. An answer is taken
    // before the pause is read: the test asked for each answer, so a pause an earlier answer
    // started does not hide the ones after it.
    if let Some(answer) = test_records
        .as_ref()
        .and_then(|records| records.take_mail_answer())
    {
        return Err(match answer {
            nvs_runtime::test_records::MailAnswer::Reply(line) => {
                if let Some(records) = &test_records
                    && send_error::answer_code(&line)
                        .is_some_and(|code| smtp::throttles(code, &line))
                {
                    let now = Instant::now();
                    let last = records.mail_paused(&account);
                    let length = account::next_pause(send_error::RETRY_AFTER, last, now);
                    records.pause_mail(&account, now + length, length);
                }
                send_error::answered(Some(&line), member)
            }
            nvs_runtime::test_records::MailAnswer::Lost => send_error::answered(None, member),
        });
    }
    // A test's pause belongs to the test: a send during it throws as in production, and the
    // next test starts with none.
    if let Some((at, _)) = test_records
        .as_ref()
        .and_then(|records| records.mail_paused(&account))
    {
        let now = Instant::now();
        if now < at {
            return Err(paused(member, endpoint, at.saturating_duration_since(now)));
        }
    }
    if test_records.is_some() || configured.capture {
        let copied = [
            body.text.len(),
            subject.len(),
            from_name.map_or(0, str::len),
        ]
        .into_iter()
        .fold(envelope_size, usize::saturating_add);
        nvs_runtime::affordable(Some(copied), member)?;
        let addresses = |list: &[Mailbox]| {
            list.iter()
                .map(|each| each.address.clone())
                .collect::<Vec<_>>()
        };
        let kept = nvs_runtime::test_records::KeptMail {
            endpoint: endpoint.to_owned(),
            to: addresses(&to),
            subject: subject.to_owned(),
            text: body.text.into_owned(),
            cc: addresses(&cc),
            bcc: addresses(&bcc),
            reply_to: reply_to.map(|each| each.address),
            html: body.html,
            message_id: message_id.clone(),
            from_name: from_name.map(str::to_owned),
            attachments: attachments
                .into_iter()
                .map(|part| nvs_runtime::test_records::KeptPart {
                    name: part.name,
                    media_type: part.media_type,
                    data: part.data,
                    content_id: part.content_id,
                })
                .collect(),
            in_reply_to,
            references,
            unsubscribe,
            auto_submitted,
            bounce_tag: bounce_tag.map(str::to_owned),
        };
        match test_records {
            Some(records) => records.mail(kept),
            None => capture::spool(ctx, &configured.from, args[BODY], &kept, member)?,
        }
        return Ok(Value::text(&message_id));
    }

    let signer = dkim::signer_of(ctx, endpoint, &configured.from, member)?;
    let sent_at = SystemTime::now();
    let message = compose(
        &compose::Headers {
            from: &configured.from,
            from_name,
            to: &to,
            cc: &cc,
            reply_to: reply_to.as_ref(),
            subject,
            message_id: &message_id,
            in_reply_to: in_reply_to.as_deref(),
            references: &references,
            unsubscribe: unsubscribe.as_deref(),
            auto_submitted,
            now: sent_at,
        },
        &compose::Body {
            text: &body.text,
            html: body.html.as_deref(),
            attachments: &attachments,
        },
        member,
    )?;
    // A block with a DKIM key signs the message as `DATA` carries it.
    let message = match &signer {
        Some(signer) => dkim::sign(signer, &message, sent_at, member)?,
        None => message,
    };

    // Bcc reaches the envelope and no header, which is the whole of what
    // makes it blind — the header set above never names it.
    nvs_runtime::affordable(Some(envelope_size), member)?;
    let envelope: Vec<String> = to
        .iter()
        .chain(&cc)
        .chain(&bcc)
        .map(|each| each.address.clone())
        .collect();

    // The configured `timeout` bounds the whole exchange. The scheduler
    // bounds every park under it by the request's wall deadline, and ends
    // the request there (`rule:errors/on-limit`). The name lookup runs off
    // the core, so it also stops at the request's wall deadline itself.
    let now = Instant::now();
    let until = now + configured.timeout;
    let lookup_until = ctx
        .off_core_deadline()
        .map_or(until, |wall| until.min(wall));
    // The account's `[mail.<name>.limits]` count this send before any connection is opened, and
    // a full limit waits or throws `TryLater` here.
    let limits = limits_of(ctx, endpoint);
    let pool = pool_of(ctx, endpoint);
    // A block that writes no limit, on an account with no pause this process knows of, pays
    // nothing for limits: no store round trip and no lock of the table.
    let unlimited = limits.windows.is_empty()
        && !limits.connections_written
        && !account::process().flagged(&account, now);
    let store = if unlimited {
        None
    } else {
        shared_key(ctx, &account, endpoint, member)?
    };
    let slots = Slots {
        endpoint,
        account: &account,
        limits: &limits,
        recipients: u64::try_from(envelope.len()).unwrap_or(u64::MAX),
        acquire: pool.acquire,
        until,
        store: store.as_ref(),
        lease: pool.lifetime + configured.timeout,
        unlimited,
    };
    if !unlimited {
        take_slots(ctx, &slots, member)?;
    }
    let address = resolve(&configured, member, lookup_until)?;
    let lease = lease_for(ctx, endpoint, &configured.trust, until, member)?;
    let mut connect = || connection_for(ctx, &slots, member);
    // In a process with more cores that may send than the account's `connections`, an idle
    // session could hold a place a send on another core waits for, so the session closes after
    // the send. The cores are serving cores, worker cores and the program's own thread, and
    // queue workers run on them. A send with no limits takes no place, so it always keeps.
    let keep = unlimited || pool::keeps(nvs_host::worker::task_cores_bound(), limits.connections);
    let sent = pool::deliver(
        lease,
        now,
        address,
        &configured,
        &smtp::Envelope {
            sender: &sender,
            recipients: &envelope,
        },
        &message,
        &mut connect,
        keep,
        member,
    );
    if sent.is_err()
        && let Some(said) = configured.throttled.take()
    {
        pause(ctx, &slots, &said, member);
    }
    sent?;
    Ok(Value::text(&message_id))
}

/// The `TryLater` a send to a paused account throws, with the time left.
fn paused(member: &str, endpoint: &str, left: Duration) -> Fault {
    let mut error = SendError::of(Kind::TryLater);
    error.wait = Some(left);
    error.fault(&format!(
        "{member}: the mail server asked the account of block `{endpoint}` to wait."
    ))
}

/// Pauses every send of the account after the server `said` something that throttles it, in
/// `[cache.shared]` where it is configured and in this process otherwise, and writes one
/// `warning` record that names the block, the reply and the end of the pause.
fn pause(ctx: &mut Ctx, slots: &Slots<'_>, said: &str, member: &str) {
    let now = Instant::now();
    let wait = send_error::RETRY_AFTER;
    // A send with no limits did not open the store, so the pause opens it here.
    let opened = if slots.unlimited {
        shared_key(ctx, slots.account, slots.endpoint, member)
            .ok()
            .flatten()
    } else {
        None
    };
    let counted = slots.store.or(opened.as_ref());
    let shared = counted.and_then(|Counted { store, key }| {
        crate::cache::on_shared(store, NAME, "send", |open| {
            shared::drain(open);
            shared::pause(open, key, wait)
        })
        .ok()
    });
    // A send with no limits reads the pause only while this process has its flag.
    if let Some(left) = shared {
        account::process().flag(slots.account, now + left);
    }
    // A store that did not answer still pauses this process.
    let left = shared.unwrap_or_else(|| {
        let set = account::process().pause(slots.account, wait, now);
        set.until.saturating_duration_since(now)
    });
    let endpoint = slots.endpoint;
    log_pause(
        ctx,
        nvs_render::Level::Warn,
        &format!(
            "The mail account of block `{endpoint}` is paused until {}, because the server {said}. \
             Every send of the account throws `TryLater` until then.",
            wall_clock(left)
        ),
    );
}

/// The wall-clock time `after` from now, in UTC, such as `2026-12-06T10:15:00Z`.
fn wall_clock(after: Duration) -> String {
    let at = SystemTime::now() + after;
    at.duration_since(SystemTime::UNIX_EPOCH)
        .ok()
        .and_then(|since| jiff::Timestamp::from_second(i64::try_from(since.as_secs()).ok()?).ok())
        .map_or_else(
            || format!("{} seconds from now", after.as_secs()),
            |at| at.to_string(),
        )
}

/// Writes one record about an account's pause with the log's own writer, so it reaches
/// `[log] target` and the debug viewer.
fn log_pause(ctx: &mut Ctx, level: nvs_render::Level, line: &str) {
    let mut record = nvs_render::Record::at(level);
    record.envelope.message = Some(nvs_render::Rendered::new(line));
    ctx.stamp_envelope(&mut record.envelope);
    let _dropped = ctx.write_log_record(&record);
}

/// The block's `[mail.<name>.limits]`, or no window limit and the default connection cap where
/// the typed tree has no such block.
fn limits_of(ctx: &Ctx, endpoint: &str) -> nvs_config::mail::Limits {
    let none = std::collections::BTreeMap::new();
    ctx.config()
        .and_then(|config| config.snapshot().config.mail.get(endpoint))
        .and_then(|block| nvs_config::mail::limits_for(endpoint, block, &none).ok())
        .unwrap_or_default()
}

/// The block's `[mail.<name>.pool]`. Its `acquire` is how long a send waits for a connection, and
/// for a free place under a limit. Its `lifetime` bounds a connection lease in `[cache.shared]`.
fn pool_of(ctx: &Ctx, endpoint: &str) -> nvs_config::db::PoolBounds {
    let none = std::collections::BTreeMap::new();
    ctx.config()
        .and_then(|config| config.snapshot().config.mail.get(endpoint))
        .and_then(|block| nvs_config::mail::pool_for(endpoint, block, &none).ok())
        .unwrap_or(nvs_config::mail::POOL_DEFAULTS)
}

/// The shared store of `[cache.shared]`, opened, and the account's key in it, or `None` where no store is configured and this process counts alone.
///
/// # Errors
///
/// [`unreachable_store`]'s `TryLater` for a store that cannot be reached.
fn shared_key(
    ctx: &Ctx,
    account: &str,
    endpoint: &str,
    member: &str,
) -> Result<Option<Counted>, Fault> {
    #[cfg(test)]
    STORE_OPENS.with(|opens| opens.set(opens.get() + 1));
    match crate::cache::open_for_runtime(ctx, member) {
        Ok(None) => Ok(None),
        Ok(Some(store)) => Ok(Some(Counted {
            store,
            key: shared::key(crate::cache::application(ctx), account),
        })),
        Err(fault) => match fault.text() {
            Some(why) if !matches!(fault, Fault::Fatal(_)) => {
                Err(unreachable_store(member, endpoint, why))
            }
            _ => Err(fault),
        },
    }
}

#[cfg(test)]
thread_local! {
    /// How often this thread's sends opened `[cache.shared]` for an account, each the start of
    /// at least one store round trip.
    static STORE_OPENS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// One line for each block of `config` with a `[mail.<name>.limits]` table, which says where its
/// account is counted. A server writes each to its log once, as it starts.
#[must_use]
pub fn limits_notes(config: &nvs_config::tree::Config) -> Vec<String> {
    let shared = config
        .cache
        .as_ref()
        .and_then(|cache| cache.shared.as_ref())
        .and_then(|shared| shared.url.as_deref())
        .is_some_and(|url| !url.trim().is_empty());
    config
        .mail
        .iter()
        .filter(|(_, block)| block.limits.is_some())
        .map(|(name, _)| {
            if shared {
                format!(
                    "The mail account of block `{name}` keeps to `[mail.{name}.limits]` across \
                     every server. The count is in `[cache.shared]`."
                )
            } else {
                format!(
                    "The mail account of block `{name}` keeps to `[mail.{name}.limits]` in each \
                     server process alone. Set `[cache.shared] url` to count across servers."
                )
            }
        })
        .collect()
}

/// How long a send waits after `[cache.shared]` did not answer: one minute.
const STORE_WAIT: Duration = Duration::from_secs(60);

/// The `TryLater` a send throws when `[cache.shared]` cannot be reached to count it. A limit that
/// quietly stops limiting is worse than a delay
/// (`rule:core-classes/ratelimit-unreachable-store-throws`).
fn unreachable_store(member: &str, endpoint: &str, why: &str) -> Fault {
    let mut error = SendError::of(Kind::TryLater);
    error.wait = Some(STORE_WAIT);
    error.fault(&format!(
        "{member}: the limits of the account of block `{endpoint}` are counted in \
         `[cache.shared]`, and the store did not answer ({why})."
    ))
}

/// Where the shared store counts an account: the store, and the account's key in it.
struct Counted {
    store: crate::cache::SharedStore,
    key: Vec<u8>,
}

/// What one send is counted against: its account, the block's limits, its recipients, how long
/// it may wait, and the store that counts it.
struct Slots<'a> {
    endpoint: &'a str,
    account: &'a str,
    limits: &'a nvs_config::mail::Limits,
    recipients: u64,
    acquire: Duration,
    until: Instant,
    /// Where `[cache.shared]` counts the account, or `None` where this process counts alone.
    store: Option<&'a Counted>,
    /// How long a connection lease in the store lasts: the pool's `lifetime` and the `timeout`.
    lease: Duration,
    /// Whether the block writes no limit and the account has no pause this process knows of, so
    /// the send counts nothing and opens no store.
    unlimited: bool,
}

impl Slots<'_> {
    /// Takes the send's places in this process's table, or in the store, and ends first every
    /// lease this core closed since its last store call.
    fn take(&self, member: &str, now: Instant) -> Result<account::Take, Fault> {
        let Some(Counted { store, key }) = self.store else {
            return Ok(account::process().take(self.account, self.limits, self.recipients, now));
        };
        let taken = crate::cache::on_shared(store, NAME, "send", |open| {
            shared::drain(open);
            shared::take(open, key, self.limits, self.recipients)
        })
        .map_err(|fault| self.unreachable(member, &fault))?;
        Ok(match taken {
            shared::Answer::Taken => account::Take::Taken,
            shared::Answer::Resumed => account::Take::Resumed,
            shared::Answer::Full { wait, limit } => account::Take::Full {
                at: now + wait,
                limit,
            },
            shared::Answer::Paused { left } => account::Take::Paused { at: now + left },
            shared::Answer::Slowed { wait, rate } => account::Take::Slowed {
                at: now + wait,
                rate,
            },
        })
    }

    /// A place for one more connection: a lease in the store for a written `connections`, and
    /// this process's table for the default cap. `None` when the account has its cap open.
    fn connect(&self, member: &str) -> Result<Option<account::Connection>, Fault> {
        let cap = self.limits.connections;
        let Some(Counted { store, key }) = self.store.filter(|_| self.limits.connections_written)
        else {
            return Ok(account::process().connect(self.account, cap));
        };
        let id = shared::lease_id();
        let taken = crate::cache::on_shared(store, NAME, "send", |open| {
            shared::drain(open);
            shared::connect(open, key, cap, &id, self.lease)
        })
        .map_err(|fault| self.unreachable(member, &fault))?;
        Ok(taken.then(|| account::Connection::leased(key.clone(), id)))
    }

    fn unreachable(&self, member: &str, fault: &Fault) -> Fault {
        unreachable_store(member, self.endpoint, fault.text().unwrap_or("no reply"))
    }
}

/// The first wait of a send that waits for a connection of its account. Another core frees the
/// connection, and a core cannot wake a task on another core, so the wait is a poll.
const CONNECTION_POLL: Duration = Duration::from_millis(50);

/// The longest wait between two checks for a connection.
const LONGEST_POLL: Duration = Duration::from_secs(1);

/// How long a send that has `waited` for a connection waits before it checks again: 50 ms for
/// the first 100 ms, then as long as it has waited, up to a second. A connection that frees in
/// the first 100 ms is taken within 50 ms. A send that has waited a second checks once a second,
/// so it costs one store round trip a second where a fixed 50 ms cost twenty.
fn connection_poll(waited: Duration) -> Duration {
    if waited < 2 * CONNECTION_POLL {
        CONNECTION_POLL
    } else {
        waited.min(LONGEST_POLL)
    }
}

/// Takes the send's places under every `[mail.<name>.limits]` window of its account, and waits
/// for a place that frees within `acquire`.
///
/// # Errors
///
/// A `RuntimeError` when the recipients alone are over a limit. A `SendError` of kind `TryLater`
/// with the time until the free place when it is further away than `acquire`.
fn take_slots(ctx: &mut Ctx, slots: &Slots<'_>, member: &str) -> Result<(), Fault> {
    let endpoint = slots.endpoint;
    if let Some(limit) = account::over_alone(slots.limits, slots.recipients) {
        return Err(Fault::thrown(format!(
            "{member}: the message has {} recipients, and the account of block `{endpoint}` \
             allows `{} = {}`. Send it as several messages.",
            slots.recipients, limit.key, limit.most
        )));
    }
    loop {
        let now = Instant::now();
        let (at, reached) = match slots.take(member, now)? {
            account::Take::Taken => return Ok(()),
            account::Take::Resumed => {
                log_pause(
                    ctx,
                    nvs_render::Level::Info,
                    &format!(
                        "The pause of the mail account of block `{endpoint}` ended. The account \
                         sends slowly at first, and faster each minute."
                    ),
                );
                return Ok(());
            }
            account::Take::Full { at, limit } => {
                (at, format!("reached `{} = {}`", limit.key, limit.most))
            }
            account::Take::Slowed { at, rate } => (
                at,
                format!(
                    "starts again after a pause, and sends at most {rate} message(s) a minute \
                     for now"
                ),
            ),
            account::Take::Paused { at } => {
                return Err(paused(member, endpoint, at.saturating_duration_since(now)));
            }
        };
        let full = |wait: Duration| {
            let mut error = SendError::of(Kind::TryLater);
            error.wait = Some(wait);
            error.fault(&format!(
                "{member}: the account of block `{endpoint}` {reached}."
            ))
        };
        match account::plan(at, now, slots.acquire, slots.until) {
            account::Step::TryLater(wait) => return Err(full(wait)),
            account::Step::Wait(at) => wait_until(ctx, at)?,
        }
    }
}

/// Waits until `at`. On a core the running task parks, and a cancelled task ends the wait with
/// its cancellation. A thread with no runtime host, such as a `#[test]`'s, has no core to give
/// back, so it sleeps, as `nvs_host::timer::park_until` does off a core. Each caller bounds `at`
/// by its `acquire` and its `until`, so the sleep is bounded too.
///
/// # Errors
///
/// [`Ctx::cancel`]'s status for a task cancelled while it waits.
fn wait_until(ctx: &mut Ctx, at: Instant) -> Result<(), Fault> {
    match nvs_runtime::host::with_current(|host| host.park(Some(at))) {
        Some(nvs_runtime::host::Woken::Cancelled) => Err(ctx.cancel()),
        Some(_) => Ok(()),
        None => {
            std::thread::sleep(at.saturating_duration_since(Instant::now()));
            Ok(())
        }
    }
}

/// A place for one more open connection of the send's account, after a wait of up to `acquire`.
///
/// # Errors
///
/// A `SendError` of kind `TryLater` with a wait of [`NO_CONNECTION_WAIT`] when the account has
/// its `connections` open in this process and none closes within `acquire`, or before `until`.
fn connection_for(
    ctx: &mut Ctx,
    slots: &Slots<'_>,
    member: &str,
) -> Result<account::Connection, Fault> {
    let endpoint = slots.endpoint;
    let cap = slots.limits.connections;
    let started = Instant::now();
    let deadline = slots.until.min(started + slots.acquire);
    loop {
        if let Some(connection) = slots.connect(member)? {
            return Ok(connection);
        }
        let place = if slots.store.is_some() && slots.limits.connections_written {
            "across the servers that share `[cache.shared]`"
        } else {
            "in this server process"
        };
        let full = || {
            let mut error = SendError::of(Kind::TryLater);
            error.wait = Some(NO_CONNECTION_WAIT);
            error.fault(&format!(
                "{member}: the account of block `{endpoint}` already has {cap} connections open \
                 {place}, and none closed in time. Raise `[mail.{endpoint}.limits] connections` \
                 if the provider allows more."
            ))
        };
        let now = Instant::now();
        if now >= deadline {
            return Err(full());
        }
        let park = deadline.min(now + connection_poll(now.saturating_duration_since(started)));
        wait_until(ctx, park)?;
    }
}

/// A slot in `[mail.<name>]`'s pool on this core, under the block's bounds and the configuration
/// generation that declared it. A block the typed tree does not have is read as `pool = false`.
/// The key includes the block's TLS policy, so a session opened under a relaxation never serves
/// one that verifies (`rule:security/tls-trust-is-relaxed-only-under-a-host-grant`).
///
/// # Errors
///
/// A `SendError` of kind `TryLater` with a wait of [`NO_CONNECTION_WAIT`] when the block already
/// has its `max` of sessions on this core and none frees within its `acquire`, or before `until`.
fn lease_for(
    ctx: &mut Ctx,
    endpoint: &str,
    trust: &CallPolicy,
    until: Instant,
    member: &str,
) -> Result<nvs_runtime::pool::Lease, Fault> {
    let none = std::collections::BTreeMap::new();
    let snapshot = ctx
        .config()
        .map(|config| std::sync::Arc::clone(config.snapshot()));
    let bounds = snapshot
        .as_ref()
        .and_then(|snapshot| snapshot.config.mail.get(endpoint))
        .and_then(|block| nvs_config::mail::pool_for(endpoint, block, &none).ok())
        .unwrap_or(nvs_config::db::PoolBounds::OFF);
    let key = format!("mail:{endpoint}:{:016x}", trust.fingerprint());
    let ticket = match &snapshot {
        Some(snapshot) => nvs_runtime::pool::Ticket::for_block(snapshot, &key, bounds),
        None => nvs_runtime::pool::Ticket::for_settings(key, None, bounds),
    };
    // A session unused for `IDLE_TIME` is not reused, so the pool closes it then, and a quiet
    // core holds none past it.
    let ticket = ticket.closed_when_unused_for(pool::IDLE_TIME);
    let max = bounds.max;
    let full = |waited: &str| {
        let mut error = SendError::of(Kind::TryLater);
        error.wait = Some(NO_CONNECTION_WAIT);
        error.fault(&format!(
            "{member}: `[mail.{endpoint}]` already has its `max` of {max} connections open on \
             this core, and {waited}. Raise `[mail.{endpoint}.pool] max`, or send fewer \
             messages at once."
        ))
    };
    match nvs_runtime::pool::admit(ticket.clone()) {
        Some(lease) => Ok(lease),
        None => crate::db::pool::wait_for_slot(ctx, ticket, &full, Some(until)),
    }
}

#[cfg(test)]
mod tests {
    use nvs_runtime::OwnedValue;

    use super::*;

    mod mail_limit;
    mod mail_pause;

    /// A send that waits for a connection checks after 50 ms twice, then doubles its wait up to
    /// a second. The clock here is the sum of the waits, so the case runs in no time.
    // covers: [mail.<name>.limits]
    #[test]
    fn a_waiter_doubles_its_wait_up_to_a_second() {
        let mut waited = Duration::ZERO;
        let mut waits = Vec::new();
        let mut checks = Vec::new();
        for _ in 0..9 {
            let wait = connection_poll(waited);
            waits.push(wait.as_millis());
            waited += wait;
            checks.push(waited.as_millis());
        }
        assert_eq!(waits, [50, 50, 100, 200, 400, 800, 1000, 1000, 1000]);
        // A connection that frees at any instant of the first 100 ms is seen within 50 ms.
        for freed in 1..=100 {
            let seen = checks
                .iter()
                .find(|at| **at >= freed)
                .expect("a check after it");
            assert!(seen - freed <= 50, "freed at {freed} ms, seen at {seen} ms");
        }
    }

    /// `rule:programs/framework-core-half`'s rule, over the two halves that could break it: the
    /// endpoint is a *name* the grant answers about, and there is no parameter
    /// anywhere on the row through which a program could name a host.
    ///
    /// An acceptance check in a goal file under `docs/goals/`, and it asserts the
    /// **absence** deliberately: a later slice adding a `host` option would
    /// leave every other test in this file green.
    // covers: Core\Mail::send
    #[test]
    fn mail_sends_against_an_operator_named_endpoint_and_no_other() {
        let row = CLASS.methods[0];
        assert_eq!(row.name, "send");

        // Nothing on the surface names where the mail goes out through.
        let named: Vec<&str> = row
            .names
            .iter()
            .copied()
            .chain(OPTIONS.iter().map(|option| option.name))
            .collect();
        for forbidden in ["host", "port", "server", "url", "relay", "smtp", "from"] {
            assert!(
                !named.contains(&forbidden),
                "`{forbidden}` is on Core\\Mail::send's surface, so the endpoint is no longer the \
                 operator's alone"
            );
        }

        // The one thing that selects a deployment refuses a tainted argument.
        assert!(
            matches!(row.params[ENDPOINT], CoreTy::Text(Qual::Sink)),
            "the endpoint name must be a sink: it chooses between operator blocks"
        );

        // And it is granted by name, under `mail.send` and nothing wider.
        let capability = crate::registry::CAPABILITIES
            .iter()
            .find(|(class, member, _)| *class == NAME && *member == "send")
            .expect("Core\\Mail::send has a capability row");
        assert_eq!(capability.2, Some(nvs_config::Cap::MailSend));
    }

    /// `send` returns the `Message-ID` it wrote: 32 hex digits, `@`, and the domain of the
    /// block's `from`, as punycode. Each send has its own id, under `nvs test` too. A named
    /// recipient is kept by its address, and a name written inside an address string throws.
    // covers: Core\Mail::send, Core\Mail\Address::of
    #[test]
    fn send_returns_the_message_id() {
        let mut ctx = Ctx::buffered();
        ctx.set_config(crate::tests::granting(
            "[capabilities.mail]\nsend = [\"site\"]\n\n[mail.site]\nhost = \"mail.example.com\"\n\
             from = \"noreply@bücher.example\"\n",
        ));
        let records = nvs_runtime::test_records::TestRecords::new();
        ctx.set_test_records(std::rc::Rc::clone(&records));

        let address = [Value::text("ada@example.com"), Value::text("Ada Lovelace")];
        let named = nvs_runtime::call(nvs_core_mail_address_of::HELPER, &mut ctx, &address)
            .expect("a valid address");
        release(address);
        let mut to = nvs_runtime::NvsArray::new();
        to.append(named);
        to.append(Value::text("bo@example.com"));
        let empty = || Value::array(nvs_runtime::NvsArray::new());
        let args = [
            Value::text("site"),
            Value::array(to),
            Value::text("Welcome"),
            Value::text("Hello."),
            empty(),
            empty(),
            Value::null(),
            Value::null(),
            Value::null(),
            empty(),
            Value::null(),
            empty(),
            Value::null(),
            Value::bool(true),
            Value::null(),
        ];
        let sent =
            nvs_runtime::call(nvs_core_mail_send::HELPER, &mut ctx, &args).expect("a kept send");
        let id = sent.as_text().expect("send returns a string").to_owned();
        let (random, domain) = id.split_once('@').expect("the id is local@domain");
        assert_eq!(
            domain, "xn--bcher-kva.example",
            "the domain of `from`, as punycode"
        );
        assert!(
            random.len() == 32 && random.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "{id}"
        );
        assert!(compose::message_id_of(&id, "inReplyTo", "Core\\Mail::send").is_ok());
        assert_eq!(
            records.sent()[0].to,
            ["ada@example.com", "bo@example.com"],
            "a named recipient is kept by its address"
        );

        let again =
            nvs_runtime::call(nvs_core_mail_send::HELPER, &mut ctx, &args).expect("a kept send");
        assert_ne!(
            again.as_text(),
            Some(id.as_str()),
            "each message has its own id"
        );

        let written = [Value::text("Ada <ada@example.com>"), Value::text("Ada")];
        let refused = nvs_runtime::call(nvs_core_mail_address_of::HELPER, &mut ctx, &written);
        release(written);
        assert!(
            refused.is_err(),
            "a name inside the address string is not read"
        );

        release(args.into_iter().chain([sent, again]));
    }

    /// A context that grants the block `site` under `nvs test`, and `fs.read` over `read` when it
    /// is given, with the records its sends are kept in.
    fn kept_site(
        read: Option<&std::path::Path>,
    ) -> (Ctx, std::rc::Rc<nvs_runtime::test_records::TestRecords>) {
        let mut ctx = Ctx::buffered();
        let fs = read.map_or_else(String::new, |dir| {
            format!("[capabilities.fs]\nread = ['{}']\n\n", dir.display())
        });
        ctx.set_config(crate::tests::granting(&format!(
            "{fs}[capabilities.mail]\nsend = [\"site\"]\n\n[mail.site]\nhost = \
             \"mail.example.com\"\nfrom = \"noreply@example.com\"\n"
        )));
        let records = nvs_runtime::test_records::TestRecords::new();
        ctx.set_test_records(std::rc::Rc::clone(&records));
        (ctx, records)
    }

    /// `send`'s fifteen arguments to `ada@example.com` through `site`, with `body`, the `text`
    /// option and the `attachments` option. Every other option is omitted.
    fn send_args(body: Value, text: Value, attachments: Vec<Value>) -> [Value; 15] {
        let mut to = nvs_runtime::NvsArray::new();
        to.append(Value::text("ada@example.com"));
        let mut list = nvs_runtime::NvsArray::new();
        for each in attachments {
            list.append(each);
        }
        let empty = || Value::array(nvs_runtime::NvsArray::new());
        [
            Value::text("site"),
            Value::array(to),
            Value::text("Your order"),
            body,
            empty(),
            empty(),
            Value::null(),
            text,
            Value::null(),
            Value::array(list),
            Value::null(),
            empty(),
            Value::null(),
            Value::bool(true),
            Value::null(),
        ]
    }

    /// Frees every value of a test.
    pub(super) fn release(values: impl IntoIterator<Item = Value>) {
        for value in values {
            #[expect(unsafe_code, reason = "each test owns every value it passes here")]
            // SAFETY: each value carries the one reference its test made or was given, and the
            // handle adopts it and frees it at once.
            drop(unsafe { OwnedValue::from_raw(value) });
        }
    }

    /// `html` as a `Core\Html\Markup`.
    fn markup(html: &str) -> Value {
        crate::instance::build(&crate::html::MARKUP, [Value::text(html)])
    }

    /// A `Core\Html\Markup` body is sent as HTML, with a plain text built from it.
    // covers: Core\Mail::send
    #[test]
    fn a_markup_body_sends_html_and_generated_text() {
        let (mut ctx, records) = kept_site(None);
        let html =
            "<p>Hello <b>Ada</b>.</p><p><a href=\"https://example.com/o/1\">Your order</a></p>";
        let args = send_args(markup(html), Value::null(), Vec::new());
        let sent =
            nvs_runtime::call(nvs_core_mail_send::HELPER, &mut ctx, &args).expect("a kept send");
        {
            let kept = &records.sent()[0];
            assert_eq!(kept.html.as_deref(), Some(html));
            assert_eq!(
                kept.text,
                "Hello Ada.\n\nYour order (https://example.com/o/1)\n"
            );
        }
        release(args.into_iter().chain([sent]));
    }

    /// A `string` body is sent as plain text alone, with no HTML part, and a body that looks like
    /// HTML is still text. With a `string` body, the `text` option throws.
    // covers: Core\Mail::send
    #[test]
    fn a_string_body_sends_plain_text_only() {
        let (mut ctx, records) = kept_site(None);
        let args = send_args(Value::text("<b>Hi</b>"), Value::null(), Vec::new());
        let sent =
            nvs_runtime::call(nvs_core_mail_send::HELPER, &mut ctx, &args).expect("a kept send");
        {
            let kept = &records.sent()[0];
            assert_eq!(kept.text, "<b>Hi</b>");
            assert_eq!(kept.html, None);
        }
        let both = send_args(Value::text("Hi"), Value::text("Hi"), Vec::new());
        assert!(nvs_runtime::call(nvs_core_mail_send::HELPER, &mut ctx, &both).is_err());
        assert_eq!(records.sent().len(), 1, "a refused send keeps nothing");
        release(args.into_iter().chain(both).chain([sent]));
    }

    /// `preview` returns the HTML and the plain text `send` sends, its CSS inlined, and the rules
    /// left in `<style>`. A string body has no HTML, and a stylesheet `<link>` throws in both.
    // covers: Core\Mail::preview, Core\Mail::send, Core\Mail\Preview::html, Core\Mail\Preview::text, Core\Mail\Preview::keptCss, Core\Mail\Preview::unusedCss
    #[cfg_attr(
        miri,
        ignore = "`css-inline` builds selectors with `servo_arc`, which breaks the Stacked Borrows rules Miri checks"
    )]
    #[test]
    fn preview_returns_what_send_puts_in_the_message() {
        let (mut ctx, records) = kept_site(None);
        let html = "<style>p { color: red } a:hover { color: blue }</style>\
                    <p>Hello <a href=\"https://example.com\">Ada</a>.</p>";
        let args = send_args(markup(html), Value::null(), Vec::new());
        let sent =
            nvs_runtime::call(nvs_core_mail_send::HELPER, &mut ctx, &args).expect("a kept send");
        let shown = [
            markup(html),
            Value::null(),
            Value::array(nvs_runtime::NvsArray::new()),
        ];
        let preview =
            nvs_runtime::call(nvs_core_mail_preview::HELPER, &mut ctx, &shown).expect("a preview");
        let mut read = |helper: usize| {
            nvs_runtime::call(css::HELPERS[helper], &mut ctx, &[preview]).expect("a reader")
        };
        let (html_of, text_of, kept_of) = (read(0), read(1), read(2));
        {
            let kept = &records.sent()[0];
            let inlined = crate::html::markup_slot(html_of, "html").expect("a Markup");
            assert_eq!(inlined.as_text(), kept.html.as_deref());
            assert!(
                kept.html
                    .as_deref()
                    .is_some_and(|sent| sent.contains("color: red"))
            );
            assert_eq!(text_of.as_text(), Some(kept.text.as_str()));
            let rules: Vec<_> = crate::str::Elements::of(kept_of.array_ptr().expect("a list"))
                .map(|rule| rule.as_text().expect("a rule").to_owned())
                .collect();
            assert_eq!(rules, ["a:hover { color: blue; }"]);
        }

        let plain = [
            Value::text("Hi"),
            Value::null(),
            Value::array(nvs_runtime::NvsArray::new()),
        ];
        let text_only =
            nvs_runtime::call(nvs_core_mail_preview::HELPER, &mut ctx, &plain).expect("a preview");
        let none = nvs_runtime::call(css::HELPERS[0], &mut ctx, &[text_only]).expect("a reader");
        assert_eq!(none.tag(), Some(Tag::Null));

        let linked = "<link rel=\"stylesheet\" href=\"a.css\"><p>Hi</p>";
        let refused = send_args(markup(linked), Value::null(), Vec::new());
        assert!(nvs_runtime::call(nvs_core_mail_send::HELPER, &mut ctx, &refused).is_err());
        let refused_preview = [
            markup(linked),
            Value::null(),
            Value::array(nvs_runtime::NvsArray::new()),
        ];
        assert!(
            nvs_runtime::call(nvs_core_mail_preview::HELPER, &mut ctx, &refused_preview).is_err()
        );
        assert_eq!(records.sent().len(), 1, "a refused send keeps nothing");
        release(
            args.into_iter()
                .chain(shown)
                .chain(plain)
                .chain(refused)
                .chain(refused_preview)
                .chain([sent, preview, html_of, text_of, kept_of, text_only, none]),
        );
    }

    /// The `text` option replaces the plain text built from the HTML.
    // covers: Core\Mail::send
    #[test]
    fn the_text_option_replaces_the_generated_text() {
        let (mut ctx, records) = kept_site(None);
        let args = send_args(markup("<p>Hello</p>"), Value::text("Hi there"), Vec::new());
        let sent =
            nvs_runtime::call(nvs_core_mail_send::HELPER, &mut ctx, &args).expect("a kept send");
        assert_eq!(records.sent()[0].text, "Hi there");
        release(args.into_iter().chain([sent]));
    }

    /// An attachment read from a file under `fs.read` and one built from bytes both reach the
    /// message, by name and by content. A file outside the grant throws where it is named.
    // covers: Core\Mail\Attachment::fromFile, Core\Mail\Attachment::fromBytes
    #[cfg_attr(
        miri,
        ignore = "reaches a file through `openat`, which Miri does not emulate"
    )]
    #[test]
    fn an_attachment_from_a_file_and_from_bytes_is_sent() {
        let dir = nvs_repo::scratch("mail-attachment-file");
        let granted = dir.join("granted");
        std::fs::create_dir_all(&granted).expect("a temporary directory the test owns");
        let inside = granted.join("report.csv");
        std::fs::write(&inside, b"day,total\n").expect("the file to attach");
        let outside = dir.join("outside.csv");
        std::fs::write(&outside, b"no\n").expect("a file beside the grant");
        let (mut ctx, _records) = kept_site(Some(&granted));

        let path = Value::text(&inside.to_string_lossy());
        let media_type = Value::text("text/csv");
        let file = nvs_runtime::call(
            parts::HELPERS[0],
            &mut ctx,
            &[path, Value::null(), media_type],
        )
        .expect("a granted file");
        let name = Value::text("notes.txt");
        let data = Value::text("hello");
        let bytes = nvs_runtime::call(parts::HELPERS[1], &mut ctx, &[name, data, Value::null()])
            .expect("bytes with a name");
        let stray = Value::text(&outside.to_string_lossy());
        assert!(
            nvs_runtime::call(
                parts::HELPERS[0],
                &mut ctx,
                &[stray, Value::null(), Value::null()],
            )
            .is_err(),
            "a file outside `fs.read` is refused"
        );

        let parts = [
            parts::part_of(file, "send").expect("an attachment"),
            parts::part_of(bytes, "send").expect("an attachment"),
        ];
        assert_eq!(
            parts[0].name, "report.csv",
            "the name is the path's last part"
        );
        assert_eq!(parts[0].media_type, "text/csv");
        assert_eq!(parts[0].data, b"day,total\n");
        let message = compose(
            &compose::Headers {
                from: "noreply@example.com",
                from_name: None,
                to: &[],
                cc: &[],
                reply_to: None,
                subject: "Report",
                message_id: "0123456789abcdef0123456789abcdef@example.com",
                in_reply_to: None,
                references: &[],
                unsubscribe: None,
                auto_submitted: true,
                now: SystemTime::UNIX_EPOCH,
            },
            &compose::Body {
                text: "See attached.",
                html: None,
                attachments: &parts,
            },
            "send",
        )
        .expect("a request with no limit");
        use base64::Engine as _;
        let encoded = base64::engine::general_purpose::STANDARD;
        assert!(message.contains("filename=\"report.csv\""));
        assert!(message.contains("filename=\"notes.txt\""));
        assert!(message.contains(&encoded.encode(b"day,total\n")));
        assert!(message.contains(&encoded.encode(b"hello")));

        release([path, media_type, name, data, stray, file, bytes]);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// `inlineFile` reads a granted file when it is called, takes the path's last part as its
    /// name, and its `src()` is `cid:` and the Content-ID the message carries. Two reads of one
    /// file are two images with two Content-IDs.
    // covers: Core\Mail\Attachment::inlineFile, Core\Mail\Attachment::src
    #[cfg_attr(
        miri,
        ignore = "reaches a file through `openat`, which Miri does not emulate"
    )]
    #[test]
    fn an_inline_file_is_read_when_called_and_its_src_is_its_content_id() {
        let dir = nvs_repo::scratch("mail-inline-file");
        let granted = dir.join("granted");
        std::fs::create_dir_all(&granted).expect("a temporary directory the test owns");
        let logo_path = granted.join("logo.png");
        std::fs::write(&logo_path, b"\x89PNG\r\n\x1a\n").expect("the image to attach");
        let (mut ctx, _records) = kept_site(Some(&granted));

        let path = Value::text(&logo_path.to_string_lossy());
        let first = nvs_runtime::call(parts::HELPERS[2], &mut ctx, &[path, Value::null()])
            .expect("a granted file");
        let second = nvs_runtime::call(parts::HELPERS[2], &mut ctx, &[path, Value::null()])
            .expect("a granted file");
        let src = nvs_runtime::call(parts::HELPERS[4], &mut ctx, &[first])
            .expect("an inline image has a src");
        let other = nvs_runtime::call(parts::HELPERS[4], &mut ctx, &[second])
            .expect("an inline image has a src");

        let part = parts::part_of(first, "send").expect("an attachment");
        assert_eq!(part.name, "logo.png", "the name is the path's last part");
        assert_eq!(
            part.media_type, "image/png",
            "the type is read from the bytes"
        );
        assert_eq!(part.data, b"\x89PNG\r\n\x1a\n");
        let id = part.content_id.expect("an inline image has a Content-ID");
        assert_eq!(src.as_text(), Some(format!("cid:{id}").as_str()));
        assert_ne!(
            src.as_text(),
            other.as_text(),
            "each read has its own Content-ID"
        );

        std::fs::remove_file(&logo_path).expect("the test's own file");
        assert!(
            parts::part_of(first, "send").is_ok(),
            "the bytes were read when the call ran"
        );

        release([path, first, second, src, other]);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// An inline attachment's `src()` is `cid:` and its Content-ID, and a message whose HTML uses
    /// it is sent. An attachment that is not inline has no `src()`.
    // covers: Core\Mail\Attachment::inlineBytes, Core\Mail\Attachment::src, Core\Mail::send
    #[test]
    fn an_inline_image_src_is_its_content_id() {
        let (mut ctx, records) = kept_site(None);
        let name = Value::text("logo.png");
        let data = Value::text("\u{89}PNG");
        let logo = nvs_runtime::call(parts::HELPERS[3], &mut ctx, &[name, data, Value::null()])
            .expect("an inline image");
        let src = nvs_runtime::call(parts::HELPERS[4], &mut ctx, &[logo])
            .expect("an inline image has a src");
        let src_text = src.as_text().expect("a string").to_owned();
        let id = parts::part_of(logo, "send")
            .expect("an attachment")
            .content_id
            .expect("an inline image has a Content-ID");
        assert_eq!(src_text, format!("cid:{id}"));

        #[expect(
            unsafe_code,
            reason = "`logo` is live for the length of the call, and the message's array \
                      takes the one reference it retains"
        )]
        // SAFETY: `logo` is live, and the reference retained here is released with `args`.
        let lent = unsafe { OwnedValue::retained(logo) }.into_raw();
        let args = send_args(
            markup(&format!("<img src=\"{src_text}\" alt=\"Logo\">")),
            Value::null(),
            vec![lent],
        );
        let sent =
            nvs_runtime::call(nvs_core_mail_send::HELPER, &mut ctx, &args).expect("a kept send");
        assert_eq!(records.sent()[0].text, "Logo\n");

        let plain = nvs_runtime::call(parts::HELPERS[1], &mut ctx, &[name, data, Value::null()])
            .expect("an attachment");
        assert!(nvs_runtime::call(parts::HELPERS[4], &mut ctx, &[plain]).is_err());
        release(args.into_iter().chain([sent, name, data, logo, src, plain]));
    }

    /// `rule:errors/ambiguous-input-refused` on the reader every directive comes through: a blank value is a
    /// cleared setting and reads as absent, and a value that is not blank is
    /// answered byte for byte.
    ///
    /// The second half is the one with a bug behind it. A credential is exactly
    /// as the operator wrote it (`rule:config/a-secret-is-a-file-whose-content-is-the-value`), so a password with an edge space
    /// is a password with an edge space; this reader trimmed it, and the only
    /// place that showed was a rejected `AUTH PLAIN` against a file that held
    /// the right bytes.
    #[test]
    fn a_configured_value_is_read_or_absent_and_never_repaired() {
        assert_eq!(present(String::new()), None);
        assert_eq!(present("   ".to_string()), None);
        assert_eq!(present("\t\n".to_string()), None);

        for verbatim in [" hunter2 ", "hunter2 ", " hunter2", "hun ter2", "hunter2"] {
            assert_eq!(
                present(verbatim.to_string()).as_deref(),
                Some(verbatim),
                "a non-blank value is the operator's, byte for byte",
            );
        }
    }

    /// The configuration that grants the block `site`, written as `block`, with `[debug] store` on
    /// when `store` is.
    fn site_config(block: &str, store: bool) -> std::sync::Arc<nvs_config::Snapshot> {
        let debug = if store {
            "[debug]\nstore = true\n\n"
        } else {
            ""
        };
        crate::tests::granting(&format!(
            "{debug}[capabilities.mail]\nsend = [\"site\"]\n\n[mail.site]\n{block}"
        ))
    }

    /// A context outside `nvs test` under [`site_config`].
    fn granted_site(block: &str, store: bool) -> Ctx {
        let mut ctx = Ctx::buffered();
        ctx.set_config(site_config(block, store));
        ctx
    }

    /// Every line this thread's spool writer wrote under `dir`, once it is sealed.
    fn spooled(dir: &std::path::Path) -> (Vec<nvs_runtime::spool::Line>, Vec<u8>) {
        nvs_runtime::spool::seal_now();
        let mut raw = Vec::new();
        for entry in std::fs::read_dir(dir).expect("the spool directory") {
            raw.extend(std::fs::read(entry.expect("an entry").path()).expect("a file"));
        }
        let lines = std::str::from_utf8(&raw)
            .expect("a spool file is UTF-8")
            .lines()
            .map(|line| nvs_runtime::spool::Line::parse(line).expect("a line"))
            .collect();
        (lines, raw)
    }

    /// Makes this thread's spool writer write under `dir`.
    fn spool_into(dir: &std::path::Path) {
        nvs_runtime::spool::install(nvs_runtime::spool::Writer::new(
            dir.to_path_buf(),
            "1-2-0".to_owned(),
            u64::MAX,
        ));
    }

    /// A `capture = true` block with no `host` keeps the message outside a test and returns its
    /// id. It has no address to reach, so a send that tried to connect would throw.
    // covers: Core\Mail::send
    #[test]
    fn a_capture_block_opens_no_connection() {
        let mut ctx = granted_site("capture = true\nfrom = \"noreply@example.com\"\n", false);
        assert!(ctx.test_records().is_none(), "this is not a test");
        let args = send_args(Value::text("Hello."), Value::null(), Vec::new());
        let sent = nvs_runtime::call(nvs_core_mail_send::HELPER, &mut ctx, &args)
            .expect("a capture block keeps the message");
        let id = sent.as_text().expect("send returns a string").to_owned();
        assert!(id.ends_with("@example.com"), "{id}");
        let again = nvs_runtime::call(nvs_core_mail_send::HELPER, &mut ctx, &args)
            .expect("every message is kept");
        assert_ne!(again.as_text(), Some(id.as_str()));
        release(args.into_iter().chain([sent, again]));
    }

    /// With `[debug] store` on, a captured message is one `mail` line with its HTML as written
    /// and as sent, its plain text, the CSS report and its attachments.
    // covers: Core\Mail::send
    #[cfg_attr(
        miri,
        ignore = "canonicalises a scratch directory, which Miri does not emulate"
    )]
    #[test]
    fn a_captured_message_reaches_the_spool() {
        let dir = nvs_repo::scratch("mail-capture-spool");
        spool_into(&dir);
        let mut ctx = granted_site(
            "capture = true\nfrom = \"noreply@example.com\"\nfrom_name = \"Shop\"\n",
            true,
        );
        let html = "<html><head><style>p { color: red } .gone { color: blue }</style></head>\
                    <body><p>Your order</p></body></html>";
        let attached = [
            Value::text("report.csv"),
            Value::text("day,total\n"),
            Value::text("text/csv"),
        ];
        let report =
            nvs_runtime::call(parts::HELPERS[1], &mut ctx, &attached).expect("bytes with a name");
        release(attached);
        let args = send_args(markup(html), Value::null(), vec![report]);
        let sent =
            nvs_runtime::call(nvs_core_mail_send::HELPER, &mut ctx, &args).expect("a kept send");
        let id = sent.as_text().expect("an id").to_owned();
        release(args.into_iter().chain([sent]));

        let (lines, _raw) = spooled(&dir);
        let mails: Vec<_> = lines
            .iter()
            .filter_map(|line| match &line.record {
                nvs_runtime::spool::Record::Mail(mail) => Some(mail),
                _ => None,
            })
            .collect();
        assert_eq!(
            mails.len(),
            1,
            "one `mail` line per kept message: {lines:?}"
        );
        let mail = mails[0];
        assert_eq!(mail.endpoint, "site");
        assert_eq!(mail.message_id, id);
        assert_eq!(mail.from, "noreply@example.com");
        assert_eq!(mail.from_name.as_deref(), Some("Shop"));
        assert_eq!(mail.to, ["ada@example.com"]);
        assert_eq!(mail.subject, "Your order");
        assert_eq!(mail.text, "Your order\n");
        assert_eq!(mail.html_written.as_deref(), Some(html));
        let inlined = mail.html.as_deref().expect("the HTML as sent");
        assert!(inlined.contains("style=\"color: red"), "{inlined}");
        assert_eq!(mail.kept_css, [".gone { color: blue; }"]);
        assert_eq!(mail.unused_css, [".gone { color: blue; }"]);
        assert_eq!(mail.attachments.len(), 1);
        assert_eq!(mail.attachments[0].name, "report.csv");
        assert_eq!(mail.attachments[0].media_type, "text/csv");
        assert_eq!(mail.attachments[0].size, 10);
        assert_eq!(mail.attachments[0].base64, "ZGF5LHRvdGFsCg==");
        assert!(mail.auto_submitted);
        assert!(!mail.elided);
    }

    /// A block that sends writes its `mail` event to the spool and nothing of the message: no
    /// `mail` line, no address, no subject and no byte of the body.
    // covers: Core\Mail::send
    #[cfg_attr(
        miri,
        ignore = "opens a loopback socket and a scratch directory, which Miri does not emulate"
    )]
    #[test]
    fn a_real_send_spools_only_its_event() {
        let dir = nvs_repo::scratch("mail-send-spool");
        spool_into(&dir);
        let (address, server) = smtp::tests::serve(smtp::tests::Fake::default());
        let mut ctx = granted_site(
            &format!(
                "host = \"127.0.0.1\"\nport = {}\nfrom = \"noreply@example.com\"\npool = false\n",
                address.port()
            ),
            true,
        );
        let args = send_args(Value::text("reset-link-7f3a9"), Value::null(), Vec::new());
        let sent =
            nvs_runtime::call(nvs_core_mail_send::HELPER, &mut ctx, &args).expect("a sent message");
        release(args.into_iter().chain([sent]));
        let seen = server.join().expect("the server");
        assert!(seen.contains(&"<body>".to_owned()), "{seen:?}");

        let (lines, raw) = spooled(&dir);
        assert_eq!(lines.len(), 1, "one line, the event: {lines:?}");
        let nvs_runtime::spool::Record::Event(event) = &lines[0].record else {
            panic!("a sent message wrote a line that is not its event: {lines:?}");
        };
        assert_eq!(event.event, nvs_runtime::spool::EventKind::Mail);
        assert_eq!(event.outcome.recipients, Some(1));
        assert_eq!(event.outcome.ok, Some(true));
        for secret in [&b"reset-link"[..], b"ada@example.com", b"Your order"] {
            assert!(
                !raw.windows(secret.len()).any(|window| window == secret),
                "{} reached the spool",
                String::from_utf8_lossy(secret)
            );
        }
    }

    /// The places of a send on `account` under `limits`, counted in this process alone, with an
    /// `acquire` of `acquire` and no other bound.
    fn hostless_slots<'a>(
        account: &'a str,
        limits: &'a nvs_config::mail::Limits,
        acquire: Duration,
    ) -> Slots<'a> {
        assert!(
            nvs_runtime::host::with_current(|_| ()).is_none(),
            "a test thread has no runtime host"
        );
        Slots {
            endpoint: "office",
            account,
            limits,
            recipients: 1,
            acquire,
            until: Instant::now() + Duration::from_secs(3600),
            store: None,
            lease: Duration::from_secs(60),
            unlimited: false,
        }
    }

    /// With no runtime host, a send over a full `messages_per_second` waits for the next second
    /// and is then counted. It does not throw `TryLater` at once.
    #[test]
    fn a_send_with_no_host_waits_for_a_full_window() {
        let limits = nvs_config::mail::Limits {
            windows: vec![nvs_config::mail::Limit {
                counted: nvs_config::mail::Counted::Messages,
                period: nvs_config::mail::Period::Second,
                most: 1,
                key: "messages_per_second",
            }],
            ..nvs_config::mail::Limits::default()
        };
        let slots = hostless_slots("hostless-window", &limits, Duration::from_secs(5));
        let mut ctx = Ctx::buffered();
        take_slots(&mut ctx, &slots, "Core\\Mail::send").expect("the first message");
        let started = Instant::now();
        take_slots(&mut ctx, &slots, "Core\\Mail::send")
            .expect("the second message, in the next second");
        assert!(
            started.elapsed() <= Duration::from_secs(if cfg!(miri) { 30 } else { 2 }),
            "the wait was longer than one window"
        );
    }

    /// With no runtime host, a send whose account has every connection open waits for its
    /// `acquire`, and only then throws `TryLater`.
    #[test]
    fn a_send_with_no_host_waits_for_a_connection() {
        let limits = nvs_config::mail::Limits {
            connections: 1,
            ..nvs_config::mail::Limits::default()
        };
        let acquire = Duration::from_millis(120);
        let slots = hostless_slots("hostless-connection", &limits, acquire);
        let held = account::process()
            .connect("hostless-connection", 1)
            .expect("the account's one connection");
        let mut ctx = Ctx::buffered();
        let started = Instant::now();
        let fault = connection_for(&mut ctx, &slots, "Core\\Mail::send")
            .expect_err("the one connection stays open");
        assert!(
            started.elapsed() >= acquire,
            "the send threw before its acquire was over"
        );
        assert!(
            fault
                .text()
                .is_some_and(|text| text.contains("none closed in time")),
            "{fault:?}"
        );
        drop(held);
        connection_for(&mut ctx, &slots, "Core\\Mail::send").expect("the connection is free again");
    }

    /// With no `[cache.shared]`, a pause this process recorded holds: the next send of the
    /// account throws `TryLater` with the time left.
    #[test]
    fn a_pause_holds_with_no_shared_cache() {
        let limits = nvs_config::mail::Limits {
            windows: vec![nvs_config::mail::Limit {
                counted: nvs_config::mail::Counted::Messages,
                period: nvs_config::mail::Period::Minute,
                most: 100,
                key: "messages_per_minute",
            }],
            ..nvs_config::mail::Limits::default()
        };
        let slots = hostless_slots("hostless-paused", &limits, Duration::from_secs(5));
        account::process().pause("hostless-paused", Duration::from_secs(600), Instant::now());
        let mut ctx = Ctx::buffered();
        let fault =
            take_slots(&mut ctx, &slots, "Core\\Mail::send").expect_err("the account is paused");
        assert!(
            fault
                .text()
                .is_some_and(|text| text.contains("asked the account")),
            "{fault:?}"
        );
    }

    /// `[mail.site]` on the silent server at `port`, with `keys` added to the block.
    fn silent_site(port: u16, keys: &str) -> String {
        format!(
            "[capabilities.mail]\nsend = [\"site\"]\n\n\
             [mail.site]\nhost = \"127.0.0.1\"\nport = {port}\n\
             from = \"noreply@example.com\"\n{keys}"
        )
    }

    fn send_to_site(ctx: &mut Ctx) -> String {
        let args = send_args(Value::text("Hello."), Value::null(), Vec::new());
        // The member's body, because a caught `SendError` has its text in a property.
        let sent = send(ctx, &args, "Core\\Mail::send", &Cell::new(None));
        release(args);
        crate::tests::silent::refusal(sent)
    }

    /// A block's written `max` and `acquire` are the ones a `send` is held to.
    // covers: Core\Mail::send
    #[cfg_attr(miri, ignore = "opens a TCP socket, which Miri does not emulate")]
    #[test]
    fn a_send_past_the_written_max_is_refused_at_the_written_acquire() {
        crate::tests::silent::refused_at_the_max(send_to_site, |port| {
            silent_site(
                port,
                "timeout = \"30s\"\n[mail.site.pool]\nmax = 1\nidle = 1\nacquire = \"50ms\"\n",
            )
        });
    }

    /// A server that sends nothing ends a `send` at the block's written `timeout`.
    // covers: Core\Mail::send
    #[cfg_attr(miri, ignore = "opens a TCP socket, which Miri does not emulate")]
    #[test]
    fn a_send_to_a_silent_server_ends_at_the_written_timeout() {
        use crate::tests::silent;
        silent::ends_at_its_timeout(Duration::from_secs(20), send_to_site, |port| {
            silent_site(port, &format!("timeout = \"{}\"\n", silent::TIMEOUT))
        });
    }
}
