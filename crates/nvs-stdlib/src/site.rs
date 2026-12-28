//! The call site an `http`, `cache`, `session` or `file` event names
//! (`rule:observability/a-query-span-names-its-call-site`).
//!
//! Every member on [`crate::registry::RECORDED_SITE_MEMBERS`] takes its call site's id as its last
//! argument, the way a `Core\Db` statement member does: the compiler passes it in every mode, so
//! a program's code is the same whether a request is recorded or not. [`watched`] runs a member's
//! body, and only when [`Ctx::records_spans`] is true does it read the clock and the id, and file
//! one event with the member's name, its target and the site's row. [`watched_with`] adds the
//! call's outcome, such as a cache read's hit or a file read's length, read off its result only
//! when the event is filed. `Core\Mail::send` and `Core\Queue::push` file their `mail` and
//! `queue` events through [`watched_with`] too, with a null site word, so the event names no site.
//! A call that threw records the error's class as the event's [`Outcome::error`], and an outbound
//! member names what it reached as [`Outcome::peer`] in its outcome. [`outbound`] files the
//! `ldap`, `imap` and `file_transfer` events, whose peer is read from the request's connection
//! after the call, with no site.
//!
//! **What it spends:** with recording off, one flag test per call. With it on, two clock reads,
//! one label and one target string per call, freed with the spool line.

use nvs_runtime::spool::Outcome;
use nvs_runtime::{Ctx, Fault, TraceKind, Value};

/// The site id in a site word: its low 32 bits, or zero, which names no site, for a word that is
/// not an `int`.
#[must_use]
pub(crate) fn site_id(word: Value) -> u32 {
    word.as_int()
        .and_then(|word| u32::try_from(word & crate::registry::QUERY_SITE_ID_MASK).ok())
        .unwrap_or(0)
}

/// Runs `body`, and files one `kind` event for it when the request is recorded.
///
/// `member` is the event's label, such as `Core\Cache\Store::get`, and a failed call's label
/// ends in ` failed`. `target` is what the editor's lens counts repeats of: the key or the file
/// path, and `None` for a member whose key is a `secret`'s. `site` is the member's last argument.
/// The event is filed on every way out of `body`, a thrown error included.
///
/// # Errors
///
/// What `body` returns.
pub(crate) fn watched<T>(
    ctx: &mut Ctx,
    site: Value,
    kind: TraceKind,
    member: &str,
    target: Option<&str>,
    body: impl FnOnce(&mut Ctx) -> Result<T, Fault>,
) -> Result<T, Fault> {
    watched_with(ctx, site, kind, member, target, body, |_| {
        Outcome::default()
    })
}

/// [`watched`], and the event carries the outcome `describe` reads off the call's result.
///
/// `describe` runs only when the event is filed, so a request nobody records never calls it.
/// It is given `None` for a call that failed, and the event's [`Outcome::error`] is then the
/// class of the error the call threw.
///
/// # Errors
///
/// What `body` returns.
pub(crate) fn watched_with<T>(
    ctx: &mut Ctx,
    site: Value,
    kind: TraceKind,
    member: &str,
    target: Option<&str>,
    body: impl FnOnce(&mut Ctx) -> Result<T, Fault>,
    describe: impl FnOnce(Option<&T>) -> Outcome,
) -> Result<T, Fault> {
    if !ctx.records_spans() {
        return body(ctx);
    }
    let began = nvs_runtime::trace_clock();
    let result = body(ctx);
    if ctx.records_spans() {
        let outcome = describe(result.as_ref().ok());
        file(
            ctx,
            kind,
            member,
            target,
            site_id(site),
            began,
            &result,
            outcome,
        );
    }
    result
}

