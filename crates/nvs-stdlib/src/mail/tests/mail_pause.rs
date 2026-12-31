//! A throttle reply pauses every send of the account, and the account restarts slowly
//! (`rule:core-classes/mail-account-limits`).
//!
//! The sends here go through `Core\Mail::send` to a fake server, and each case sends as an
//! account of its own (its `from`), because the process's table of accounts is shared by every
//! test of the run. The rate cases read a table of their own, on instants they choose.

use std::time::{Duration, Instant};

use nvs_config::mail::{Counted, Limit, Limits, Period};

use super::super::account::{Accounts, Take};
use super::super::send_error::tests::{Seen, seen};
use super::super::smtp::tests::{Fake, serve, serve_many};
use super::*;

/// A context that sends as `from` through the block `site`, at the fake server on `port`.
fn site_at(port: u16, from: &str) -> Ctx {
    granted_site(
        &format!("host = \"127.0.0.1\"\nport = {port}\nfrom = \"{from}\"\npool = false\n"),
        false,
    )
}

/// One send through `ctx`, with its arguments freed. It calls the body of `Core\Mail::send`, so
/// a failure is the `Fault` it throws.
fn send_once(ctx: &mut Ctx) -> Result<(), Fault> {
    let args = send_args(Value::text("Hello"), Value::null(), Vec::new());
    let recipients = std::cell::Cell::new(None);
    let sent = super::super::send(ctx, &args, "Core\\Mail::send", &recipients);
    release(args.into_iter().chain(sent.as_ref().ok().copied()));
    sent.map(drop)
}

/// The account `site_at` sends as.
fn account_of(from: &str) -> String {
    account::key("127.0.0.1", None, from)
}

/// One failed send to a fake server that answers as `fake` does.
fn failed(fake: Fake, from: &str) -> Fault {
    let (address, server) = serve(fake);
    let fault = send_once(&mut site_at(address.port(), from)).expect_err("the send failed");
    server.join().expect("the fake server");
    fault
}

/// Whether the process's table has the account paused now.
fn is_paused(from: &str) -> bool {
    let limits = Limits::default();
    matches!(
        account::process().take(&account_of(from), &limits, 0, Instant::now()),
        Take::Paused { .. }
    )
}

/// A `421` greeting pauses the account. The next send of the account throws `TryLater` with
/// the time left, to any recipient.
// covers: [mail.<name>.limits]
#[cfg_attr(miri, ignore = "opens a loopback socket, which Miri does not emulate")]
#[test]
fn a_greeting_421_pauses_every_send_of_the_account() {
    let from = "pause-greeting@example.com";
    let fault = failed(
        Fake {
            greeting: Some("421 4.3.2 Too many connections"),
            ..Fake::default()
        },
        from,
    );
    assert_eq!(seen(&fault).code, 421);
    assert!(is_paused(from), "a 421 greeting paused nothing");
    let other = account::process().take(&account_of(from), &Limits::default(), 5, Instant::now());
    let Take::Paused { at } = other else {
        panic!("a send to other recipients was not paused: {other:?}");
    };
    let left = at.saturating_duration_since(Instant::now());
    assert!(
        left > Duration::from_secs(290) && left <= send_error::RETRY_AFTER,
        "{left:?}"
    );
}

/// A `451` after the final `.` pauses the account, as a throttle before the message does.
// covers: [mail.<name>.limits]
#[cfg_attr(miri, ignore = "opens a loopback socket, which Miri does not emulate")]
#[test]
fn a_4xx_after_the_message_pauses_the_account() {
    let from = "pause-after-dot@example.com";
    let fault = failed(
        Fake {
            after_message: Some("451 4.7.1 Sending rate exceeded"),
            ..Fake::default()
        },
        from,
    );
    assert_eq!(seen(&fault).code, 451);
    assert!(is_paused(from), "a 451 after the message paused nothing");
}

