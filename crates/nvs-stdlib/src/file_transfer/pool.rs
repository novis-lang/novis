//! A block's FTP, FTPS and SFTP connections, kept open between requests on the core that opened
//! them (`rule:core-classes/file-transfer` § *Connections are pooled per block*).
//!
//! An SFTP sign-in pays a TCP connection, a key exchange, a sign-in and the subsystem's version
//! exchange, and an FTPS one a TLS handshake, `USER`, `PASS`, `FEAT` and more. A kept connection
//! pays one round trip instead, which is countable less work (`rule:programs/less-work-is-taken`).
//! The store is [`nvs_runtime::pool`], the one `[db]`, `[ldap]` and `[mail]` connections use: per
//! core, under the key `file_transfer:<name>` scoped to the configuration generation that declared
//! the block. So a connection never serves another block, and a reload that changes a block's
//! host, user or secret starts a new pool. The block alone decides the TLS policy, and the boot
//! checks its relaxations against the grants, so the policy needs no place in the key.
//!
//! **A connection goes back to the pool only when nothing a request began on it is open**
//! ([`Transport::is_poolable`]): no download or upload holds it, an SFTP connection waits on no
//! reply but the ones of a `CLOSE` it already sent, an FTP connection has no data connection open
//! and no unread reply, and neither failed. Anything else is closed with the request. A request
//! that still holds a download when it ends closes its connection too.
//!
//! **A kept connection is reset before the next request uses it** ([`Transport::reset`]), which is
//! where `rule:security/db-pool-reset-is-a-boundary` puts it. FTP sends `TYPE I` again. SFTP reads
//! the replies of the `CLOSE`s the last request sent, throws every reply nobody took away, and
//! asks for the attributes of `.`. Either is one round trip, and a server that closed the
//! connection in the meantime fails it. The connection is then closed, and the request opens a new
//! one. FTP never sends `CWD`, since every path is sent whole, so no folder survives into the next
//! request.
//!
//! **A `known_hosts_file` is read again per new connection**, so a kept SFTP connection keeps the
//! host key it checked until the pool's `lifetime` retires it. A reload starts a new pool at once.
//!
//! A `directory` block is never pooled: it opens no connection.
//!
//! **What it spends:** at most `[file_transfer.<name>.pool] idle` open connections per block per
//! core between requests, each a socket and its client state (about 36 KiB for SFTP), and at most
//! `max` while requests use them. Both are bounded by the configuration, never by traffic.
//! `pool = false` opens and closes a connection for every `open`.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use nvs_config::db::PoolBounds;
use nvs_config::snapshot::Snapshot;
use nvs_config::tree::FileTransferBlock;
use nvs_runtime::pool::{Lease, Ticket};
use nvs_runtime::{Ctx, Fault, ThrownClass};

use super::{Held, Transport};

/// The pool's ticket for `[file_transfer.<endpoint>]` as `generation` declares it, under the
/// block's own bounds. With no configuration the key is the block's name alone.
pub(super) fn ticket(
    generation: Option<&Arc<Snapshot>>,
    endpoint: &str,
    block: &FileTransferBlock,
) -> Ticket {
    let bounds = nvs_config::file_transfer::pool_for(endpoint, block, &BTreeMap::new())
        .unwrap_or(PoolBounds::OFF);
    let key = format!("file_transfer:{endpoint}");
    match generation {
        Some(generation) => Ticket::for_block(generation, &key, bounds),
        None => Ticket::for_settings(key, None, bounds),
    }
}