/// Runs `body`, and files one `kind` event for it with no site when the request is recorded.
///
/// `peer` names what the call reached, such as a block's name or a host and port. It runs only
/// when the event is filed, after `body`, with the call's result or `None` for a call that
/// threw, so it can read the connection the call opened or used.
///
/// # Errors
///
/// What `body` returns.
pub(crate) fn outbound<T>(
    ctx: &mut Ctx,
    kind: TraceKind,
    member: &str,
    body: impl FnOnce(&mut Ctx) -> Result<T, Fault>,
    peer: impl FnOnce(&mut Ctx, Option<&T>) -> Option<String>,
) -> Result<T, Fault> {
    if !ctx.records_spans() {
        return body(ctx);
    }
    let began = nvs_runtime::trace_clock();
    let result = body(ctx);
    if ctx.records_spans() {
        let outcome = Outcome {
            peer: peer(ctx, result.as_ref().ok()),
            ..Outcome::default()
        };
        file(ctx, kind, member, None, 0, began, &result, outcome);
    }
    result
}

/// Files the event of one call that began at `began`, a trace clock reading, and ended with
/// `result`. A failed call's label ends in ` failed`, and its outcome's [`Outcome::error`] is the class of the error it threw.
#[expect(
    clippy::too_many_arguments,
    reason = "each argument is one field of the event, and a struct for one caller adds nothing"
)]
fn file<T>(
    ctx: &mut Ctx,
    kind: TraceKind,
    member: &str,
    target: Option<&str>,
    site: u32,
    began: std::time::Duration,
    result: &Result<T, Fault>,
    mut outcome: Outcome,
) {
    let label = if result.is_ok() {
        member.to_owned()
    } else {
        format!("{member} failed")
    };
    if let Err(fault) = result {
        outcome.error = Some(fault.class_name(ctx));
    }
    ctx.record_site_event(
        kind,
        &label,
        began,
        // A key may be many megabytes long, and the event and its spool line each copy it. So the
        // event has the start of a long one, and two long keys with one start count as repeats.
        target.map(|target| nvs_runtime::server_text(target).to_string()),
        site,
        outcome,
    );
    // A TLS connection that failed is a `fault` too, with the message that names its fix.
    if let Err(fault) = result
        && let Some(message) = fault.text()
        && crate::tls_fix::is_failure(message)
    {
        ctx.record_fault(nvs_runtime::spool::FaultCause::Tls, message);
    }
}

/// The length of a `string` or `bytes` value, as a `file` event's `bytes`, and `None` for any
/// other value.
#[must_use]
pub(crate) fn length_of(value: &Value) -> Option<u64> {
    value
        .as_bytes()
        .or_else(|| value.as_text().map(str::as_bytes))
        .and_then(|bytes| u64::try_from(bytes.len()).ok())
}

#[cfg(test)]
mod tests {
    use nvs_runtime::OwnedValue;

    use super::*;

    /// A site word's low 32 bits are its id, and a word that is not an `int` names no site.
    #[test]
    fn a_site_word_gives_its_low_bits() {
        assert_eq!(
            site_id(Value::int(7 | crate::registry::QUERY_SITE_PLAIN_BINDS)),
            7
        );
        assert_eq!(site_id(Value::null()), 0);
    }

    /// A context that records every event and grants nothing.
    fn recording() -> Ctx {
        let mut ctx = Ctx::buffered();
        ctx.set_debug_flags(nvs_runtime::DebugFlags::TRACE);
        ctx
    }

    /// The `kind` events `ctx` filed, by label.
    fn filed(ctx: &Ctx, kind: TraceKind) -> Vec<String> {
        ctx.trace()
            .iter()
            .filter(|event| event.kind == kind)
            .map(|event| event.callee.clone())
            .collect()
    }

    /// The event of a call has the start of a long key, so neither the event nor its spool line
    /// passes the memory limit.
    // covers: Core\Cache\Store::get
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn a_long_key_of_a_recorded_call_stops_at_the_memory_limit() {
        let dir = nvs_repo::scratch("site-key-limit");
        nvs_runtime::spool::install(nvs_runtime::spool::Writer::new(
            dir.to_path_buf(),
            "1-2-0".to_owned(),
            u64::MAX,
        ));
        let config = crate::tests::granting("[debug]\nstore = true\n");
        let key = "\u{1}".repeat(4 << 20);
        let past = crate::tests::limit::most_past_each_limit(Some(&config), |ctx| {
            assert!(ctx.records_spans(), "the spool records every event");
            let read = watched(
                ctx,
                Value::null(),
                TraceKind::Cache,
                r"Core\Cache\Store::get",
                Some(&key),
                |_| Ok::<_, Fault>(()),
            );
            assert!(read.is_ok());
        });
        assert!(past < 256 << 10, "{past} bytes past the limit");
    }