/// A 4xx about a mailbox, such as `450` busy or `452` out of space, fails this message alone.
/// The account goes on sending.
// covers: [mail.<name>.limits]
#[cfg_attr(miri, ignore = "opens a loopback socket, which Miri does not emulate")]
#[test]
fn a_mailbox_reply_pauses_no_account() {
    let cases: [(&str, Fake); 3] = [
        (
            "mailbox-450-from@example.com",
            Fake {
                answers: &[("MAIL FROM", "450 4.2.1 Mailbox busy")],
                ..Fake::default()
            },
        ),
        (
            "mailbox-452-after-dot@example.com",
            Fake {
                after_message: Some("452 4.2.2 Mailbox full"),
                ..Fake::default()
            },
        ),
        (
            "mailbox-452-data@example.com",
            Fake {
                answers: &[("DATA", "452 Insufficient system storage")],
                ..Fake::default()
            },
        ),
    ];
    for (from, fake) in cases {
        let fault = failed(fake, from);
        assert_eq!(seen(&fault).kind, Kind::TryLater, "{from}");
        assert!(
            !is_paused(from),
            "{from}: a mailbox reply paused the account"
        );
    }
}

/// A `421`, a `451` and any 4xx with an enhanced status `4.7.x` ask the sender to slow down, so
/// each pauses the account.
// covers: [mail.<name>.limits]
#[cfg_attr(miri, ignore = "opens a loopback socket, which Miri does not emulate")]
#[test]
fn a_throttle_reply_pauses_the_account() {
    let cases: [(&str, Fake); 3] = [
        (
            "throttle-421-from@example.com",
            Fake {
                answers: &[("MAIL FROM", "421 Service not available")],
                ..Fake::default()
            },
        ),
        (
            "throttle-451-data@example.com",
            Fake {
                answers: &[("DATA", "451 Requested action aborted")],
                ..Fake::default()
            },
        ),
        (
            "throttle-450-policy@example.com",
            Fake {
                after_message: Some("450 4.7.28 Unusual rate of mail"),
                ..Fake::default()
            },
        ),
    ];
    for (from, fake) in cases {
        let fault = failed(fake, from);
        assert_eq!(seen(&fault).kind, Kind::TryLater, "{from}");
        assert!(is_paused(from), "{from}: a throttle reply paused nothing");
    }
}

/// A `451` to one `RCPT TO` is about that recipient, so the account goes on sending.
// covers: [mail.<name>.limits]
#[cfg_attr(miri, ignore = "opens a loopback socket, which Miri does not emulate")]
#[test]
fn a_recipient_4xx_pauses_nothing() {
    let from = "pause-recipient@example.com";
    let fault = failed(
        Fake {
            answers: &[("RCPT TO", "451 4.2.2 Mailbox busy")],
            ..Fake::default()
        },
        from,
    );
    assert_eq!(seen(&fault).rejected, ["ada@example.com"]);
    assert!(!is_paused(from), "a recipient's 451 paused the account");
}

/// A block with no limit sends with `[cache.shared]` on a port where no store listens. The send
/// opens no store and counts nothing in the process. With a limit, the same send opens the store
/// once and throws `TryLater`.
// covers: [mail.<name>.limits]
#[cfg_attr(miri, ignore = "opens a loopback socket, which Miri does not emulate")]
#[test]
fn a_send_with_no_limits_makes_no_store_round_trip() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let closed = listener.local_addr().expect("its address").port();
    drop(listener);
    let site = |port: u16, from: &str, limits: &str| {
        granted_site(
            &format!(
                "host = \"127.0.0.1\"
port = {port}
from = \"{from}\"
pool = false
{limits}
                 [cache.shared]
url = \"redis://127.0.0.1:{closed}\"
"
            ),
            false,
        )
    };
    let opens = || STORE_OPENS.with(std::cell::Cell::get);

    let from = "no-limits@example.com";
    let (address, server) = serve(Fake::default());
    let before = opens();
    send_once(&mut site(address.port(), from, "")).expect("a send with no limits");
    server.join().expect("the fake server");
    assert_eq!(
        opens() - before,
        0,
        "a send with no limits opened the store"
    );
    assert!(
        !account::process().counted(&account_of(from)),
        "a send with no limits counted its message"
    );

    let limited = "with-limits@example.com";
    let before = opens();
    let fault = send_once(&mut site(
        1,
        limited,
        "
[mail.site.limits]
messages_per_minute = 30
",
    ))
    .expect_err("the store does not answer");
    assert_eq!(
        opens() - before,
        1,
        "a send with a limit opens the store once"
    );
    assert_eq!(seen(&fault).kind, Kind::TryLater);
}