/// A connection of `ticket`'s block and the lease it is live under: a kept one, reset, or a new
/// one from `fresh`. A request that is at the pool's `max` waits up to the pool's `acquire`, and
/// never past `timeout` from now.
///
/// # Errors
///
/// A catchable `IOError` when the block already has its `max` of connections on this core and
/// none frees in time, and `fresh`'s errors.
pub(super) fn connect(
    ctx: &mut Ctx,
    ticket: Ticket,
    timeout: Duration,
    endpoint: &str,
    member: &str,
    fresh: impl FnOnce(&mut Ctx) -> Result<Box<dyn Transport>, Fault>,
) -> Result<(Lease, Box<dyn Transport>), Fault> {
    let enabled = ticket.bounds.enabled;
    let max = ticket.bounds.max;
    let full = |waited: &str| {
        Fault::thrown_as(
            ThrownClass::Io,
            format!(
                "{member}: `[file_transfer.{endpoint}]` already has its `max` of {max} \
                 connections open on this core, and {waited}. Raise \
                 `[file_transfer.{endpoint}.pool] max`, or open fewer connections at once."
            ),
        )
    };
    let lease = match nvs_runtime::pool::admit(ticket.clone()) {
        Some(lease) => lease,
        None => crate::db::pool::wait_for_slot(ctx, ticket, &full, Some(Instant::now() + timeout))?,
    };
    if enabled && let Some(kept) = warm(ctx, &lease, member) {
        return Ok((lease, kept));
    }
    let transport = fresh(ctx)?;
    Ok((lease, transport))
}