    /// The event of a mail, a job or a connection has the start of a long name, and an error
    /// quotes the start of it. So neither passes the memory limit.
    // covers: Core\FileTransfer::open, Core\Ldap::connect, Core\Mail::send, Core\Queue::push
    #[test]
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    fn a_long_name_of_an_outbound_call_stops_at_the_memory_limit() {
        let dir = nvs_repo::scratch("site-name-limit");
        nvs_runtime::spool::install(nvs_runtime::spool::Writer::new(
            dir.to_path_buf(),
            "1-2-0".to_owned(),
            u64::MAX,
        ));
        let config = crate::tests::granting(
            "[debug]\nstore = true\n\n[capabilities.script]\nspawn = true\n\n\
             [capabilities.file_transfer]\nconnect = true\n\n\
             [capabilities.ldap]\nconnect = true\n",
        );
        let name = OwnedValue::text(&"\u{1}".repeat(1 << 20));
        let root = if cfg!(windows) { "C:/" } else { "/" };
        let script = OwnedValue::text(&format!("{root}{}.nvs", "a".repeat(4 << 20)));
        let short = OwnedValue::text(&format!("{root}job.nvs"));
        let empty = OwnedValue::from(nvs_runtime::NvsArray::new());
        // Each call ends with an error after the name is read, and its event is filed.
        let mut mail = [Value::null(); 15];
        mail[0] = name.get();
        mail[1] = empty.get();
        let mut job = [Value::null(); 13];
        job[0] = script.get();
        job[2] = short.get();
        let mut queue = [Value::null(); 13];
        queue[0] = short.get();
        queue[2] = name.get();
        let calls: [(&str, TraceKind, nvs_runtime::Helper, &[Value]); 5] = [
            (
                "open",
                TraceKind::FileTransfer,
                crate::file_transfer::nvs_core_file_transfer_open::HELPER,
                &[name.get()],
            ),
            (
                "connect",
                TraceKind::Ldap,
                crate::ldap::nvs_core_ldap_connect::HELPER,
                &[name.get()],
            ),
            (
                "send",
                TraceKind::Mail,
                crate::mail::nvs_core_mail_send::HELPER,
                &mail,
            ),
            (
                "push, script",
                TraceKind::Queue,
                crate::queue::nvs_core_queue_push::HELPER,
                &job,
            ),
            (
                "push, queue",
                TraceKind::Queue,
                crate::queue::nvs_core_queue_push::HELPER,
                &queue,
            ),
        ];
        let mut found = Vec::new();
        for (label, kind, helper, args) in calls {
            let mut ctx = Ctx::buffered();
            ctx.set_config(std::sync::Arc::clone(&config));
            assert!(nvs_runtime::call(helper, &mut ctx, args).is_err());
            assert_eq!(filed(&ctx, kind).len(), 1, "{label} files its event");
            let why = ctx.take_pending().unwrap_or_default();
            assert!(!why.contains("capability"), "{label} is granted");
            drop(ctx);
            let past = crate::tests::limit::most_past_the_limit_under(&config, helper, args);
            if past > 256 << 10 {
                found.push(format!("{label}: {past}"));
            }
        }
        assert!(found.is_empty(), "bytes past the memory limit: {found:#?}");
    }

