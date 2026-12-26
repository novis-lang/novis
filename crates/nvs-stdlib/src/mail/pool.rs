//! A block's SMTP sessions, kept open between sends on the core that opened them.
//!
//! Each message over TLS pays a connection, a handshake, two `EHLO`s and `AUTH` before its
//! envelope. A kept session pays one `RSET` instead, which is countable less work
//! (`rule:programs/less-work-is-taken`). The store is [`nvs_runtime::pool`], the one `[db]` and
//! `[ldap]` connections use: per core, keyed by the block's name in the configuration generation
//! that declared it, so a session never serves another block or a reloaded one.
//!
//! **A kept session starts each message with `RSET`.** A server that closed it in the meantime
//! fails the `RSET`, and the send opens one new session in its place. If that one fails too, its
//! error is the send's. Nothing of the message was sent over the closed one, so the replacement
//! cannot deliver it twice.
//!
//! **A session unused for [`IDLE_TIME`] is closed, not reused.** Relays close a quiet client after
//! a while, and many do it sooner than RFC 5321's five minutes. Reusing one that the server is
//! about to close costs a failed `RSET`, so the pool closes it first. The time is fixed, not a
//! setting: `[mail.<name>.pool] idle` is the count of kept sessions, as it is for `[db]`.
//!
//! A session that failed in any way is closed. Only a session whose last message the server
//! accepted goes back to the pool.
//!
//! **A core past the account's connection count keeps no session.** A kept session holds one of
//! the account's `connections` while it waits, and a core cannot wake a send on another core. So
//! with more cores than `connections`, idle sessions on some cores could hold every place while a
//! send on another core waits for one. The cores counted are every core that may run a task,
//! [`nvs_host::worker::task_cores_bound`]: a server's serving cores, where its queue workers also
//! run, and in any other process its own thread and every worker core it may start. In such a
//! process the caller passes `keep = false` to [`deliver`], and each send closes its session when
//! it ends. That costs one handshake per send, and a send waits for a connection only while all of
//! them are sending. With at most as many cores as connections, every core keeps its session. A
//! block with no limit takes no place, so its sessions are always kept.
//!
//! **What it spends:** at most `[mail.<name>.pool] idle` open sessions per block per core between
//! sends, each a socket, a TLS session and its read buffer, and at most `max` while sending. Both
//! are bounded by the configuration, never by traffic. `pool = false` opens and closes a session
//! for every message.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use nvs_runtime::Fault;
use nvs_runtime::pool::Lease;

use super::Endpoint;
use super::account::Connection;
use super::smtp::{self, Envelope, Session};

/// How long a kept session may wait unused before the next send closes it and opens a new one.
pub(super) const IDLE_TIME: Duration = Duration::from_secs(30);

/// Whether a core keeps its session after a send: true when the process has at most as many
/// `cores` that may send as the account has `connections`.
pub(super) fn keeps(cores: usize, connections: u32) -> bool {
    cores <= usize::try_from(connections).unwrap_or(usize::MAX)
}

/// A session in the pool, when its last message ended, and its account's place for it, which
/// frees when the pool closes the session.
#[derive(Debug)]
struct Kept {
    session: Session,
    used: Instant,
    connection: Connection,
}

impl nvs_runtime::HeldConnection for Kept {
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn into_any(self: Box<Self>) -> Box<dyn std::any::Any> {
        self
    }

    /// Only a session whose last message was accepted is released into the pool, so every one
    /// that reaches it may stay.
    fn is_poolable(&self) -> bool {
        true
    }
}