/// A kept connection of `lease`'s block, reset for this request, or `None` when there is none or
/// its reset failed. A connection that fails its reset is closed here.
fn warm(ctx: &mut Ctx, lease: &Lease, member: &str) -> Option<Box<dyn Transport>> {
    let kept = nvs_runtime::pool::take(lease, Instant::now())?
        .into_any()
        .downcast::<Held>()
        .ok()?;
    let mut transport = kept.transport?;
    transport.reset(ctx, member).ok()?;
    Some(transport)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::net::SocketAddr;

    use nvs_runtime::OutputSink;

    use super::super::ftp::Ftp;
    use super::super::ftp::tests as ftp_tests;
    use super::super::sftp::Sftp;
    use super::super::sftp::tests as sftp_tests;
    use super::super::{Download, with_transport};
    use super::*;

    const MEMBER: &str = r"Core\FileTransfer::open";
    const TIMEOUT: Duration = Duration::from_secs(20);

    /// The ticket of the block `partner` in `generation`, with the mail block's pool defaults.
    fn pooled(generation: &Arc<Snapshot>) -> Ticket {
        Ticket::for_block(
            generation,
            "file_transfer-test:partner",
            nvs_config::file_transfer::POOL_DEFAULTS,
        )
    }

    /// One request: it takes a connection from `ticket`'s pool or opens one with `fresh`, runs
    /// `run` over it, and ends, which releases the connection to the pool.
    fn request<R>(
        ticket: &Ticket,
        fresh: impl FnOnce(&mut Ctx) -> Result<Box<dyn Transport>, Fault>,
        run: impl FnOnce(&mut dyn Transport, &mut Ctx) -> Result<R, Fault>,
    ) -> R {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let (lease, transport) =
            connect(&mut ctx, ticket.clone(), TIMEOUT, "partner", MEMBER, fresh)
                .expect("a connection");
        let held = Held {
            transport: Some(transport),
        };
        let key = ctx.hold_open_connection(None, Some(lease), Box::new(held));
        let out = with_transport(&mut ctx, key, MEMBER, run).expect("the call");
        drop(ctx);
        out
    }

    /// An SFTP connection to the test server at `address`, counted in `opened`.
    fn sftp(
        address: SocketAddr,
        opened: &Cell<u32>,
    ) -> impl FnOnce(&mut Ctx) -> Result<Box<dyn Transport>, Fault> {
        move |ctx: &mut Ctx| {
            opened.set(opened.get() + 1);
            let transport: Box<dyn Transport> =
                Box::new(Sftp::over(ctx, sftp_tests::server(address), MEMBER)?);
            Ok(transport)
        }
    }

    /// Closes every connection the pool keeps under `ticket`, so the test servers' threads end.
    fn drain(ticket: &Ticket) {
        let lease = nvs_runtime::pool::admit(ticket.clone()).expect("a free slot");
        while let Some(kept) = nvs_runtime::pool::take(&lease, Instant::now()) {
            drop(kept);
        }
    }

    /// The names in `folder`, sorted.
    fn names(transport: &mut dyn Transport, ctx: &mut Ctx) -> Result<Vec<String>, Fault> {
        let mut names: Vec<String> = transport
            .list(ctx, "", MEMBER)?
            .into_iter()
            .map(|item| item.name)
            .collect();
        names.sort();
        Ok(names)
    }

    /// Two requests to one block open one SFTP connection, and the second one's calls work over
    /// it. The server serves one connection only.
    // covers: Core\FileTransfer::open
    #[cfg_attr(
        miri,
        ignore = "`ring` runs C and assembly, which Miri cannot interpret"
    )]
    #[test]
    fn a_second_request_reuses_the_connection() {
        let (_dir, root) = sftp_tests::scratch("pool-reuse");
        std::fs::write(root.join("a.txt"), b"one").unwrap();
        let (address, thread) = sftp_tests::serve(&root, true, 1);
        let generation = Arc::new(Snapshot::default());
        let pool = pooled(&generation);
        let opened = Cell::new(0);
        let first = request(&pool, sftp(address, &opened), names);
        let second = request(&pool, sftp(address, &opened), names);
        assert_eq!(first, ["a.txt"]);
        assert_eq!(second, ["a.txt"]);
        assert_eq!(opened.get(), 1);
        drain(&pool);
        thread.join().expect("the server").expect("one connection");
    }

    /// A request that still holds a download when it ends closes its connection, and the next
    /// request opens a new one.
    // covers: Core\FileTransfer::open
    #[cfg_attr(
        miri,
        ignore = "`ring` runs C and assembly, which Miri cannot interpret"
    )]
    #[test]
    fn a_connection_with_an_open_download_is_closed_and_not_returned() {
        let (_dir, root) = sftp_tests::scratch("pool-download");
        std::fs::write(root.join("a.bin"), vec![1_u8; 1 << 20]).unwrap();
        let (address, thread) = sftp_tests::serve(&root, true, 2);
        let generation = Arc::new(Snapshot::default());
        let pool = pooled(&generation);
        let opened = Cell::new(0);
        let held: Box<dyn Download> = request(&pool, sftp(address, &opened), |transport, ctx| {
            let mut download = transport.read_from(ctx, "a.bin", 0, MEMBER)?;
            assert!(download.next(ctx, MEMBER)?.is_some());
            Ok(download)
        });
        // The download outlived its request, so the connection was closed, not kept.
        drop(held);
        let second = request(&pool, sftp(address, &opened), names);
        assert_eq!(second, ["a.bin"]);
        assert_eq!(opened.get(), 2);
        drain(&pool);
        thread.join().expect("the server").expect("two connections");
    }

    /// A download dropped before its end leaves the replies of its reads on their way. The
    /// connection is kept, and its reset reads and throws away those replies, so the next request
    /// downloads the same file and gets exactly its bytes over the same connection.
    // covers: Core\FileTransfer::open
    #[cfg_attr(
        miri,
        ignore = "`ring` runs C and assembly, which Miri cannot interpret"
    )]
    #[test]
    fn a_request_never_reads_the_replies_another_left_unread() {
        let (_dir, root) = sftp_tests::scratch("pool-unread");
        let content: Vec<u8> = (0..1_u32 << 20).map(|at| (at % 251) as u8).collect();
        std::fs::write(root.join("a.bin"), &content).unwrap();
        let (address, thread) = sftp_tests::serve(&root, true, 1);
        let generation = Arc::new(Snapshot::default());
        let pool = pooled(&generation);
        let opened = Cell::new(0);
        request(&pool, sftp(address, &opened), |transport, ctx| {
            let mut download = transport.read_from(ctx, "a.bin", 0, MEMBER)?;
            assert!(download.next(ctx, MEMBER)?.is_some());
            drop(download);
            Ok(())
        });
        let second = request(&pool, sftp(address, &opened), |transport, ctx| {
            let mut download = transport.read_from(ctx, "a.bin", 0, MEMBER)?;
            let mut whole = Vec::new();
            while let Some(chunk) = download.next(ctx, MEMBER)? {
                whole.extend_from_slice(&chunk);
            }
            Ok(whole)
        });
        assert!(second == content, "the second download differs");
        assert_eq!(opened.get(), 1);
        drain(&pool);
        thread.join().expect("the server").expect("one connection");
    }

    /// A reload that points the block at another server starts a new pool: the request under the
    /// new configuration opens its own connection, and never uses the one the old one kept.
    // covers: Core\FileTransfer::open
    #[cfg_attr(
        miri,
        ignore = "`ring` runs C and assembly, which Miri cannot interpret"
    )]
    #[test]
    fn a_reload_starts_a_new_pool() {
        let (_old_dir, old_root) = sftp_tests::scratch("pool-old");
        let (_new_dir, new_root) = sftp_tests::scratch("pool-new");
        std::fs::write(old_root.join("old.txt"), b"old").unwrap();
        std::fs::write(new_root.join("new.txt"), b"new").unwrap();
        let (old_address, old_thread) = sftp_tests::serve(&old_root, true, 1);
        let (new_address, new_thread) = sftp_tests::serve(&new_root, true, 1);
        let before = pooled(&Arc::new(Snapshot::default()));
        let after = pooled(&Arc::new(Snapshot::default()));
        assert_ne!(before.key, after.key);
        let opened = Cell::new(0);
        assert_eq!(
            request(&before, sftp(old_address, &opened), names),
            ["old.txt"]
        );
        assert_eq!(
            request(&after, sftp(new_address, &opened), names),
            ["new.txt"]
        );
        assert_eq!(opened.get(), 2);
        drain(&before);
        drain(&after);
        old_thread
            .join()
            .expect("the old server")
            .expect("one connection");
        new_thread
            .join()
            .expect("the new server")
            .expect("one connection");
    }

    /// No `max` bounds a `directory` block or one with `pool = false`, so a served request that
    /// opens connections and closes none stops at its share of the process's descriptors.
    // covers: Core\FileTransfer::open
    #[cfg_attr(
        miri,
        ignore = "reads a limit with `getrlimit`, which Miri does not emulate"
    )]
    #[test]
    fn a_request_that_closes_no_connection_stops_at_its_share() {
        const ONE_TOO_MANY: usize = 4096;

        let folder = nvs_repo::scratch("file-transfer-share");
        let path = folder.display();
        let mut ctx = Ctx::new(OutputSink::Sink);
        ctx.set_config(crate::tests::granting(&format!(
            "[file_transfer.partner]\ndirectory = '{path}'\n\
             [capabilities.file_transfer]\nconnect = [\"partner\"]\n\
             [capabilities.fs]\nread = ['{path}']\n"
        )));
        ctx.set_run_kind(nvs_runtime::RunKind::Job);
        let mut opened = 0;
        let refused = loop {
            if let Err(refused) = super::super::open(&mut ctx, "partner") {
                break refused;
            }
            opened += 1;
            assert!(
                opened <= ONE_TOO_MANY,
                "one request opened {opened} connections and was not stopped"
            );
        };
        assert!(opened > 0, "the first one opens: {refused:?}");
        let Fault::Thrown(class, message) = refused else {
            panic!("a full share is an error the program can catch: {refused:?}");
        };
        assert_eq!(class, ThrownClass::Io);
        assert!(message.contains("one request may have"), "{message}");
    }

    /// `pool = false` opens a connection for every request.
    // covers: Core\FileTransfer::open
    #[cfg_attr(
        miri,
        ignore = "`ring` runs C and assembly, which Miri cannot interpret"
    )]
    #[test]
    fn pool_false_opens_one_connection_per_request() {
        let (_dir, root) = sftp_tests::scratch("pool-off");
        let (address, thread) = sftp_tests::serve(&root, true, 2);
        let off = Ticket::for_settings(
            "file_transfer-test:off".to_owned(),
            None,
            PoolBounds {
                enabled: false,
                ..nvs_config::file_transfer::POOL_DEFAULTS
            },
        );
        let opened = Cell::new(0);
        request(&off, sftp(address, &opened), names);
        request(&off, sftp(address, &opened), names);
        assert_eq!(opened.get(), 2);
        thread.join().expect("the server").expect("two connections");
    }

    /// A kept FTP connection sends `TYPE I` again before the next request uses it, and the
    /// server sees one sign-in.
    // covers: Core\FileTransfer::open
    #[test]
    fn a_kept_ftp_connection_is_reset_with_type_i() {
        let (server, state, thread, _dir) = ftp_tests::started(ftp_tests::Fake::default(), None);
        let generation = Arc::new(Snapshot::default());
        let pool = pooled(&generation);
        let opened = Cell::new(0);
        for _ in 0..2 {
            let server = server.clone();
            let opened = &opened;
            request(
                &pool,
                move |_ctx: &mut Ctx| {
                    opened.set(opened.get() + 1);
                    let transport: Box<dyn Transport> = Box::new(Ftp::over(server, MEMBER)?);
                    Ok(transport)
                },
                names,
            );
        }
        drain(&pool);
        thread.join().expect("the server");
        assert_eq!(opened.get(), 1);
        let heard = ftp_tests::locked(&state).heard.clone();
        let count = |line: &str| heard.iter().filter(|heard| heard.as_str() == line).count();
        assert_eq!(count("TYPE I"), 2, "{heard:?}");
        assert_eq!(
            heard.iter().filter(|line| line.starts_with("USER")).count(),
            1,
            "{heard:?}"
        );
    }

    /// `[file_transfer.partner]` over `protocol` on the silent server at `port`, with `keys`
    /// added to the block.
    fn partner(protocol: &str, port: u16, keys: &str) -> String {
        format!(
            "[capabilities.file_transfer]\nconnect = [\"partner\"]\n\n\
             [file_transfer.partner]\nprotocol = \"{protocol}\"\nhost = \"127.0.0.1\"\n\
             port = {port}\nuser = \"app\"\npassword = \"pw\"\n{keys}"
        )
    }

    fn open_partner(ctx: &mut Ctx) -> String {
        crate::tests::silent::refusal(super::super::open(ctx, "partner"))
    }

    /// A block's written `max` and `acquire` are the ones an `open` is held to.
    // covers: Core\FileTransfer::open
    #[cfg_attr(miri, ignore = "opens a TCP socket, which Miri does not emulate")]
    #[test]
    fn an_open_past_the_written_max_is_refused_at_the_written_acquire() {
        crate::tests::silent::refused_at_the_max(open_partner, |port| {
            partner(
                "ftp",
                port,
                "timeout = \"30s\"\n\
                 [file_transfer.partner.pool]\nmax = 1\nidle = 1\nacquire = \"50ms\"\n",
            )
        });
    }

    /// A server that sends nothing ends an FTP and an SFTP `open` at the block's written
    /// `timeout`.
    // covers: Core\FileTransfer::open
    #[cfg_attr(miri, ignore = "opens a TCP socket, which Miri does not emulate")]
    #[test]
    fn an_open_of_a_silent_server_ends_at_the_written_timeout() {
        use crate::tests::silent;
        let timeout = format!("timeout = \"{}\"\n", silent::TIMEOUT);
        silent::ends_at_its_timeout(Duration::from_secs(20), open_partner, |port| {
            partner("ftp", port, &timeout)
        });
        // The server never sends its key, so any fingerprint will do.
        let pinned = format!("{timeout}host_key = \"SHA256:{}\"\n", "A".repeat(43));
        silent::ends_at_its_timeout(Duration::from_secs(20), open_partner, |port| {
            partner("sftp", port, &pinned)
        });
    }
}