    /// `outbound` files one event per call and reads the peer after the call, with the result.
    /// A failed call's label ends in ` failed`, and a request nobody records files nothing and
    /// never reads the peer.
    #[test]
    fn an_outbound_call_files_one_client_trace_event_and_reads_its_peer_after() {
        let mut ctx = recording();
        let seen = std::cell::Cell::new(None);
        let ok = outbound(
            &mut ctx,
            TraceKind::Ldap,
            r"Core\Ldap\Connection::search",
            |_| Ok::<_, Fault>(7),
            |_, result| {
                seen.set(result.copied());
                Some("staff".to_owned())
            },
        );
        assert_eq!(ok.ok(), Some(7));
        assert_eq!(seen.get(), Some(7), "the peer reads the call's result");
        let failed = outbound(
            &mut ctx,
            TraceKind::Ldap,
            r"Core\Ldap\Connection::search",
            |_| Err::<i32, _>(Fault::thrown("the directory is down")),
            |_, result| {
                seen.set(result.copied());
                None
            },
        );
        assert!(failed.is_err());
        assert_eq!(seen.get(), None, "a failed call gives the peer no result");
        assert_eq!(
            filed(&ctx, TraceKind::Ldap),
            [
                r"Core\Ldap\Connection::search",
                r"Core\Ldap\Connection::search failed"
            ]
        );

        let mut quiet = Ctx::buffered();
        let read = std::cell::Cell::new(false);
        let _ = outbound(
            &mut quiet,
            TraceKind::Imap,
            r"Core\Imap::open",
            |_| Ok::<_, Fault>(()),
            |_, _| {
                read.set(true);
                None
            },
        );
        assert!(!read.get(), "a request nobody records never reads the peer");
        assert!(quiet.trace().is_empty());
    }

    /// An outbound call that encloses another event starts no later than it and ends no earlier,
    /// however long the filing after its body takes. A transaction encloses its `BEGIN` this way.
    #[test]
    fn an_outbound_event_encloses_the_events_its_body_files() {
        let mut ctx = recording();
        let _ = outbound(
            &mut ctx,
            TraceKind::Transaction,
            r"Core\Db\Connection::runTransaction",
            |ctx| {
                watched(ctx, Value::null(), TraceKind::File, "begin", None, |_| {
                    Ok::<_, Fault>(())
                })
            },
            |_, _| {
                // The peer runs between the body's end and the filing. It spins until the trace
                // clock has moved, so a start derived from the body's duration would come late.
                let from = nvs_runtime::trace_clock();
                while nvs_runtime::trace_clock() - from < std::time::Duration::from_micros(200) {
                    std::hint::spin_loop();
                }
                None
            },
        );
        let [inner, outer] = ctx.trace() else {
            panic!("two events: {:?}", ctx.trace());
        };
        assert_eq!(outer.kind, TraceKind::Transaction);
        assert!(
            outer.start <= inner.start,
            "{outer:?} starts after {inner:?}"
        );
        assert!(outer.end >= inner.end, "{outer:?} ends before {inner:?}");
    }

    /// `Core\Ldap::connect`, `Core\Imap::open` and `Core\FileTransfer::open` each file one event
    /// of their own kind, and a block the program was not granted is a failed call.
    #[test]
    fn an_open_that_is_not_granted_files_one_failed_client_trace_event() {
        let block = Value::text("partner");
        for (open, kind, label) in [
            (
                crate::ldap::nvs_core_ldap_connect::HELPER,
                TraceKind::Ldap,
                r"Core\Ldap::connect failed",
            ),
            (
                crate::imap::nvs_core_imap_open::HELPER,
                TraceKind::Imap,
                r"Core\Imap::open failed",
            ),
            (
                crate::file_transfer::nvs_core_file_transfer_open::HELPER,
                TraceKind::FileTransfer,
                r"Core\FileTransfer::open failed",
            ),
        ] {
            let mut ctx = recording();
            assert!(
                nvs_runtime::call(open, &mut ctx, &[block]).is_err(),
                "{label}: no grant names the block"
            );
            assert_eq!(filed(&ctx, kind), [label]);
        }
        #[expect(unsafe_code, reason = "the case owns the value it built")]
        drop(unsafe { nvs_runtime::OwnedValue::from_raw(block) });
    }
}
