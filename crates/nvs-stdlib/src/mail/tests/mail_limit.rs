//! What a message costs its request: each copy asks the memory limit before it is made.

use std::time::UNIX_EPOCH;

use nvs_runtime::{NvsArray, OwnedValue, Value};

use super::super::compose::{self, Mailbox};
use super::super::{dkim, nvs_core_mail_preview, nvs_core_mail_send, parts};
use crate::tests::limit::{most_past_the_limit, most_past_the_limit_in, most_past_the_limit_under};

/// What a call may hold past its limit: the small values it makes with no ask.
const SLACK: usize = 256 << 10;

/// An array of `count` times `value`.
fn list(count: usize, value: &OwnedValue) -> OwnedValue {
    let mut list = NvsArray::new();
    for _ in 0..count {
        list.append(value.clone().into_raw());
    }
    OwnedValue::from(list)
}

/// The one reference to a value that was just built.
fn owned(built: Value) -> OwnedValue {
    #[expect(
        unsafe_code,
        reason = "each caller passes a value it just built and keeps no copy"
    )]
    unsafe {
        OwnedValue::from_raw(built)
    }
}

/// `html` as a `Core\Html\Markup`.
fn markup(html: &str) -> OwnedValue {
    owned(crate::instance::build(
        &crate::html::MARKUP,
        [Value::text(html)],
    ))
}

/// One attachment may be in many entries, and each entry is one part of the message. So a
/// message is many times larger than its arguments.
// covers: Core\Mail::send, Core\Mail::preview
#[test]
#[cfg_attr(miri, ignore = "it reads many megabytes")]
fn the_body_and_the_attachments_stop_at_the_memory_limit() {
    let attachment = owned(parts::built(
        "a.txt",
        "text/plain",
        &vec![b'a'; 512 << 10],
        None,
    ));
    let small = owned(parts::built("a.txt", "text/plain", b"a", None));
    let none = OwnedValue::from(NvsArray::new());
    let shared = list(64, &attachment);
    let many = list(1 << 17, &small);
    let long = OwnedValue::text(&"a".repeat(4 << 20));
    let short = OwnedValue::text("Hello.");
    let brief = markup("<p>a</p>");
    let page = markup(&format!("<p>{}</p>", "a".repeat(4 << 20)));
    let lines = markup(&"<p>a</p>".repeat(1 << 16));
    let cids = markup(&"<img src=\"cid:a\">".repeat(1 << 16));
    let nested = markup(&format!(
        "{}{}",
        "<ul>".repeat(400),
        "<li>a a a</li>".repeat(1 << 14)
    ));
    let styled = markup(&format!(
        "<style>p {{ color: red }}</style>{}",
        "<p>a</p>".repeat(1 << 12)
    ));
    let null = Value::null();
    let cases: [(&str, [Value; 3]); 9] = [
        ("a `<style>` element", [styled.get(), null, none.get()]),
        ("a deep list", [nested.get(), null, none.get()]),
        ("a shared attachment", [short.get(), null, shared.get()]),
        ("many attachments", [short.get(), null, many.get()]),
        ("a long text", [long.get(), null, none.get()]),
        ("a text beside HTML", [brief.get(), long.get(), none.get()]),
        ("long HTML", [page.get(), null, none.get()]),
        ("many paragraphs", [lines.get(), null, none.get()]),
        ("many `cid:` URLs", [cids.get(), null, none.get()]),
    ];
    let past: Vec<_> = cases
        .iter()
        .map(|(what, args)| {
            let past = most_past_the_limit(nvs_core_mail_preview::HELPER, args);
            (*what, past)
        })
        .filter(|(_, past)| *past > SLACK)
        .collect();
    assert!(past.is_empty(), "bytes past the limit: {past:?}");
}