/// A send during a pause throws `TryLater` with the time left, and the server sees no
/// connection.
// covers: [mail.<name>.limits]
#[cfg_attr(miri, ignore = "opens a loopback socket, which Miri does not emulate")]
#[test]
fn a_send_during_a_pause_opens_no_connection() {
    let from = "pause-no-connection@example.com";
    account::process().pause(&account_of(from), send_error::RETRY_AFTER, Instant::now());
    let many = serve_many(Fake::default());
    let fault =
        send_once(&mut site_at(many.address.port(), from)).expect_err("a send during the pause");
    let sessions = many.stop();
    assert!(
        sessions.is_empty(),
        "the paused send connected: {sessions:?}"
    );
    let error = seen(&fault);
    assert_eq!(error.kind, Kind::TryLater);
    assert_eq!(error.code, 0);
    let left = error.retry_after.expect("the time left");
    assert!(
        left > Duration::from_secs(290) && left <= send_error::RETRY_AFTER,
        "{left:?}"
    );
    assert!(
        error
            .message
            .contains("asked the account of block `site` to wait"),
        "{}",
        error.message
    );
}

/// Eight threads send at once as one account with `messages_per_minute = 5`, two messages
/// each. Exactly five are accepted, the server sees five messages, and every other send throws
/// `TryLater` naming the limit. The threads stand in for the cores of one server process.
/// `connections = 8` keeps the connection cap out of the count: a test thread has no host to
/// park on, so a send that waited for a connection would throw at once.
// covers: [mail.<name>.limits]
#[cfg_attr(miri, ignore = "opens a loopback socket, which Miri does not emulate")]
#[test]
fn a_limit_holds_under_sends_from_several_cores() {
    let from = "limit-several-cores@example.com";
    let many = serve_many(Fake::default());
    let port = many.address.port();
    let start = std::sync::Barrier::new(8);
    // A fault has values, which stay on their thread, so each thread reads its own.
    let results: Vec<Result<(), Seen>> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    let mut ctx = granted_site(
                        &format!(
                            "host = \"127.0.0.1\"\nport = {port}\nfrom = \"{from}\"\npool = false\n\n\
                             [mail.site.limits]\nmessages_per_minute = 5\nconnections = 8\n"
                        ),
                        false,
                    );
                    start.wait();
                    [(); 2].map(|()| send_once(&mut ctx).map_err(|fault| seen(&fault)))
                })
            })
            .collect();
        threads
            .into_iter()
            .flat_map(|thread| thread.join().expect("a sending thread"))
            .collect()
    });
    let sessions = many.stop();
    let accepted = results.iter().filter(|sent| sent.is_ok()).count();
    assert_eq!(accepted, 5, "{results:?}");
    let delivered = sessions
        .iter()
        .flatten()
        .filter(|line| line.as_str() == "<body>")
        .count();
    assert_eq!(delivered, 5, "{sessions:?}");
    for error in results.iter().filter_map(|sent| sent.as_ref().err()) {
        assert_eq!(error.kind, Kind::TryLater);
        assert!(
            error.message.contains("messages_per_minute = 5"),
            "{}",
            error.message
        );
    }
}

const ACCOUNT: &str = "smtp.example.com\0user\0app";

/// Sends `n` messages at `at`, and answers how many were taken.
fn send_many(accounts: &Accounts, limits: &Limits, n: usize, at: Instant) -> usize {
    (0..n)
        .filter(|_| {
            matches!(
                accounts.take(ACCOUNT, limits, 1, at),
                Take::Taken | Take::Resumed
            )
        })
        .count()
}