/// Sends one message over a kept session of `lease`'s block, or over a new one, and keeps the
/// session for the next send when the pool is on and `keep` is true. `now` is the instant the
/// send starts, and every wait ends at `now` plus the block's `timeout`.
///
/// # Errors
///
/// `connect`'s, [`smtp::open`]'s and [`smtp::transact`]'s. A kept session that fails its `RSET`
/// is replaced once, and the new session's error is the one returned.
#[allow(clippy::too_many_arguments)]
pub(super) fn deliver(
    lease: Lease,
    now: Instant,
    address: SocketAddr,
    endpoint: &Endpoint,
    envelope: &Envelope<'_>,
    message: &str,
    connect: &mut dyn FnMut() -> Result<Connection, Fault>,
    keep: bool,
    member: &str,
) -> Result<(), Fault> {
    let until = now + endpoint.timeout;
    if !lease.bounds().enabled {
        let _connection = connect()?;
        return smtp::deliver(address, endpoint, until, envelope, message, member);
    }
    let (mut session, connection) = match warm(&lease, now, until, member) {
        Some(warm) => warm,
        None => {
            let connection = connect()?;
            (smtp::open(address, endpoint, until, member)?, connection)
        }
    };
    match smtp::transact(&mut session, endpoint, envelope, message, member) {
        Ok(()) if !keep => {
            // The connection's place frees as `connection` drops, after the session closed.
            session.quit();
            drop(connection);
            drop(lease);
            Ok(())
        }
        Ok(()) => {
            let used = now.max(Instant::now());
            let kept = Kept {
                session,
                used,
                connection,
            };
            nvs_runtime::pool::release(lease, used, Box::new(kept));
            Ok(())
        }
        Err(fault) => {
            session.quit();
            Err(fault)
        }
    }
}

/// A kept session of `lease`'s block, reset for a new message, with its account's place, or
/// `None` when there is none, when it was unused past [`IDLE_TIME`], or when the server closed it.
/// A session closed here frees its place.
fn warm(
    lease: &Lease,
    now: Instant,
    until: Instant,
    member: &str,
) -> Option<(Session, Connection)> {
    let kept = nvs_runtime::pool::take(lease, now)?
        .into_any()
        .downcast::<Kept>()
        .ok()?;
    let Kept {
        mut session,
        used,
        connection,
    } = *kept;
    if now.saturating_duration_since(used) > IDLE_TIME {
        session.quit();
        return None;
    }
    smtp::reset(&mut session, until, member).ok()?;
    Some((session, connection))
}

#[cfg(test)]
mod tests {
    use nvs_config::db::PoolBounds;
    use nvs_config::mail::Tls;
    use nvs_runtime::pool::{Ticket, admit};

    use super::super::send_error::{Kind, SendError};
    use super::super::smtp::tests::{Fake, MESSAGE, ada, block, serve_many};
    use super::*;

    const MEMBER: &str = "Core\\Mail::send";

    /// The ticket of one block, under `bounds`.
    fn ticket(block: &str, bounds: PoolBounds) -> Ticket {
        Ticket::for_settings(format!("mail-test:{block}"), None, bounds)
    }

    /// One message to `ada@example.com` through `ticket`'s pool, starting when it is called.
    /// Each send has its own deadline, as a request's does, so a slow runner that spends the
    /// whole timeout on one send does not start the next one already past its deadline.
    fn send(ticket: &Ticket, address: SocketAddr) -> Result<(), Fault> {
        send_at(ticket, address, Instant::now())
    }

    /// One message to `ada@example.com` through `ticket`'s pool, starting at `now`, with a
    /// connection count of its own.
    fn send_at(ticket: &Ticket, address: SocketAddr, now: Instant) -> Result<(), Fault> {
        let accounts = std::sync::Arc::new(super::super::account::Accounts::new());
        send_with(ticket, address, now, &accounts, true)
    }

    /// One message to `ada@example.com` through `ticket`'s pool, counted in `accounts`, with
    /// `keep` passed to [`deliver`].
    fn send_with(
        ticket: &Ticket,
        address: SocketAddr,
        now: Instant,
        accounts: &std::sync::Arc<super::super::account::Accounts>,
        keep: bool,
    ) -> Result<(), Fault> {
        let lease = admit(ticket.clone()).expect("a free slot");
        let recipients = ada();
        let mut connect = || {
            accounts
                .connect("pool-test", u32::MAX)
                .ok_or_else(|| Fault::thrown("no connection"))
        };
        deliver(
            lease,
            now,
            address,
            &block(Tls::None),
            &Envelope {
                sender: "noreply@example.com",
                recipients: &recipients,
            },
            MESSAGE,
            &mut connect,
            keep,
            MEMBER,
        )
    }