/// The recipients and the message ids are copied before the block is read, and one value may be
/// in many entries.
// covers: Core\Mail::send
#[test]
#[cfg_attr(miri, ignore = "it reads many megabytes")]
fn the_recipients_and_the_references_stop_at_the_memory_limit() {
    let text = OwnedValue::text;
    let name = "a".repeat(256 << 10);
    let named = owned(crate::instance::build(
        &super::super::ADDRESS,
        [Value::text("ada@example.com"), Value::text(&name)],
    ));
    let one = list(1, &text("ada@example.com"));
    let none = OwnedValue::from(NvsArray::new());
    let named = list(128, &named);
    let plain = list(1 << 18, &text("ada@example.com"));
    let ids = list(1 << 17, &text(&format!("{}@example.com", "a".repeat(200))));
    let (site, short) = (text("site"), text("Hello."));
    let null = Value::null();
    let args = |to: &OwnedValue, references: &OwnedValue| {
        [
            site.get(),
            to.get(),
            short.get(),
            short.get(),
            none.get(),
            none.get(),
            null,
            null,
            null,
            none.get(),
            null,
            references.get(),
            null,
            Value::bool(true),
            null,
        ]
    };
    let past: Vec<_> = [
        ("one name in many entries", args(&named, &none)),
        ("many addresses", args(&plain, &none)),
        ("many references", args(&one, &ids)),
    ]
    .iter()
    .map(|(what, args)| {
        let past = most_past_the_limit(nvs_core_mail_send::HELPER, args);
        (*what, past)
    })
    .filter(|(_, past)| *past > SLACK)
    .collect();
    assert!(past.is_empty(), "bytes past the limit: {past:?}");
}

/// A block with `capture = true` writes the message to the debug spool. Its line has a copy of
/// each text, and an escaped character is longer in the line than in the message.
// covers: Core\Mail::send
#[test]
#[cfg_attr(miri, ignore = "it writes many megabytes")]
fn a_captured_message_stops_at_the_memory_limit() {
    let dir = nvs_repo::scratch("mail-capture-limit");
    super::spool_into(&dir);
    let block = "capture = true\nfrom = \"noreply@example.com\"\n";
    let config = super::site_config(block, true);
    let text = OwnedValue::text;
    let none = OwnedValue::from(NvsArray::new());
    let to = list(1, &text("ada@example.com"));
    let named = owned(parts::built(&"a".repeat(255), "text/plain", b"a", None));
    let many = list(1 << 12, &named);
    let (site, short) = (text("site"), text("Hello."));
    let name = text(&"a".repeat(1 << 20));
    let long = text(&"a".repeat(1 << 20));
    let lines = text(&"\n".repeat(1 << 20));
    let null = Value::null();
    let args = |body: &OwnedValue, from_name: Value, attachments: &OwnedValue| {
        [
            site.get(),
            to.get(),
            short.get(),
            body.get(),
            none.get(),
            none.get(),
            null,
            null,
            from_name,
            attachments.get(),
            null,
            none.get(),
            null,
            Value::bool(true),
            null,
        ]
    };
    let past: Vec<_> = [
        ("a long sender's name", args(&short, name.get(), &none)),
        ("a long text", args(&long, null, &none)),
        ("a text of line ends", args(&lines, null, &none)),
        ("many named attachments", args(&short, null, &many)),
    ]
    .iter()
    .map(|(what, args)| {
        let past = most_past_the_limit_under(&config, nvs_core_mail_send::HELPER, args);
        (*what, past)
    })
    .filter(|(_, past)| *past > SLACK)
    .collect();
    assert!(past.is_empty(), "bytes past the limit: {past:?}");
}

/// The composed message and its signed copy each ask for their whole size first.
// covers: Core\Mail::send
#[test]
#[cfg_attr(miri, ignore = "it reads many megabytes")]
fn a_composed_and_a_signed_message_stop_at_the_memory_limit() {
    let signer = dkim::tests::signer();
    let text = "a".repeat(3 << 20);
    let subject = "é".repeat(1 << 20);
    let to: Vec<Mailbox> = (0..1 << 15)
        .map(|_| Mailbox {
            address: "ada@example.com".to_owned(),
            name: Some("Ada Lovelace".to_owned()),
        })
        .collect();
    let run = |text: &str, subject: &str, to: &[Mailbox]| {
        most_past_the_limit_in(|_ctx| {
            let headers = compose::Headers {
                from: "noreply@example.com",
                from_name: None,
                to,
                cc: &[],
                reply_to: None,
                subject,
                message_id: "a@example.com",
                in_reply_to: None,
                references: &[],
                unsubscribe: None,
                auto_submitted: true,
                now: UNIX_EPOCH,
            };
            let body = compose::Body::plain(text);
            if let Ok(message) = compose::compose(&headers, &body, "send") {
                drop(dkim::sign(&signer, &message, UNIX_EPOCH, "send"));
            }
        })
    };
    let past: Vec<_> = [
        ("a long text", run(&text, "Hi", &[])),
        ("a long subject", run("Hi", &subject, &[])),
        ("many recipients", run("Hi", "Hi", &to)),
    ]
    .into_iter()
    .filter(|(_, past)| *past > SLACK)
    .collect();
    assert!(past.is_empty(), "bytes past the limit: {past:?}");
}