/// The rate `take` reports once the account has used it up at `at`, or `None` once it sends
/// without a rate. A hundred messages are far more than any rate the tests here reach.
fn rate_at(accounts: &Accounts, limits: &Limits, at: Instant) -> Option<u64> {
    for _ in 0..100 {
        match accounts.take(ACCOUNT, limits, 1, at) {
            Take::Slowed { rate, .. } => return Some(rate),
            Take::Full { .. } => return None,
            Take::Paused { at } => panic!("still paused until {at:?}"),
            Take::Taken | Take::Resumed => {}
        }
    }
    None
}

/// After a pause, the account sends half the messages of the minute before the throttle.
// covers: [mail.<name>.limits]
#[test]
fn after_a_pause_the_account_sends_at_half_its_rate() {
    let accounts = Accounts::new();
    let start = Instant::now();
    let none = Limits::default();
    assert_eq!(send_many(&accounts, &none, 10, start), 10);
    let paused = accounts.pause(ACCOUNT, send_error::RETRY_AFTER, start);
    assert_eq!(paused.length, send_error::RETRY_AFTER);
    assert!(matches!(
        accounts.take(ACCOUNT, &none, 1, start),
        Take::Paused { .. }
    ));
    let after = paused.until;
    assert_eq!(accounts.take(ACCOUNT, &none, 1, after), Take::Resumed);
    assert_eq!(send_many(&accounts, &none, 4, after), 4);
    assert!(matches!(
        accounts.take(ACCOUNT, &none, 1, after),
        Take::Slowed { rate: 5, .. }
    ));

    // A second throttle before the pause and one more of its length are over doubles it.
    let again = accounts.pause(ACCOUNT, send_error::RETRY_AFTER, after);
    assert_eq!(again.length, 2 * send_error::RETRY_AFTER);
    let mut length = again.length;
    for _ in 0..10 {
        length = accounts
            .pause(ACCOUNT, send_error::RETRY_AFTER, again.until)
            .length;
    }
    assert_eq!(length, super::super::account::LONGEST_PAUSE);
}

/// Each minute without a throttle raises the rate by a quarter, until the account sends as
/// many as before the throttle, and then it sends without a rate.
// covers: [mail.<name>.limits]
#[test]
fn the_rate_climbs_back_while_no_throttle_comes() {
    let accounts = Accounts::new();
    let start = Instant::now();
    let none = Limits::default();
    assert_eq!(send_many(&accounts, &none, 10, start), 10);
    let until = accounts
        .pause(ACCOUNT, send_error::RETRY_AFTER, start)
        .until;
    let minute = Duration::from_secs(60);
    let mut rates = Vec::new();
    for minutes in 0..4 {
        let at = until + minute * minutes + Duration::from_secs(1);
        rates.push(rate_at(&accounts, &none, at));
    }
    assert_eq!(rates, [Some(5), Some(7), Some(9), None]);
}

/// The climb stops at the block's `messages_per_minute`, and that limit counts from then on.
// covers: [mail.<name>.limits]
#[test]
fn a_configured_limit_caps_the_climb() {
    let accounts = Accounts::new();
    let start = Instant::now();
    let limits = Limits {
        windows: vec![Limit {
            counted: Counted::Messages,
            period: Period::Minute,
            most: 8,
            key: "messages_per_minute",
        }],
        ..Limits::default()
    };
    assert_eq!(send_many(&accounts, &limits, 8, start), 8);
    let until = accounts
        .pause(ACCOUNT, send_error::RETRY_AFTER, start)
        .until;
    let minute = Duration::from_secs(60);
    let mut seen = Vec::new();
    for minutes in 0..5 {
        let at = until + minute * minutes * 2 + Duration::from_secs(1);
        let before = seen.len();
        loop {
            match accounts.take(ACCOUNT, &limits, 1, at) {
                Take::Taken | Take::Resumed => seen.push(minutes),
                Take::Slowed { rate, .. } => {
                    assert!(rate < 8, "the rate {rate} passed the limit");
                    break;
                }
                Take::Full { limit, .. } => {
                    assert_eq!(limit.most, 8);
                    break;
                }
                Take::Paused { .. } => panic!("still paused"),
            }
        }
        assert!(
            seen.len() - before <= 8,
            "{} sends in one minute",
            seen.len() - before
        );
    }
    let last = seen.iter().filter(|minutes| **minutes == 4).count();
    assert_eq!(last, 8, "after the climb, the configured limit counts");
}