    /// Closes every session the pool keeps under `ticket`, so the fake server's threads end.
    fn close(ticket: &Ticket) {
        let lease = admit(ticket.clone()).expect("a free slot");
        while let Some(kept) = nvs_runtime::pool::take(&lease, Instant::now()) {
            drop(kept);
        }
    }

    fn messages(session: &[String]) -> usize {
        session.iter().filter(|line| *line == "<body>").count()
    }

    /// Two sends to one block open one connection. The second starts with `RSET` and sends no
    /// second `EHLO`.
    // covers: Core\Mail::send
    #[test]
    fn a_second_send_reuses_the_connection() {
        let server = serve_many(Fake::default());
        let pool = ticket("reuse", nvs_config::mail::POOL_DEFAULTS);
        send(&pool, server.address).expect("the first message");
        send(&pool, server.address).expect("the second message");
        close(&pool);
        let sessions = server.stop();
        assert_eq!(sessions.len(), 1, "{sessions:?}");
        assert_eq!(messages(&sessions[0]), 2, "{sessions:?}");
        assert_eq!(
            sessions[0]
                .iter()
                .filter(|line| line.starts_with("EHLO"))
                .count(),
            1,
            "{sessions:?}"
        );
        assert!(sessions[0].contains(&"RSET".to_owned()), "{sessions:?}");
    }

    /// A kept connection the server closed fails its `RSET`, and the send opens one new
    /// connection and sends the message over it.
    ///
    /// The failed reset builds the process's first `SendError`, and that one also sets up the
    /// classes its slots use. Under Miri the setup took 15 to 30 seconds, past the timeout the
    /// new connection shares with the reset, so the test builds one error before it starts.
    // covers: Core\Mail::send
    #[test]
    fn a_connection_the_server_closed_is_replaced_once() {
        drop(SendError::of(Kind::TryLater).fault("A first error, built before the sends."));
        let server = serve_many(Fake {
            close_after_message: true,
            ..Fake::default()
        });
        let pool = ticket("closed", nvs_config::mail::POOL_DEFAULTS);
        send(&pool, server.address).expect("the first message");
        send(&pool, server.address).expect("the message over a new connection");
        close(&pool);
        let sessions = server.stop();
        assert_eq!(sessions.len(), 2, "{sessions:?}");
        assert!(
            sessions.iter().all(|session| messages(session) == 1),
            "{sessions:?}"
        );
    }

    /// A server that sends one reply too many after a message has its connection replaced, so
    /// the extra reply is never read as the answer to a command of the next message.
    // covers: Core\Mail::send
    #[test]
    fn a_reply_too_many_is_never_read_for_the_next_message() {
        drop(SendError::of(Kind::TryLater).fault("A first error, built before the sends."));
        let server = serve_many(Fake {
            after_message: Some("250 queued\r\n250 one reply too many"),
            ..Fake::default()
        });
        let pool = ticket("too-many", nvs_config::mail::POOL_DEFAULTS);
        send(&pool, server.address).expect("the first message");
        send(&pool, server.address).expect("the message over a new connection");
        close(&pool);
        let sessions = server.stop();
        assert_eq!(sessions.len(), 2, "{sessions:?}");
        assert!(
            sessions.iter().all(|session| messages(session) == 1),
            "{sessions:?}"
        );
    }

    /// A message the server refused at its recipient closes its connection, so the next message
    /// starts on a new one.
    // covers: Core\Mail::send
    #[test]
    fn a_message_that_failed_half_way_leaves_no_connection() {
        let server = serve_many(Fake {
            reject: &["ada@example.com"],
            ..Fake::default()
        });
        let pool = ticket("half-way", nvs_config::mail::POOL_DEFAULTS);
        for message in ["first", "second"] {
            assert!(
                send(&pool, server.address).is_err(),
                "the recipient of the {message} message is refused"
            );
        }
        let sessions = server.stop();
        assert_eq!(sessions.len(), 2, "{sessions:?}");
        assert!(
            sessions
                .iter()
                .all(|session| session.last().map(String::as_str) == Some("QUIT")),
            "{sessions:?}"
        );
    }

