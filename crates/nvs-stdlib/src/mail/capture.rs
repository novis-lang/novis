//! A `[mail.<name>] capture = true` block: the message is kept and no connection is opened, as it
//! is under `nvs test`. Outside a test, a kept message is written to the debug spool as one `mail`
//! line, so the viewer's Mail page can show it.
//!
//! **Only a capture block writes its content to disk.** A block that sends files only its `mail`
//! event, with the number of recipients and whether the send returned. A sent message can carry a
//! password-reset link, and its content must not land in the spool.
//!
//! **What it spends:** per kept message, one copy of its bodies and its attachments as base64,
//! for the length of the write, and one more parse of the inlined HTML for the CSS report. All of
//! it only where `[debug] store` is on.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use nvs_runtime::spool::{Mail, MailPart, Record};
use nvs_runtime::test_records::KeptMail;
use nvs_runtime::{Ctx, Fault, Value};

/// Writes `kept` to the debug spool as a `mail` line, when `[debug] store` is on for the request.
/// `body` is the call's `$body`, read again for the HTML as the program wrote it.
///
/// # Errors
///
/// The `FATAL` of the memory limit, which is asked for every text of [`line`] before it is made,
/// and [`super::css::report`]'s. The spool writes the line with no copy of it.
pub(super) fn spool(
    ctx: &Ctx,
    from: &str,
    body: Value,
    kept: &KeptMail,
    member: &str,
) -> Result<(), Fault> {
    if ctx
        .config()
        .and_then(nvs_runtime::spool::Store::of)
        .is_none()
    {
        return Ok(());
    }
    let length = |text: &Option<String>| text.as_ref().map_or(0, String::len);
    let written = html_of(body);
    let texts = [&kept.to, &kept.cc, &kept.bcc, &kept.references]
        .into_iter()
        .flatten()
        .map(|each| each.len() + size_of::<String>());
    let parts = kept.attachments.iter().map(|part| {
        part.data.len().div_ceil(3).saturating_mul(4)
            + part.name.len()
            + part.media_type.len()
            + length(&part.content_id)
            + size_of::<MailPart>()
    });
    let size = texts
        .chain(parts)
        .chain([
            from.len(),
            kept.endpoint.len(),
            kept.message_id.len(),
            length(&kept.from_name),
            length(&kept.reply_to),
            kept.subject.len(),
            kept.text.len(),
            written
                .as_ref()
                .and_then(Value::as_text)
                .map_or(0, str::len),
            length(&kept.html),
            length(&kept.in_reply_to),
            length(&kept.unsubscribe),
            length(&kept.bounce_tag),
        ])
        .fold(0, usize::saturating_add);
    nvs_runtime::affordable(Some(size), member)?;
    let report = match kept.html.as_deref() {
        Some(html) => super::css::report(ctx, html, member)?,
        None => super::css::Report::default(),
    };
    nvs_runtime::spool::record(ctx, Record::Mail(Box::new(line(from, body, kept, report))));
    Ok(())
}

/// The HTML of the call's `$body` as the program wrote it, or `None` for a plain text.
fn html_of(body: Value) -> Option<Value> {
    crate::html::markup_slot(body, "body").ok()
}

/// The `mail` line of `kept`, whose HTML has `report`.
fn line(from: &str, body: Value, kept: &KeptMail, report: super::css::Report) -> Mail {
    let written = html_of(body);
    let html_written = written.as_ref().and_then(Value::as_text).map(str::to_owned);
    Mail {
        endpoint: kept.endpoint.clone(),
        message_id: kept.message_id.clone(),
        from: from.to_owned(),
        from_name: kept.from_name.clone(),
        to: kept.to.clone(),
        cc: kept.cc.clone(),
        bcc: kept.bcc.clone(),
        reply_to: kept.reply_to.clone(),
        subject: kept.subject.clone(),
        text: kept.text.clone(),
        html_written,
        html: kept.html.clone(),
        kept_css: report.kept,
        unused_css: report.unused,
        attachments: kept
            .attachments
            .iter()
            .map(|part| MailPart {
                name: part.name.clone(),
                media_type: part.media_type.clone(),
                content_id: part.content_id.clone(),
                size: u64::try_from(part.data.len()).unwrap_or(u64::MAX),
                base64: STANDARD.encode(&part.data),
            })
            .collect(),
        in_reply_to: kept.in_reply_to.clone(),
        references: kept.references.clone(),
        unsubscribe: kept.unsubscribe.clone(),
        auto_submitted: kept.auto_submitted,
        bounce_tag: kept.bounce_tag.clone(),
        elided: false,
    }
}