/// A pause writes one `warning` record that names the block, the reply and the end, and the
/// first send after it writes one `info` record.
// covers: [mail.<name>.limits]
#[cfg_attr(miri, ignore = "opens a loopback socket, which Miri does not emulate")]
#[test]
fn a_pause_and_its_end_are_logged() {
    let from = "pause-logged@example.com";
    let (address, server) = serve(Fake {
        greeting: Some("421 4.3.2 Too many connections"),
        ..Fake::default()
    });
    let mut ctx = site_at(address.port(), from);
    ctx.set_diagnostic_sink(nvs_runtime::OutputSink::Buffer(Vec::new()));
    send_once(&mut ctx).expect_err("a 421 greeting");
    server.join().expect("the fake server");
    let said = String::from_utf8(ctx.take_buffered_diagnostic().unwrap_or_default())
        .expect("the log is text");
    assert!(said.contains("block `site` is paused until"), "{said}");
    assert!(said.contains("421 4.3.2 Too many connections"), "{said}");

    // A second account was paused a minute ago for one second, so its next send is the first
    // after the end. A pause is never made shorter, so the first account cannot show it.
    let ended = "pause-ended@example.com";
    let past = Instant::now()
        .checked_sub(Duration::from_secs(60))
        .expect("an instant a minute ago");
    account::process().pause(&account_of(ended), Duration::from_secs(1), past);
    let (address, server) = serve(Fake::default());
    let mut ctx = site_at(address.port(), ended);
    ctx.set_diagnostic_sink(nvs_runtime::OutputSink::Buffer(Vec::new()));
    send_once(&mut ctx).expect("the first send after the pause");
    server.join().expect("the fake server");
    let said = String::from_utf8(ctx.take_buffered_diagnostic().unwrap_or_default())
        .expect("the log is text");
    assert!(
        said.contains("The pause of the mail account of block `site` ended"),
        "{said}"
    );
}

/// Under `nvs test`, a `421` answer pauses the account for the rest of that test alone. The
/// next test, and the process's table, have no pause.
// covers: Core\Test::answerMail
#[test]
fn a_test_s_pause_ends_with_the_test() {
    let (mut ctx, records) = kept_site(None);
    records.answer_mail(nvs_runtime::test_records::MailAnswer::Reply(
        "421 4.7.0 Try again later".to_owned(),
    ));
    let fault = send_once(&mut ctx).expect_err("the answered send");
    assert_eq!(seen(&fault).code, 421);
    let fault = send_once(&mut ctx).expect_err("a send during the test's pause");
    let error = seen(&fault);
    assert_eq!(error.kind, Kind::TryLater);
    assert_eq!(error.code, 0);
    assert!(records.sent().is_empty(), "a paused send was kept");
    let account = account::key("mail.example.com", None, "noreply@example.com");
    assert!(records.mail_paused(&account).is_some());

    let (mut next, next_records) = kept_site(None);
    send_once(&mut next).expect("the next test sends");
    assert_eq!(next_records.sent().len(), 1);
    assert!(
        !is_paused_key(&account),
        "the test's pause reached the process"
    );
}

/// Whether the process's table has the account of `key` paused now.
fn is_paused_key(key: &str) -> bool {
    matches!(
        account::process().take(key, &Limits::default(), 0, Instant::now()),
        Take::Paused { .. }
    )
}