    /// A connection kept longer than [`IDLE_TIME`] is closed with `QUIT` when the next send
    /// starts, and the send opens a new one.
    // covers: Core\Mail::send
    #[test]
    fn an_idle_connection_is_closed_after_its_idle_time() {
        let server = serve_many(Fake::default());
        let pool = ticket("idle", nvs_config::mail::POOL_DEFAULTS);
        send(&pool, server.address).expect("the first message");
        // The session's last use is the end of the first send, which a slow runner reaches long
        // after it started. So the idle time is counted from the instant that send returned.
        let later = Instant::now() + IDLE_TIME + Duration::from_secs(1);
        send_at(&pool, server.address, later).expect("the second message");
        close(&pool);
        let sessions = server.stop();
        assert_eq!(sessions.len(), 2, "{sessions:?}");
        assert_eq!(
            sessions[0].last().map(String::as_str),
            Some("QUIT"),
            "{sessions:?}"
        );
    }

    /// In a process with more cores that may send than the account has `connections`, a send closes
    /// its session when it ends. The account's place is free again, and the pool keeps nothing.
    // covers: [mail.<name>.limits]
    #[test]
    fn a_core_past_the_connection_count_closes_its_session_after_the_send() {
        assert!(
            keeps(4, 4),
            "four cores with four connections keep their sessions"
        );
        assert!(!keeps(5, 4), "a fifth core keeps no session");
        let server = serve_many(Fake::default());
        let pool = ticket("past-the-count", nvs_config::mail::POOL_DEFAULTS);
        let accounts = std::sync::Arc::new(super::super::account::Accounts::new());
        send_with(&pool, server.address, Instant::now(), &accounts, false)
            .expect("the first message");
        assert_eq!(
            accounts.open("pool-test"),
            0,
            "the place is free after the send"
        );
        let lease = admit(pool.clone()).expect("a free slot");
        assert!(
            nvs_runtime::pool::take(&lease, Instant::now()).is_none(),
            "the pool keeps no session"
        );
        drop(lease);
        send_with(&pool, server.address, Instant::now(), &accounts, false)
            .expect("the second message");
        let sessions = server.stop();
        assert_eq!(sessions.len(), 2, "{sessions:?}");
        assert!(
            sessions
                .iter()
                .all(|session| session.last().map(String::as_str) == Some("QUIT")),
            "{sessions:?}"
        );
    }

    /// `pool = false` opens a connection for every message and ends each with `QUIT`.
    // covers: Core\Mail::send
    #[test]
    fn pool_false_opens_one_connection_per_send() {
        let server = serve_many(Fake::default());
        let off = PoolBounds {
            enabled: false,
            ..nvs_config::mail::POOL_DEFAULTS
        };
        let pool = ticket("off", off);
        send(&pool, server.address).expect("the first message");
        send(&pool, server.address).expect("the second message");
        let sessions = server.stop();
        assert_eq!(sessions.len(), 2, "{sessions:?}");
        assert!(
            sessions
                .iter()
                .all(|session| session.last().map(String::as_str) == Some("QUIT")),
            "{sessions:?}"
        );
    }

    /// A connection kept for one block is never used for another, even to the same server.
    // covers: Core\Mail::send
    #[test]
    fn a_pooled_connection_never_serves_another_block() {
        let server = serve_many(Fake::default());
        let first = ticket("first", nvs_config::mail::POOL_DEFAULTS);
        let second = ticket("second", nvs_config::mail::POOL_DEFAULTS);
        send(&first, server.address).expect("the first block's message");
        send(&second, server.address).expect("the second block's message");
        close(&first);
        close(&second);
        let sessions = server.stop();
        assert_eq!(sessions.len(), 2, "{sessions:?}");
        assert!(
            sessions.iter().all(|session| messages(session) == 1),
            "{sessions:?}"
        );
    }
}
