//! Getting a connection: `Core\Db::connect`'s configured block,
//! `Core\Db::open`'s sixteen settings, and the two members that need no
//! connection at all.
//!
//! `rule:core-classes/db-capabilities` splits the first two on
//! who wrote the endpoint. A block is the operator's word and is taken as one;
//! arguments are the program's, so `open` re-checks the address they resolve to
//! against the policy in front of it. `inList` and `quoteIdentifier` are here
//! because they are what `Core\Db` can answer before anything is open, and
//! [`mod@super`]'s doc owns what each can honestly promise.

use super::*;

/// `Core\Db::connect`, as its own refusals spell it.
pub(super) const CONNECT: &str = r"Core\Db::connect";

/// `Core\Db::open`, as its own refusals spell it — including the two `rule:core-classes/db-capabilities` gives it and gives `connect` no equivalent of.
pub(super) const OPEN: &str = r"Core\Db::open";

/// `Core\Db\Connection::query`, as its own refusals spell it.
pub(super) const QUERY: &str = r"Core\Db\Connection::query";

/// `Core\Db\Connection::queryAs`, as its own refusals spell it — under
/// `rule:classes/delegation-by-property`'s
/// delegation, a call through a `Core\Db\Transaction` names the connection's
/// member here exactly as [`QUERY`] does.
pub(super) const QUERY_AS: &str = r"Core\Db\Connection::queryAs";

/// `Core\Db\Connection::execute`, as its own refusals spell it. Both halves are
/// passed together to everything on the statement path — the short name for
/// [`connection_of`], which builds `Class::member` itself, and this one for the
/// messages that already hold a class.
pub(super) const EXECUTE: &str = r"Core\Db\Connection::execute";

/// `Core\Db\Connection::executeMany`, as its own refusals spell it. See
/// [`EXECUTE`] for why both spellings travel together.
pub(super) const EXECUTE_MANY: &str = r"Core\Db\Connection::executeMany";

/// `Core\Db\Connection::driver`, as the one refusal it has spells it: the
/// `LogicError` [`crate::db::pool::filed_connection`] raises for a connection
/// `close` has already released. `close` and `isOpen` need no
/// spelling of their own — neither reaches for the connection, so neither has
/// a message that holds a class.
pub(super) const DRIVER_MEMBER: &str = r"Core\Db\Connection::driver";

/// `Core\Db\Connection::serverVersion`, for the same refusal's sentence.
pub(super) const SERVER_VERSION_MEMBER: &str = r"Core\Db\Connection::serverVersion";

/// `runTransaction`'s own name for a refusal, spelled on the connection because
/// that is the class that declares the row — a nested call on a
/// [`TRANSACTION`] reaches the same helper and so names the same member, which
/// is what delegating rather than re-declaring means.
pub(super) const TRANSACTION_MEMBER: &str = r"Core\Db\Connection::runTransaction";

/// `rollBack`'s, which is the one member of that class with a body of its own.
pub(super) const ROLL_BACK: &str = r"Core\Db\Transaction::rollBack";

/// The ABI slot each of `connect`'s two options arrives in — the row's one
/// positional parameter, then the bag flattened in declaration order.
pub(super) const SHARED_ARG: usize = 1;
/// See [`SHARED_ARG`].
pub(super) const TIMEOUT_ARG: usize = 2;

/// The ABI slot each of `runTransaction`'s options arrives in — the receiver, then
/// the row's one positional parameter, then [`TRANSACTION_OPTIONS`] flattened
/// in declaration order.
///
pub(super) const ISOLATION_ARG: usize = 2;
/// See [`ISOLATION_ARG`].
pub(super) const READ_ONLY_ARG: usize = 3;
/// See [`ISOLATION_ARG`].
pub(super) const RETRIES_ARG: usize = 4;

/// The instant the handshake must be done by, or `None` for a call that named
/// no `timeout`.
///
/// # Errors
///
/// A thrown `RuntimeError` for a duration that is zero or negative, on
/// `Core\Http`'s reading: `rule:http-server/no-spelling-for-an-unbounded-wait` has no spelling for an unbounded wait,
/// and a zero one is that spelling said quietly. A [`Fault::fatal`] for a slot
/// that is neither a `Duration` nor `Tag::Null`, which the row's type rules out.
pub(super) fn deadline_of(args: &[Value]) -> Result<Option<std::time::Instant>, Fault> {
    if matches!(args[TIMEOUT_ARG].tag(), Some(Tag::Null)) {
        return Ok(None);
    }
    let nanos = crate::time::nanos_of(args, TIMEOUT_ARG, "timeout")?;
    if nanos <= 0 {
        return Err(Fault::thrown(format!(
            "{CONNECT}: `timeout` must be a positive duration, and this one is {nanos}ns"
        )));
    }
    Ok(Some(
        std::time::Instant::now() + std::time::Duration::from_nanos(nanos.unsigned_abs()),
    ))
}

/// The instant opening a connection must be done by: the `deadline` the call's
/// `timeout` made, or [`connect_limit`] from now for a call that wrote none.
///
/// Only the name lookup and the handshake take it. The wait for a pool slot has
/// `acquire`, and [`note_timeout`] files what the program wrote, so neither
/// reads a limit nobody asked for.
fn opens_by(deadline: Option<std::time::Instant>) -> std::time::Instant {
    deadline.unwrap_or_else(|| std::time::Instant::now() + connect_limit())
}

/// How long an open with no `timeout` may take
/// (`rule:http-server/an-unsafe-or-unbounded-default-is-a-defect`).
#[cfg(not(test))]
const fn connect_limit() -> std::time::Duration {
    nvs_config::defaults::DB_CONNECT_TIMEOUT
}

#[cfg(test)]
thread_local! {
    /// What [`connect_limit`] is on this thread, so a test of a silent server
    /// need not wait for the whole default.
    static CONNECT_LIMIT: std::cell::Cell<std::time::Duration> =
        const { std::cell::Cell::new(nvs_config::defaults::DB_CONNECT_TIMEOUT) };
}

/// The shipped limit, or the one a test put into [`CONNECT_LIMIT`].
#[cfg(test)]
fn connect_limit() -> std::time::Duration {
    CONNECT_LIMIT.get()
}

/// Files on connection `key` the `timeout` its `connect` or `open` named,
/// read back off the `deadline` that call made of it at `asked`.
///
/// A deadline that cancels a statement on this connection waits for it under
/// the same bound — [`super::execute::settle_filed`]. A call that named no
/// `timeout` files nothing.
fn note_timeout(
    ctx: &mut nvs_runtime::Ctx,
    key: u64,
    asked: std::time::Instant,
    deadline: Option<std::time::Instant>,
) {
    if let Some(at) = deadline {
        ctx.note_connection_timeout(key, at.saturating_duration_since(asked));
    }
}

/// Where a block's `host` and `port` are, as one address.
///
/// **Pinned here and asked nothing else**, which is `rule:core-classes/db-capabilities`: the endpoint
/// was written into root-owned configuration by the same authority that granted
/// `db.connect`, so it is pre-approved and is *not* additionally checked against
/// `rule:security/net-address-policy`'s denied
/// ranges — where every database on a container network or a `10/8` estate
/// lives. `Core\Db::open`'s host is program-supplied and stays subject to that
/// policy in full, which is the whole difference between the two members.
///
/// The name is resolved once and the resolved address is what the socket is
/// opened to, so nothing re-resolves between the check and the connection. What
/// the certificate is checked against stays the written host, which is the
/// target's own `host` and not this.
///
/// `default_port` is the driver's, and it is a parameter because 5432 and 3306
/// are different servers: the caller has already decided which handshake goes
/// out, and it is the only one that knows what a block writing no `port` meant.
///
/// The lookup runs on the blocking pool and waits no later than `deadline`.
///
/// # Errors
///
/// A thrown `IOError` for a host that resolves to nothing, or whose lookup is
/// still running at `deadline`.
pub(super) fn address_of(
    host: &str,
    port: Option<u16>,
    default_port: u16,
    name: &str,
    deadline: Option<std::time::Instant>,
) -> Result<SocketAddr, Fault> {
    let port = port.unwrap_or(default_port);
    nvs_runtime::capability::resolve_host(host, CONNECT, deadline)
        .map(|address| SocketAddr::new(address, port))
        .map_err(|_| {
            Fault::thrown_as(
                ThrownClass::Io,
                format!(
                    "{CONNECT}: `[db.{name}]` names the host `{host}`, which resolves to no \
                         address"
                ),
            )
        })
}

/// Writes the server's own sentence for a failed connect to one `Warn` log
/// record, and returns the `IOError` the program catches, which holds none of it.
///
/// `rule:core-classes/db-error` keeps the server's text out of every plain
/// message, and a connect throws `IOError`, which has no `serverMessage`. A
/// handshake binds no value, so the sentence goes to the log, which takes
/// `tainted` text freely (`rule:security/log-is-not-a-sink`). An error no server
/// sent, such as a refused socket, writes no record. **What it spends:** one
/// log record per failed connect, on a path that has already failed.
fn connect_failed(ctx: &mut nvs_runtime::Ctx, said: String, err: &std::io::Error) -> Fault {
    if let Some(server) = nvs_db::ServerError::of(err) {
        let shown = nvs_runtime::server_text(&server.message);
        let line = format!("{said}. The server's message: {shown}");
        let mut record = nvs_render::Record::at(nvs_render::Level::Warn);
        record.envelope.message = Some(nvs_render::Rendered::new(&line));
        ctx.stamp_envelope(&mut record.envelope);
        let _dropped = ctx.write_log_record(&record);
    }
    Fault::thrown_as(ThrownClass::Io, format!("{said}: {err}"))
}

/// [`connect_failed`] for a server reached over TCP at `host` and `port`. A failed TLS connection
/// says what happened and who can fix it (`crate::tls_fix`).
fn dial_failed(
    ctx: &mut nvs_runtime::Ctx,
    said: String,
    err: &std::io::Error,
    (host, port): (&str, u16),
    fix: crate::tls_fix::Settings<'_>,
) -> Fault {
    match crate::tls_fix::advice(err, host, port, fix) {
        Some(advice) => Fault::thrown_as(ThrownClass::Io, format!("{said}: {advice}")),
        None => connect_failed(ctx, said, err),
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Db::connect(string $name, { shared?: bool, timeout?: Duration }): Db\Connection`
    /// — `rule:core-classes/db-connection-is-named`'s named connection, memoized for the request.
    ///
    /// **The grant is asked first**, before the configuration is read at all,
    /// which is `Core\Mail::send`'s ordering and is the same property: a
    /// program with no grant learns nothing about which blocks a deployment
    /// wrote. A name outside the grant and a name with no block behind it are
    /// two different sentences, and only the second is reachable by a program
    /// the operator already trusted with that name.
    ///
    /// **The block is read from the boot snapshot and never through
    /// `Request::get`.** Every other reader of a `[…]` block in this crate goes
    /// through the per-request view, because a directive an operator marked
    /// `Runtime` can be moved by `Core\Config::set`; a credential is not one of
    /// those, and reading one through a table a program can write to would let
    /// a request choose the server its own query is answered by.
    ///
    /// **What it spends:** one connection — a socket, a TLS session and the
    /// statement cache of `rule:core-classes/db-one-api` — per distinct name a
    /// request opens, held by the request and closed with it. A second
    /// `connect("main")` spends nothing at all, which is what the per-request
    /// memoization of `rule:core-classes/db-connection-is-named` is for;
    /// `{ shared: false }` opts out of that and is charged again.
    fn nvs_core_db_connect(ctx, args: [3]) {
        // Unreachable from source: parameter 0 is a `string` in `CLASS` above,
        // so a non-text argument is refused at `E0401` first — the same
        // judgement `quoteIdentifier`'s guard states. Borrowed, because no
        // limit counts a copy and a program's name has any length.
        let name = args[0].as_text().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Db::connect expected a `string` name, got tag {}",
                args[0].tag_byte()
            ))
        })?;
        // Unreachable from source for the same reason: the option is declared
        // `bool` and defaults to one, so the slot is never anything else.
        let shared = args[SHARED_ARG].as_bool().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Db::connect expected a `bool` for `shared`, got tag {}",
                args[SHARED_ARG].tag_byte()
            ))
        })?;
        let asked = std::time::Instant::now();
        let deadline = deadline_of(args)?;

        nvs_runtime::capability::require(
            ctx,
            nvs_config::Cap::DbConnect,
            nvs_config::capability::Scope::Name(name),
            CONNECT,
        )?;

        let key = open_named(ctx, name, shared, deadline, CONNECT)?;
        note_timeout(ctx, key, asked, deadline);
        let block = Value::text(name);
        Ok(crate::instance::build(&CONNECTION, [Value::uint(key), block]))
    }
}

/// Opens `[db.<name>]` for this request and files it, answering the key it is filed
/// under — `Core\Db::connect`'s body from the memo down, and every `rule:security/db-pool-reset-is-a-boundary`
/// decision with it.
///
/// **Separate from the member because it has a second caller, and that caller is a
/// property rather than a convenience.** [`crate::queue`]'s `push` has to run on the
/// connection this request already holds under this name, because `rule:concurrency/enqueue-commits-with-your-write`'s
/// transactional enqueue *is* "the same connection". A second implementation would be
/// a second pool key, a second memo and a second reset — three places for the pool's
/// bounds to drift apart, and one silent way to lose the pre-approval
/// `rule:core-classes/db-capabilities` gives an operator-written endpoint.
///
/// **The capability check is deliberately not in here.** `connect` asks `db.connect`
/// about a name the *program* wrote, which is what stops a request choosing its own
/// database; a queue's name comes out of root-owned configuration and no program can
/// influence it. Moving the check in would demand a grant for a name nobody chose —
/// [`crate::queue`]'s module doc is where that reading lives.
///
/// `named` is the member a refusal is worded for, so one failure reads as
/// `Core\Db::connect` or as `Core\Queue::push` depending on who asked.
///
/// # Errors
///
/// A thrown `RuntimeError` for a name no `[db.<name>]` block covers, or a block that
/// cannot be read as a connection. An `IOError` for a host that does not resolve,
/// for a connection, TLS handshake or login that failed, and for a pool whose
/// `acquire` bound expired with no slot free — [`crate::db::pool::wait_for_slot`]
/// owns that last one's class, and `rule:core-classes/db-error`'s `Db\DbError` is for a
/// refusal the *server* made, which a ceiling on this core is not.
pub(crate) fn open_named(
    ctx: &mut nvs_runtime::Ctx,
    name: &str,
    shared: bool,
    deadline: Option<std::time::Instant>,
    named: &str,
) -> Result<u64, Fault> {
    let held = if shared {
        ctx.memoized_connection(name)
    } else {
        None
    };
    if let Some(key) = held {
        return Ok(key);
    }
    // The pool's `max` bounds no block with `pool = false`, so the share is asked here too.
    ctx.room_for_handle(named)?;

    // The snapshot is cloned rather than borrowed because the block, the
    // target that borrows it and the `ctx` that files the connection are
    // all live at once. It is an `Arc` and a boot generation is shared by
    // every request on the core, so the clone is one refcount.
    let snapshot = ctx
        .config()
        .map(|config| std::sync::Arc::clone(config.snapshot()))
        .ok_or_else(|| {
            Fault::thrown(format!(
                "{named}: this program is running with no configuration at all, so there is \
                     no `[db.{name}]` block to open",
                name = nvs_runtime::quoted(name)
            ))
        })?;
    let block = snapshot.config.db.get(name).ok_or_else(|| {
        Fault::thrown(format!(
            "{named}: nothing sets `[db.{name}]` up, so the name resolves to a block an \
             operator has not written yet",
            name = nvs_runtime::quoted(name)
        ))
    })?;
    // `rule:security/db-pool-reset-is-a-boundary`'s ticket, through the reader that applies the unscoped
    // `pool = false` before it reads this block's own table. The bounds were
    // validated at boot by `nvs_config::db::validate`, so the refusal below
    // cannot fire; if it ever did, `OFF` is the answer that closes this
    // connection with the request rather than pooling it under bounds nobody
    // could resolve.
    let bounds = nvs_config::db::bounds_for(
        &snapshot.config,
        Some(name),
        &std::collections::BTreeMap::new(),
    )
    .unwrap_or(nvs_config::db::PoolBounds::OFF);
    let ticket = nvs_runtime::pool::Ticket::for_block(&snapshot, name, bounds);
    // The pool's `max` ceiling, taken before the handshake so that `max` bounds every
    // connection this core has live under the key and not only the ones the
    // pool itself supplied. The slot goes back when the request ends and on
    // every failure path between here and there — `Lease`'s own `Drop` is
    // what makes that true, so no path below has to remember it.
    //
    // The clone is the price of asking without queueing first: a slot is
    // there on all but the busiest request, and paying one short `String`
    // for the case that has to wait beats a queue registration — a boxed
    // wake and a `Vec` push — on every `connect` that never waits at all.
    let max = ticket.bounds.max;
    let full = |waited: &str| {
        Fault::thrown_as(
            ThrownClass::Io,
            format!(
                "{CONNECT}: `[db.{name}]` already holds its `max` of {max} connections on this \
                 core, and {waited} — raise `[db.{name}.pool] max`, or hold fewer connections \
                 open at once"
            ),
        )
    };
    let lease = match nvs_runtime::pool::admit(ticket.clone()) {
        Some(lease) => lease,
        None => wait_for_slot(ctx, ticket, &full, deadline)?,
    };

    // The acquire `rule:security/db-pool-reset-is-a-boundary` describes: this
    // core's pool first, and what comes out of it is reset before this
    // request may use it. `warm_connection` is where a
    // failed reset destroys the connection, and `None` from it is
    // indistinguishable here from an empty pool — either way the fall-back
    // is the handshake below, which is what a request did before there was
    // a pool at all.
    let pooled = bounds.enabled.then(|| warm_connection(&lease)).flatten();
    // One wording for both handshakes: which driver could not reach its server
    // is the block's business, and what a program can do about either is the
    // same thing. The server's own sentence goes to the log alone.
    let dotted = format!("db.{name}");
    let host = block.host.as_deref().unwrap_or_default();
    let opening = |ctx: &mut nvs_runtime::Ctx,
                   at: &dyn std::fmt::Display,
                   port: u16,
                   err: &std::io::Error| {
        dial_failed(
            ctx,
            format!("{named}: `[db.{name}]` at {at} did not open"),
            err,
            (host, port),
            crate::tls_fix::Settings::Block {
                block: &dotted,
                address: "host",
                mode: None,
            },
        )
    };
    // `rule:config/unix-scheme-in-a-url-and-a-bare-path-in-a-host`'s overload,
    // admitted here and nowhere else: a `host` beginning with a path separator
    // is a socket, asked of `nvs_db::is_socket_host` so the predicate has one
    // home. `rule:config/a-unix-socket-is-admitted-only-where-an-operator-wrote-it`
    // is why the settings path further down takes a pinned address and never a
    // path — this is the door an operator's own configuration comes through.
    // `socket` is the driver's own spelling of a path — MySQL's file as written,
    // PostgreSQL's `<directory>/.s.PGSQL.<port>` — because
    // `rule:core-classes/db-unix-socket-path` is one piece of protocol trivia
    // per driver and each keeps its own. The port an arm passes is the one it
    // would have dialled.
    //
    // The name lookup runs on the blocking pool, where the scheduler's park
    // funnel cannot end it, so it takes the request's wall deadline too. A
    // handshake parks on the core and takes `opening_by` alone.
    let opening_by = Some(opens_by(deadline));
    let lookup_by = ctx.off_core_by(opening_by);
    let endpoint_of =
        |host: &str,
         port: Option<u16>,
         default_port: u16,
         socket: fn(&str, u16) -> std::io::Result<nvs_db::Endpoint>| {
            if nvs_db::is_socket_host(host) {
                return socket(host, port.unwrap_or(default_port)).map_err(|why| {
                    Fault::thrown_as(
                        ThrownClass::Io,
                        format!(
                            "{named}: `[db.{name}]` names a socket that cannot be opened: {why}"
                        ),
                    )
                });
            }
            address_of(host, port, default_port, name, lookup_by).map(nvs_db::Endpoint::Tcp)
        };
    let written = block.driver.as_deref().unwrap_or("");
    let driver = nvs_db::Driver::from_config_name(written);
    let opened = match pooled {
        Some(warm) => warm,
        // `rule:core-classes/db-connection-is-named`'s `driver` decides which handshake goes out, and it is
        // read here rather than inside a driver: the openers share nothing but
        // this shape — their own target, their own default port, their own
        // `Connection` variant — and one resolver answering for all of them is
        // the trait `rule:core-classes/db-drivers-are-an-enum` declines to write.
        //
        // Every other spelling goes to PostgreSQL, including the block that
        // writes no `driver` at all and the one whose `driver` no backend
        // answers to: `PgTarget::resolve` is where each of those refusals is
        // worded, and it names what was written rather than what it wanted.
        None => match driver {
            // The one arm with nothing to resolve.
            // `rule:core-classes/db-capabilities` puts a block's `path`
            // under `db.connect` for the same reason it pre-approves a block's
            // host — the operator who granted the name wrote the path — so
            // this reaches the opener with the other four's two resolution
            // steps absent rather than skipped, and `opening` above goes unused
            // here because there is no address to name in a refusal.
            Some(nvs_db::Driver::Sqlite) => {
                let mut target = nvs_db::SqliteTarget::resolve(block).map_err(|refused| {
                    Fault::thrown(format!("{named}: {}", refused.refusal(name)))
                })?;
                // The retry of the switch to WAL runs on the blocking pool too.
                target.deadline = ctx.off_core_by(deadline);
                let conn = nvs_db::sqlite::open(&target).map_err(|err| {
                    connect_failed(
                        ctx,
                        format!(
                            "{named}: `[db.{name}]` at `{}` did not open",
                            target.path.display()
                        ),
                        &err,
                    )
                })?;
                nvs_db::Connection::Sqlite(conn)
            }
            Some(nvs_db::Driver::MySql) => {
                let target = nvs_db::MySqlTarget::resolve(block).map_err(|refused| {
                    Fault::thrown(format!("{named}: {}", refused.refusal(name)))
                })?;
                let endpoint = endpoint_of(
                    target.host,
                    block.port,
                    nvs_db::mysql::DEFAULT_PORT,
                    nvs_db::mysql::socket_endpoint,
                )?;
                let port = block.port.unwrap_or(nvs_db::mysql::DEFAULT_PORT);
                let conn = nvs_db::MySqlConn::connect(endpoint.clone(), &target, opening_by)
                    .map_err(|err| opening(ctx, &endpoint, port, &err))?;
                nvs_db::Connection::MySql(conn)
            }
            Some(nvs_db::Driver::MariaDb) => {
                let target = nvs_db::MariaTarget::resolve(block).map_err(|refused| {
                    Fault::thrown(format!("{named}: {}", refused.refusal(name)))
                })?;
                // `nvs_db::mysql::socket_endpoint` on a MariaDB block, because
                // the spelling is the thing being shared and it is MySQL's: a
                // MariaDB socket file is named by whoever configured the
                // server, so `rule:core-classes/db-unix-socket-path` opens the
                // path as written here too, and a second identical function
                // under this driver's name would be a copy to keep in step.
                let endpoint = endpoint_of(
                    target.host,
                    block.port,
                    nvs_db::maria::DEFAULT_PORT,
                    nvs_db::mysql::socket_endpoint,
                )?;
                let port = block.port.unwrap_or(nvs_db::maria::DEFAULT_PORT);
                let conn = nvs_db::MariaConn::connect(endpoint.clone(), &target, opening_by)
                    .map_err(|err| opening(ctx, &endpoint, port, &err))?;
                nvs_db::Connection::MariaDb(conn)
            }
            Some(nvs_db::Driver::SqlServer) => {
                let target = nvs_db::TdsTarget::resolve(block).map_err(|refused| {
                    Fault::thrown(format!("{named}: {}", refused.refusal(name)))
                })?;
                let address = address_of(
                    target.host,
                    block.port,
                    nvs_db::tds::DEFAULT_PORT,
                    name,
                    lookup_by,
                )?;
                let conn = nvs_db::TdsConn::connect(address, &target, opening_by)
                    .map_err(|err| opening(ctx, &address, address.port(), &err))?;
                nvs_db::Connection::SqlServer(conn)
            }
            _ => {
                let target = nvs_db::PgTarget::resolve(block).map_err(|refused| {
                    Fault::thrown(format!("{named}: {}", refused.refusal(name)))
                })?;
                let endpoint = endpoint_of(
                    target.host,
                    block.port,
                    nvs_db::pg::DEFAULT_PORT,
                    nvs_db::pg::socket_endpoint,
                )?;
                let port = block.port.unwrap_or(nvs_db::pg::DEFAULT_PORT);
                let conn = nvs_db::PgConn::connect(endpoint.clone(), &target, opening_by)
                    .map_err(|err| opening(ctx, &endpoint, port, &err))?;
                nvs_db::Connection::Postgres(conn)
            }
        },
    };
    // The lease is filed even for `{ shared: false }`, whose `None` memo is
    // the slot beside it: that option bypasses memoization *within* the
    // request and never pooling across requests —
    // `rule:core-classes/db-connection-is-named` says so in as many words.
    let key = ctx.hold_open_connection(
        shared.then(|| name.to_owned()),
        Some(lease),
        Box::new(opened),
    );
    Ok(key)
}

/// `rule:core-api/shape-flattens-at-the-abi`'s merged field list of [`SETTINGS`], as ABI slots: the server
/// arm's fourteen fields in order, then the SQLite arm's `path` — `driver`,
/// `timeZone` and `timeout` are already spoken for — then the trailing bag's
/// `shared`. Sixteen, which is what `nvs_core_db_open` declares.
///
/// A slot belonging to an arm the caller did not write arrives as `Tag::Null`,
/// which is why the reads below check the driver first and then look only at
/// the slots that arm declares.
pub(super) const DRIVER_ARG: usize = 0;
/// See [`DRIVER_ARG`].
pub(super) const HOST_ARG: usize = 1;
/// See [`DRIVER_ARG`].
pub(super) const PORT_ARG: usize = 2;
/// See [`DRIVER_ARG`].
pub(super) const DATABASE_ARG: usize = 3;
/// See [`DRIVER_ARG`].
pub(super) const USER_ARG: usize = 4;
/// See [`DRIVER_ARG`].
pub(super) const PASSWORD_ARG: usize = 5;
/// The first of the five TLS keys, `tlsCa`. The other four follow it in
/// `Core\Http\Client`'s order, which [`crate::http::Relaxing`] reads.
pub(super) const TLS_CA_ARG: usize = 6;
/// See [`DRIVER_ARG`].
pub(super) const TIME_ZONE_ARG: usize = 11;
/// See [`DRIVER_ARG`].
pub(super) const OPEN_TIMEOUT_ARG: usize = 12;
/// See [`DRIVER_ARG`].
pub(super) const STATEMENT_CACHE_ARG: usize = 13;
/// See [`DRIVER_ARG`].
pub(super) const PATH_ARG: usize = 14;
/// See [`DRIVER_ARG`].
pub(super) const OPEN_SHARED_ARG: usize = 15;

/// The backend a `driver` slot names.
///
/// # Errors
///
/// A [`Fault::fatal`] for a slot that is not one of [`DRIVER`]'s ordinals,
/// which the shape's own type rules out — [`isolation_of`] states the same
/// judgement at length.
pub(super) fn settings_driver(value: &Value) -> Result<nvs_db::Driver, Fault> {
    match value.as_int() {
        Some(0) => Ok(nvs_db::Driver::MySql),
        Some(1) => Ok(nvs_db::Driver::MariaDb),
        Some(2) => Ok(nvs_db::Driver::Postgres),
        Some(3) => Ok(nvs_db::Driver::Sqlite),
        Some(4) => Ok(nvs_db::Driver::SqlServer),
        _ => Err(Fault::fatal(format!(
            "{OPEN} expected a `{DRIVER_NAME}` case for `driver`, got tag {}",
            value.tag_byte()
        ))),
    }
}

/// A `uint` slot as its number, or `None` for the [`Const::Null`] an omitting
/// call site passed.
///
/// # Errors
///
/// A [`Fault::fatal`] for a slot that is neither, which the shape's own type
/// rules out.
pub(super) fn settings_uint(value: &Value, key: &str) -> Result<Option<u64>, Fault> {
    if matches!(value.tag(), Some(Tag::Null)) {
        return Ok(None);
    }
    value.as_uint().map(Some).ok_or_else(|| {
        Fault::fatal(format!(
            "{OPEN} expected a `uint` for `{key}`, got tag {}",
            value.tag_byte()
        ))
    })
}

/// A text slot the *written arm* requires.
///
/// **Thrown and not [`Fault::fatal`], which the two members either side of it
/// would be.** `E0402` refuses a settings object that omits a key the merged list
/// requires, and the merged list can only require a key **every** arm does:
/// `driver` is one, `host` is not, because the SQLite arm does not declare it.
/// So a `host` that reaches here as a `Tag::Null` is a program error and a
/// catchable one, rather than an impossible state worth a `FATAL`.
///
/// # Errors
///
/// A thrown `RuntimeError` naming the key the written `driver` needed.
pub(super) fn settings_text<'a>(args: &'a [Value], at: usize, key: &str) -> Result<&'a str, Fault> {
    args[at].as_text().ok_or_else(|| {
        Fault::thrown(format!(
            "{OPEN}: this `driver` needs a `{key}`, and the settings do not give one"
        ))
    })
}

/// The most bytes of a `user`, a `database` or a `password` in a settings object. A login token
/// of a cloud provider is the longest one in practice.
const CREDENTIAL_BYTES: usize = 16 << 10;

/// [`settings_text`] for a `user`, a `database` or a `password`, with at most
/// [`CREDENTIAL_BYTES`]. The block, the target and each driver's login packet copy the text, and
/// none of them asks the memory limit.
///
/// # Errors
///
/// [`settings_text`]'s, and a thrown `RuntimeError` for a longer text, which it does not quote.
fn credential<'a>(args: &'a [Value], at: usize, key: &str) -> Result<&'a str, Fault> {
    let text = settings_text(args, at, key)?;
    if text.len() > CREDENTIAL_BYTES {
        return Err(Fault::thrown(format!(
            "{OPEN}: the `{key}` has {} bytes, and it may have at most {CREDENTIAL_BYTES}",
            text.len()
        )));
    }
    Ok(text)
}

/// The memo key one settings object opens under — `rule:core-classes/db-connection-is-named`'s "a hash of
/// every settings field", where `connect`'s key is the name an operator wrote.
///
/// **It cannot collide with a `connect` key**, which is the one property this
/// spelling has to have: both members file into the same per-request table, and
/// a `[db.<name>]` block's name is a configuration key and so can never begin
/// with a NUL byte. Two calls whose fields all agree share a connection, which
/// is what that rule promises, and two that differ anywhere — including in the
/// password — do not.
///
/// **It is the pool key of `rule:security/db-pool-reset-is-a-boundary` as well
/// as the memo**, which decides what it hashes:
/// every field that says what the connection *is* once it is open. The endpoint
/// and the credentials are the obvious ones; the declared zone and the
/// statement cache's size are the two that are only obvious from the pool's
/// side, because a drawn connection carries both from the request that opened
/// it — the pool's reset restores the zone rather than re-reading it, as a startup
/// parameter on PostgreSQL and as `set_session_time_zone` on MySQL — and a
/// second request that declared a different one would silently be answered in
/// the first one's. **The TLS policy is hashed too**, so a connection opened
/// under a relaxation never serves a request that verifies
/// (`rule:security/tls-trust-is-relaxed-only-under-a-host-grant`). `timeout` is
/// deliberately not among them: it bounds the act of opening rather than the
/// connection it produces, so hashing it would only split a pool two requests
/// could have shared.
///
/// Costs one hash of the policy per open, which for a verifying one is a few
/// empty fields.
pub(super) fn settings_key(
    fields: &[&str],
    port: Option<u64>,
    zone: i32,
    statement_cache: Option<u64>,
    tls: nvs_host::tls::PolicyView<'_>,
) -> String {
    use std::hash::{Hash as _, Hasher as _};

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for field in fields {
        field.hash(&mut hasher);
    }
    port.hash(&mut hasher);
    zone.hash(&mut hasher);
    statement_cache.hash(&mut hasher);
    tls.hash(&mut hasher);
    format!("\u{0}open:{:016x}", hasher.finish())
}

/// The [`settings_key`] a `[db.<name>]` block's own fields hash to, or `None`
/// for a block whose `driver` or `time_zone` is not a value any connection could
/// be opened with.
///
/// **This is how an `open` finds the block whose bounds are its own**, which is
/// `rule:security/db-pool-reset-is-a-boundary`'s answer for a member that names no block. `connect` is keyed
/// on the name an operator wrote and reads that block's `[db.<name>.pool]`
/// directly; a settings object names nothing, so the only honest question is
/// whether the settings it wrote *are* a block's — and the memo key already
/// answers it, since `open`'s memo hashes exactly the fields that say what the connection
/// is. Building the key from the block rather than comparing its fields one at a
/// time is the point: a second spelling of "the same connection" is how the pool
/// and the memo would come to disagree, and a program that opens a block's
/// endpoint by hand shares that block's pool for the same reason it shares its
/// connection.
///
/// A field the block leaves unwritten hashes as the empty string, which is what
/// a settings object writing nothing for it hashes too — [`settings_text`]
/// makes every one of the four a `&str`. `port` is the one that cannot be
/// defaulted into agreement: an object writing `5432` and a block leaving the
/// server's default implicit are two keys and so two pools. That is the hash's
/// own rule rather than this function's, and what an operator loses by it is
/// the block's pool bounds on that second pool, never a connection. The same
/// holds for a block's `tls_ca_file`, which a settings object cannot write: its
/// policy names a bundle, so no `open` hashes to it.
pub(super) fn block_settings_key(block: &nvs_config::tree::Database) -> Option<String> {
    let driver = nvs_db::Driver::from_config_name(block.driver.as_deref()?)?;
    let zone = nvs_db::sql::time_zone_for(block)?;
    let statement_cache = block.statement_cache.map(u64::from);
    if driver == nvs_db::Driver::Sqlite {
        let path = block.path.as_deref()?;
        return Some(settings_key(
            &[path, "", "", "", driver.matrix_name()],
            None,
            zone,
            statement_cache,
            nvs_host::tls::PolicyView::default(),
        ));
    }
    Some(settings_key(
        &[
            block.host.as_deref().unwrap_or_default(),
            block.user.as_deref().unwrap_or_default(),
            block.database.as_deref().unwrap_or_default(),
            block.password.as_deref().unwrap_or_default(),
            driver.matrix_name(),
        ],
        block.port.map(u64::from),
        zone,
        statement_cache,
        nvs_db::sql::tls_view_for(block),
    ))
}

nvs_runtime::nvs_helper! {
    /// `Core\Db::open(Db\Settings $settings, { shared?: bool }): Db\Connection`
    /// — `rule:core-classes/db-connection-is-named`'s connection the *program* describes.
    ///
    /// **The whole difference from `connect` is which authority wrote the
    /// endpoint**, and `rule:core-classes/db-capabilities` turns that into two
    /// checks this body makes and that
    /// one does not. `db.open` is asked about the host rather than a block
    /// name, because a host is what a settings object chooses; and the
    /// address it resolves to is then put through
    /// `rule:security/net-address-policy`'s
    /// denied ranges in full, which is the check a `connect`-named endpoint is
    /// deliberately exempt from — [`address_of`]'s doc owns that asymmetry from
    /// the other side.
    ///
    /// **The settings become a `[db.<name>]` block and are resolved as one.**
    /// The two drivers' resolvers already own every refusal a set of fields can
    /// earn — a field belonging to another driver, a blank password, a zone
    /// that is not an offset — and re-deciding any of it here would be a second
    /// answer to a question `rule:core-classes/db-connection-is-named` has one of. What this body decides is
    /// only what the config path has no equivalent of: the two checks above,
    /// the grant each TLS key needs, which a block's keys were judged against
    /// at boot, and `tlsCa`, which no block has.
    ///
    /// **What it spends:** one connection per distinct set of settings a
    /// request opens, and the per-core pool keeps up to `idle` of them per key on this
    /// core between the requests that use them. A settings object names no
    /// block, so what sizes that is
    /// [`crate::db::pool::settings_bounds`]: the `[db.<name>.pool]` table of the
    /// block these very settings describe, if a deployment wrote one, and
    /// `PoolBounds::DEFAULT` otherwise — the same bounds a block that writes no
    /// `pool` key takes, which is what `rule:http-server/an-unsafe-or-unbounded-default-is-a-defect`'s *finite with nothing
    /// configured* already means one layer down, and the only other candidate
    /// (`OFF`) would decline to pool `open` at all, which
    /// `rule:security/db-pool-reset-is-a-boundary` rules out by giving any
    /// settings that match no block the defaults. The consequence an operator has to be told
    /// rather than discover: the ceiling on the database is `cores × max` *per
    /// distinct settings hash*, and an object that differs from the block in any
    /// hashed field — a written `port` where the block left the server's default
    /// implicit — is a second key and so a second pool of that size.
    ///
    /// Argument 0 is the prepared word: the capabilities of the call's
    /// namespace, which only the SQLite arm reads. Every `_ARG` position counts
    /// from the argument after it.
    fn nvs_core_db_open(ctx, args: [17]) {
        let may_write =
            crate::cap::word_lists(args[0].as_int().unwrap_or(0), nvs_config::Cap::FsWrite);
        let args = &args[1..];
        let driver = settings_driver(&args[DRIVER_ARG])?;
        // The SQLite arm, whole and taken here: its `path` is the field that
        // says the caller wrote it, and everything below this block is about an
        // address the union's other arms have and this one does not. The pool is the
        // same four calls on both paths and is written twice rather than
        // extracted, because what feeds them — the key's fields, the
        // capabilities asked, whether a name is resolved at all — is disjoint
        // between the arms and a shared helper would take every one of them as
        // a parameter.
        if driver == nvs_db::Driver::Sqlite {
            return sqlite_settings(ctx, args, driver, may_write);
        }

        let host = settings_text(args, HOST_ARG, "host")?;
        let user = credential(args, USER_ARG, "user")?;
        let database = credential(args, DATABASE_ARG, "database")?;
        let password = credential(args, PASSWORD_ARG, "password")?;
        let port = settings_uint(&args[PORT_ARG], "port")?;
        let statement_cache = settings_uint(&args[STATEMENT_CACHE_ARG], "statementCache")?;
        let shared = args[OPEN_SHARED_ARG].as_bool().ok_or_else(|| {
            Fault::fatal(format!(
                "{OPEN} expected a `bool` for `shared`, got tag {}",
                args[OPEN_SHARED_ARG].tag_byte()
            ))
        })?;

        // The `db.open` grant of `rule:core-classes/db-capabilities`, asked
        // before anything is resolved or opened: a host outside it is refused
        // whether or not it exists.
        nvs_runtime::capability::require(
            ctx,
            nvs_config::Cap::DbOpen,
            nvs_config::capability::Scope::Host(host),
            OPEN,
        )?;
        // Each TLS key against its `[capabilities.tls]` grant for this host,
        // by `Core\Http\Client`'s own table, before the name is resolved.
        let tls_slots = crate::http::Relaxing::at(TLS_CA_ARG);
        crate::http::judge_trust_at(ctx, args, host, OPEN, tls_slots)?;
        let tls = crate::http::trusted_policy(args, OPEN, tls_slots)?;
        let own_ca = tls.anchors.is_some();
        // And that rule's other half — `rule:http-server/allow-url-pins-the-address`'s table, which is what a
        // program-supplied address is subject to and an operator-written one is
        // not. The name is resolved once, here, and the socket below opens to
        // exactly the address that was checked. `timeout` covers that lookup, and
        // so does the default of a call that wrote none.
        let asked = std::time::Instant::now();
        let deadline = open_deadline(args)?;
        let pinned =
            nvs_runtime::capability::pinned_address(ctx, host, OPEN, Some(opens_by(deadline)))?;

        // The declared zone of `rule:core-classes/db-column-types`, resolved here
        // rather than beside the target that carries it because it is one of the
        // fields the key below hashes: a pooled connection is in the zone the
        // request that opened it declared, and the pool's reset restores that
        // zone rather than re-reading it. It is
        // set on the resolved target rather than written into the block, because
        // the block's field is an offset *spelling* and this arrives as a
        // `Core\Time\Zone`: rendering it to text for the resolver to parse back
        // would be two conversions and one more place for the two to disagree.
        let zone = if matches!(args[TIME_ZONE_ARG].tag(), Some(Tag::Null)) {
            0
        } else {
            crate::time::zone_offset_now(args, TIME_ZONE_ARG, "open")?
        };
        let memo = settings_key(
            &[host, user, database, password, driver.matrix_name()],
            port,
            zone,
            statement_cache,
            tls.view(),
        );
        if shared && let Some(key) = ctx.memoized_connection(&memo) {
            return Ok(crate::instance::build(
                &CONNECTION,
                [Value::uint(key), Value::text(host)],
            ));
        }

        ctx.room_for_handle(OPEN)?;
        // The pool's ticket, under the key the memo hashes rather than the block name
        // `connect` keys on — `Ticket::for_settings` owns why only one of the
        // two is scoped to a configuration generation, and
        // `crate::db::pool::settings_bounds` owns which block's table these
        // bounds came out of, if any did.
        // The address checked above is part of the key, so a pooled connection
        // leads to exactly that address.
        let ticket = nvs_runtime::pool::Ticket::for_settings(
            memo.clone(),
            Some(pinned),
            crate::db::pool::settings_bounds(ctx, &memo),
        );
        let max = ticket.bounds.max;
        let full = |waited: &str| {
            Fault::thrown_as(
                ThrownClass::Io,
                format!(
                    "{OPEN}: these settings already hold their `max` of {max} connections to \
                     {host} on this core, and {waited}. The limit for a settings object is the \
                     `[db.<name>.pool]` of the block for the same endpoint, or the default if \
                     there is no such block. Open fewer connections at once."
                ),
            )
        };
        let lease = match nvs_runtime::pool::admit(ticket.clone()) {
            Some(lease) => lease,
            None => wait_for_slot(ctx, ticket, &full, deadline)?,
        };
        // The pool's acquire, and `{ shared: false }` reaches it too: that
        // option bypasses the memo above and never the pool, which
        // `rule:core-classes/db-connection-is-named` says in as many words. `warm_connection` is where a failed reset destroys the
        // connection, so a `None` here is indistinguishable from an empty pool
        // and falls through to the handshake either way.
        let pooled = lease
            .bounds()
            .enabled
            .then(|| warm_connection(&lease))
            .flatten();
        let opened = match pooled {
            Some(warm) => warm,
            // The block the two resolvers read, built only on the path that
            // needs it. Every field is one the settings object wrote, so what
            // comes back out is the same target a `[db.<name>]` block of the
            // same content would resolve to — including its refusals, which is
            // the point of going through them.
            None => {
                let block = nvs_config::tree::Database {
                    driver: Some(driver.matrix_name().to_owned()),
                    host: Some(host.to_owned()),
                    port: port.and_then(|written| u16::try_from(written).ok()),
                    user: Some(user.to_owned()),
                    password: Some(password.to_owned()),
                    database: Some(database.to_owned()),
                    statement_cache: statement_cache.and_then(|held| u32::try_from(held).ok()),
                    ..nvs_config::tree::Database::default()
                };
                let refused = |refusal: nvs_db::BlockError<'_>| {
                    Fault::thrown(format!("{OPEN}: {}", refusal.refusal("<settings>")))
                };
                let opening = |ctx: &mut nvs_runtime::Ctx, address: SocketAddr, err: &std::io::Error| {
                    dial_failed(
                        ctx,
                        format!("{OPEN}: {address} did not open"),
                        err,
                        (host, address.port()),
                        crate::tls_fix::Settings::Program {
                            own_ca,
                            identity: false,
                        },
                    )
                };
                // Read after the wait for a slot, which has a limit of its own.
                let opening_by = Some(opens_by(deadline));
                match driver {
                    nvs_db::Driver::MySql => {
                        let mut target = nvs_db::MySqlTarget::resolve(&block).map_err(refused)?;
                        target.time_zone = zone;
                        target.tls = tls;
                        let address =
                            SocketAddr::new(pinned, port_of(port, nvs_db::mysql::DEFAULT_PORT));
                        let conn = nvs_db::MySqlConn::connect(address, &target, opening_by)
                            .map_err(|err| opening(ctx, address, &err))?;
                        nvs_db::Connection::MySql(conn)
                    }
                    nvs_db::Driver::MariaDb => {
                        let mut target = nvs_db::MariaTarget::resolve(&block).map_err(refused)?;
                        target.time_zone = zone;
                        target.tls = tls;
                        let address =
                            SocketAddr::new(pinned, port_of(port, nvs_db::maria::DEFAULT_PORT));
                        let conn = nvs_db::MariaConn::connect(address, &target, opening_by)
                            .map_err(|err| opening(ctx, address, &err))?;
                        nvs_db::Connection::MariaDb(conn)
                    }
                    nvs_db::Driver::Postgres => {
                        let mut target = nvs_db::PgTarget::resolve(&block).map_err(refused)?;
                        target.time_zone = zone;
                        target.tls = tls;
                        let address =
                            SocketAddr::new(pinned, port_of(port, nvs_db::pg::DEFAULT_PORT));
                        let conn = nvs_db::PgConn::connect(address, &target, opening_by)
                            .map_err(|err| opening(ctx, address, &err))?;
                        nvs_db::Connection::Postgres(conn)
                    }
                    nvs_db::Driver::SqlServer => {
                        let mut target = nvs_db::TdsTarget::resolve(&block).map_err(refused)?;
                        target.time_zone = zone;
                        target.tls = tls;
                        let address =
                            SocketAddr::new(pinned, port_of(port, nvs_db::tds::DEFAULT_PORT));
                        let conn = nvs_db::TdsConn::connect(address, &target, opening_by)
                            .map_err(|err| opening(ctx, address, &err))?;
                        nvs_db::Connection::SqlServer(conn)
                    }
                    // SQLite is the only driver left, and it never arrives: its
                    // arm is taken above at its own field, before a host is
                    // resolved at all. This arm is what keeps the match total,
                    // and the refusal it words is the honest one for a backend
                    // added later whose opener has not landed with it.
                    other => {
                        return Err(Fault::thrown(format!(
                            "{OPEN}: `{}` is a driver this build has no connection path for yet, \
                             so the settings naming it cannot be opened",
                            other.display_name()
                        )));
                    }
                }
            }
        };
        let key =
            ctx.hold_open_connection(shared.then_some(memo), Some(lease), Box::new(opened));
        note_timeout(ctx, key, asked, deadline);
        Ok(crate::instance::build(
            &CONNECTION,
            [Value::uint(key), Value::text(host)],
        ))
    }
}

/// Asks the grants a program-supplied SQLite `path` needs, and gives the resolved
/// path they were checked on and whether it opens read-only: `true` where
/// `fs.read` is granted and `fs.write` is not. `may_write` is whether the
/// calling namespace has `fs.write`, and the operator's grant is asked beside
/// it. A database with no file has no path to resolve.
///
/// # Errors
///
/// The thrown refusal of the first grant that is missing.
fn sqlite_file(
    ctx: &nvs_runtime::Ctx,
    path: &str,
    may_write: bool,
) -> Result<(Option<String>, bool), Fault> {
    if path.is_empty() || path == ":memory:" {
        return Ok((None, false));
    }
    if path.starts_with("file:") {
        // SQLite decodes a URI into a file of its own choosing, so the grant
        // would be asked about one file and SQLite would open another.
        return Err(Fault::thrown(format!(
            "{OPEN}: the `path` `{path}` starts with `file:`, so SQLite would read it as a URI. \
             A program gives the path of the file, without `file:`.",
            path = nvs_runtime::quoted(path)
        )));
    }
    let at = nvs_runtime::capability::resolve_for(
        ctx,
        nvs_config::Cap::FsRead,
        std::path::Path::new(path),
        OPEN,
    )?;
    let read_only = !(may_write
        && nvs_runtime::capability::granted(
            ctx,
            nvs_config::Cap::FsWrite,
            nvs_config::capability::Scope::Path(&at),
        ));
    // SQLite takes its path as text, and a folder a link leads to may have a name that is not.
    let at = at.into_os_string().into_string().map_err(|_| {
        Fault::thrown_as(
            ThrownClass::Io,
            format!("{OPEN}: `{path}` leads to a path that is not valid Unicode"),
        )
    })?;
    Ok((Some(at), read_only))
}

/// `Core\Db::open` over the SQLite arm of `rule:core-api/shape-parameter`'s union: a
/// file, the per-core pool around it, and none of the address machinery the server
/// arm is.
///
/// **A file asks the file rule alone.** `rule:core-classes/db-capabilities` puts a
/// *config-written* path under `db.connect`, and a program-supplied one under
/// `fs.read` and `fs.write`, each with its default for the run. `fs.read` is
/// required. Where `fs.write` is not granted, the file opens with SQLite's
/// read-only flag, so server work reads a database in its app folder and a write
/// throws SQLite's read-only error. The two opens are two pool keys, so a
/// read-only request never gets a pooled connection that can write.
///
/// `may_write` is the calling namespace's half of `fs.write`. A package without
/// it on its `[grants]` line opens the file read-only, also where the
/// application may write it. A method reference to `open` carries no word, so
/// it opens read-only too.
///
/// **SQLite opens the path the grants were checked on**, and no file of the
/// database through a link planted after that
/// (`rule:security/writes-open-beneath-a-handle`).
///
/// `:memory:` and the empty path are a database private to this connection,
/// with no file, and ask nothing. A `file:` URI is refused: SQLite decodes its
/// percent escapes and its `vfs=` and `mode=` options itself, so the file it
/// opens is not the text the grants were asked about. A `[db.<name>]` block may
/// still write one, since its `path` is the operator's and asks no `fs` grant.
///
/// **`rule:http-server/allow-url-pins-the-address`'s address table is not consulted**, and that is not an omission:
/// there is no address. The reason that rule subjects `open`'s host to it — a
/// program-supplied address can be attacker-influenced into the ranges a
/// database lives at — is answered here by `fs.read`/`fs.write`, which is the
/// grant an operator writes about a path.
///
/// **A relative path resolves against the program's own source, never against
/// `nvs.toml`.** A `[db.<name>] path` resolves against the configuration file
/// that wrote it (`rule:config/a-relative-path-resolves-against-the-file-it-is-written-in`),
/// and a `path` written in a program resolves against the program file that
/// wrote it: `Db\Settings`' `path` is a path field, so the compiler joins a
/// relative path given as a string literal to that file's folder
/// (`rule:programs/relative-paths-resolve-from-their-file`). A path the program
/// built at run time arrives here as it was built, and a relative one is
/// refused by the capability check below, as at every other door. The grant
/// list is where an operator bounds what is left.
///
/// # Errors
///
/// The capability refusals, `nvs_db::BlockError`'s for a `path` that is
/// not one, and a thrown `Io` for a file that did not open.
pub(super) fn sqlite_settings(
    ctx: &mut nvs_runtime::Ctx,
    args: &[Value],
    driver: nvs_db::Driver,
    may_write: bool,
) -> Result<Value, Fault> {
    let path = settings_text(args, PATH_ARG, "path")?;
    let statement_cache = settings_uint(&args[STATEMENT_CACHE_ARG], "statementCache")?;
    let shared = args[OPEN_SHARED_ARG].as_bool().ok_or_else(|| {
        Fault::fatal(format!(
            "{OPEN} expected a `bool` for `shared`, got tag {}",
            args[OPEN_SHARED_ARG].tag_byte()
        ))
    })?;

    let (file, read_only) = sqlite_file(ctx, path, may_write)?;

    // The connection's declared zone, and the pool key hashes it for
    // [`nvs_core_db_open`]'s reason: a pooled connection is in the zone the
    // request that opened it declared.
    let zone = if matches!(args[TIME_ZONE_ARG].tag(), Some(Tag::Null)) {
        0
    } else {
        crate::time::zone_offset_now(args, TIME_ZONE_ARG, "open")?
    };
    let asked = std::time::Instant::now();
    let deadline = open_deadline(args)?;
    // The path stands where a host stands, and the three credential fields are
    // empty because this arm declares none — two settings objects naming
    // different files are two keys, which is all the pool asks of it.
    let keyed = settings_key(
        &[path, "", "", "", driver.matrix_name()],
        None,
        zone,
        statement_cache,
        nvs_host::tls::PolicyView::default(),
    );
    let bounds = crate::db::pool::settings_bounds(ctx, &keyed);
    let memo = if read_only {
        format!("{keyed}:read-only")
    } else {
        keyed
    };
    if shared && let Some(key) = ctx.memoized_connection(&memo) {
        return Ok(crate::instance::build(
            &CONNECTION,
            [Value::uint(key), Value::text(path)],
        ));
    }

    ctx.room_for_handle(OPEN)?;
    let ticket = nvs_runtime::pool::Ticket::for_settings(memo.clone(), None, bounds);
    let max = ticket.bounds.max;
    let full = |waited: &str| {
        Fault::thrown_as(
            ThrownClass::Io,
            format!(
                "{OPEN}: these settings already hold their `max` of {max} connections to \
                 `{path}` on this core, and {waited}. The limit for a settings object is the \
                 `[db.<name>.pool]` of the block for the same file, or the default if there is \
                 no such block. Open fewer connections at once."
            ),
        )
    };
    let lease = match nvs_runtime::pool::admit(ticket.clone()) {
        Some(lease) => lease,
        None => wait_for_slot(ctx, ticket, &full, deadline)?,
    };
    let pooled = lease
        .bounds()
        .enabled
        .then(|| warm_connection(&lease))
        .flatten();
    let opened = match pooled {
        Some(warm) => warm,
        // The block the resolver reads, carrying the two keys this arm shares
        // with the server one and nothing else: `SqliteTarget::resolve` refuses
        // a `host`, a `user` or a `password` beside a `path`, and a block built
        // with those fields empty is the same target the `Db\Settings` union's arm selection
        // has already guaranteed the object wrote.
        None => {
            let block = nvs_config::tree::Database {
                driver: Some(driver.matrix_name().to_owned()),
                path: Some(file.as_deref().unwrap_or(path).to_owned()),
                statement_cache: statement_cache.and_then(|held| u32::try_from(held).ok()),
                ..nvs_config::tree::Database::default()
            };
            let mut target = nvs_db::SqliteTarget::resolve(&block).map_err(|refusal| {
                Fault::thrown(format!("{OPEN}: {}", refusal.refusal("<settings>")))
            })?;
            target.time_zone = zone;
            target.read_only = read_only;
            target.no_links = file.is_some();
            target.deadline = ctx.off_core_by(deadline);
            let conn = nvs_db::sqlite::open(&target).map_err(|err| {
                connect_failed(ctx, format!("{OPEN}: `{path}` did not open"), &err)
            })?;
            nvs_db::Connection::Sqlite(conn)
        }
    };
    let key = ctx.hold_open_connection(shared.then_some(memo), Some(lease), Box::new(opened));
    note_timeout(ctx, key, asked, deadline);
    Ok(crate::instance::build(
        &CONNECTION,
        [Value::uint(key), Value::text(path)],
    ))
}

/// Which port a settings object reaches: the one it wrote, or the driver's.
///
/// [`address_of`]'s rule, applied to the member that resolved its host
/// somewhere else: a written port that does not fit a `u16` cannot be a port at
/// all, so it falls back rather than truncating into one.
pub(super) fn port_of(written: Option<u64>, default_port: u16) -> u16 {
    written
        .and_then(|held| u16::try_from(held).ok())
        .unwrap_or(default_port)
}

/// [`deadline_of`]'s twin for `open`, whose `timeout` is a *shape field* and so
/// arrives in a slot of its own.
///
/// # Errors
///
/// A thrown `RuntimeError` for a duration that is zero or negative, and a
/// [`Fault::fatal`] for a slot that is neither a `Duration` nor `Tag::Null`.
pub(super) fn open_deadline(args: &[Value]) -> Result<Option<std::time::Instant>, Fault> {
    if matches!(args[OPEN_TIMEOUT_ARG].tag(), Some(Tag::Null)) {
        return Ok(None);
    }
    let nanos = crate::time::nanos_of(args, OPEN_TIMEOUT_ARG, "timeout")?;
    if nanos <= 0 {
        return Err(Fault::thrown(format!(
            "{OPEN}: `timeout` must be a positive duration, and this one is {nanos}ns"
        )));
    }
    Ok(Some(
        std::time::Instant::now() + std::time::Duration::from_nanos(nanos.unsigned_abs()),
    ))
}

nvs_runtime::nvs_helper! {
    /// `Core\Db::inList(array<mixed> $values): Db\InList` — `rule:core-classes/db-parameters`'s
    /// explicit expansion marker.
    ///
    /// The body is the refusal and a carrier around the argument: what the
    /// marker expands *to* is the driver's, for the reason this module's docs
    /// give. The array is retained rather than copied, so a list of a thousand
    /// ids costs one reference and not a second array.
    fn nvs_core_db_in_list(_ctx, args: [1]) {
        // Unreachable from source: parameter 0 is `array<mixed>` in `CLASS`
        // above, so a non-container argument is refused at `E0401` before any
        // of this runs. The guard is what makes the count below sound.
        let array = args[0].array_ptr().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Db::inList expected {:?}, got tag {}",
                Tag::Array,
                args[0].tag_byte()
            ))
        })?;
        #[expect(
            unsafe_code,
            reason = "a Tag::Array argument owns a reference to a live \
                      allocation, so it is live for the length of this call"
        )]
        let count = unsafe { nvs_runtime::nvs_array_count(array) };
        if count == 0 {
            return Err(Fault::thrown_as(
                ThrownClass::Logic,
                "Core\\Db::inList() was given an empty list. An empty list is not allowed, \
                 because it would match nothing inside `IN` and everything inside `NOT IN`. \
                 Check for an empty list before you call it"
                    .to_owned(),
            ));
        }
        #[expect(
            unsafe_code,
            reason = "the array is owned by the caller's argument slot, which \
                      outlives this call, so the slot this builds needs a \
                      reference of its own"
        )]
        let values = unsafe { nvs_runtime::OwnedValue::retained(args[0]) }.into_raw();
        Ok(crate::instance::build(&IN_LIST, [values]))
    }
}

/// Whether `name` is an identifier every backend reads the same way.
///
/// [`nvs_db::is_bare_identifier`] is the rule and its one home: the same
/// judgement decides what may enter a
/// `rule:core-classes/schema-is-a-value`
/// schema value, and a second copy here would be two answers to the question
/// `rule:security/tainted-qualifier` allows one
/// answer to. The *length* half of that module's rule is deliberately not
/// applied here — a name laundered for a statement someone else wrote has no
/// schema to be too long for.
fn is_bare_identifier(name: &str) -> bool {
    nvs_db::is_bare_identifier(name)
}

nvs_runtime::nvs_helper! {
    /// `Core\Db::quoteIdentifier(tainted string $name): string` — `rule:security/sink-predicate`
    /// 's launderer for the statement-text sink.
    ///
    /// It validates rather than escapes, and this module's docs are the whole
    /// argument for why: with no connection there is no dialect, and the
    /// character class below is the one answer that is safe under all five at
    /// once.
    fn nvs_core_db_quote_identifier(_ctx, args: [1]) -> Value, owns nvs_runtime::NvsStr {
        // Unreachable from source: parameter 0 is a `string` in `CLASS` above,
        // so a non-text argument is refused at `E0401` first — the same
        // judgement `Core\Arr::count`'s guard states.
        let name = args[0].as_text().ok_or_else(|| {
            Fault::fatal(format!(
                "Core\\Db::quoteIdentifier expected a `string`, got tag {}",
                args[0].tag_byte()
            ))
        })?;
        if !is_bare_identifier(name) {
            return Err(Fault::thrown_as(
                ThrownClass::Logic,
                format!(
                    "Core\\Db::quoteIdentifier() takes a bare identifier — a letter or `_`, then \
                     letters, digits or `_` — and `{name}` is not one. `Core\\Db` has no \
                     connection and so no dialect to delimit for, so a name that needs \
                     delimiting is refused rather than quoted for the wrong backend", name = nvs_runtime::quoted(name)),
            ));
        }
        // `nvs_db::NILADIC_NAMES` is the list and why: written bare, each of
        // these is a value the database fills in, such as its own account.
        if nvs_db::is_niladic_name(name) {
            return Err(Fault::thrown_as(
                ThrownClass::Logic,
                format!(
                    "Core\\Db::quoteIdentifier(): `{name}` is a value the database fills in, \
                     such as the current user or time, when it is written without quotes, so \
                     it cannot name a table or a column here"
                ),
            ));
        }
        Ok(Value::text(name))
    } apply(result, _subject) {
        result
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Db::statementCount(): int` —
    /// `rule:observability/a-request-counts-its-statements`.
    ///
    /// It reads the one word [`nvs_runtime::Ctx::statement_count`] keeps, so it
    /// costs a load. The count holds no statement text and no value.
    fn nvs_core_db_statement_count(ctx, args: [0]) {
        Ok(Value::int(i64::try_from(ctx.statement_count()).unwrap_or(i64::MAX)))
    }
}

/// One [`nvs_db::Driver`] as the [`DRIVER`] case a program compares against.
///
/// [`crate::db::column::column_type_value`]'s shape and for its reason: an enum
/// is its ordinal at run time (`rule:enums/closed-integer-type`),
/// and the ordinal is looked up in the registered roster rather than written
/// out here, so the two cannot drift apart. Exhaustive on purpose — a sixth
/// backend arrives as a non-exhaustive `match` rather than as a connection that
/// names the wrong driver.
fn driver_value(of: nvs_db::Driver) -> Value {
    let case = match of {
        nvs_db::Driver::MySql => "MySql",
        nvs_db::Driver::MariaDb => "MariaDb",
        nvs_db::Driver::Postgres => "Postgres",
        nvs_db::Driver::Sqlite => "Sqlite",
        nvs_db::Driver::SqlServer => "SqlServer",
    };
    let (_, ordinal) = DRIVER
        .cases
        .iter()
        .find(|(name, _)| *name == case)
        .expect("every `nvs_db::Driver` names a case `DRIVER` registers");
    Value::int(*ordinal)
}

nvs_runtime::nvs_helper! {
    /// `$c->close(): void` — `Core\Db\Connection`'s row, over
    /// [`nvs_runtime::Ctx::close_open_connection`].
    ///
    /// **The work is the runtime's, and deliberately all of it.** `rule:security/db-pool-reset-is-a-boundary`
    /// 's release is one piece of code — the two lines a request's teardown
    /// runs over every connection it still holds — and a `close` is that code
    /// reached early for one of them. Writing the release again here would be a
    /// second answer to "where does a connection go", and the pool's bounds are
    /// counted against the lease this consumes.
    ///
    /// Nothing is refused. A `close` of a connection already closed is the
    /// state the caller asked for, and a handle whose key this request never
    /// filed cannot be built by a program — [`connection_of`] has already said
    /// so with a `Fault::fatal` before this line.
    fn nvs_core_db_connection_close(ctx, args: [1]) {
        let (key, _) = connection_of(args[0], "close")?;
        ctx.close_open_connection(key);
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `$c->driver(): Core\Db\Driver` — which backend this connection speaks
    /// to.
    ///
    /// Read off the connection rather than off the `[db.<name>]` block in the
    /// receiver's second slot, because a `Core\Db::open` has no block: the
    /// driver a settings object named is a field of the thing that was opened,
    /// and that is the one place both entry points agree.
    fn nvs_core_db_connection_driver(ctx, args: [1]) {
        let (key, _) = connection_of(args[0], "driver")?;
        let driver = crate::db::pool::filed_connection(ctx, key, DRIVER_MEMBER)?.driver();
        Ok(driver_value(driver))
    }
}

nvs_runtime::nvs_helper! {
    /// `$c->serverVersion(): string` — what the other end said it is.
    ///
    /// **A field read and not a statement.** Every driver kept the version its
    /// own handshake had already delivered
    /// (`rule:core-classes/server-version-is-what-the-server-said`), so this spends no round trip
    /// and answers between two rows of a `queryEach`, where the connection is held
    /// and a statement is refused. A member that looked like a field read and
    /// cost a `SELECT version()` would be a latency trap on the request path.
    ///
    /// It reaches for the connection, so a closed one refuses it — `driver`'s
    /// side of `rule:security/db-pool-reset-is-a-boundary`'s boundary rather
    /// than `isOpen`'s.
    fn nvs_core_db_connection_server_version(ctx, args: [1]) {
        let (key, _) = connection_of(args[0], "serverVersion")?;
        let filed = crate::db::pool::filed_connection(ctx, key, SERVER_VERSION_MEMBER)?;
        Ok(Value::text(filed.server_version()))
    }
}

nvs_runtime::nvs_helper! {
    /// `$c->isOpen(): bool` — whether a statement may still run on this
    /// connection.
    ///
    /// **The one member that reads the table without asking it for the
    /// connection**, which is what lets it answer after a `close` where
    /// everything else throws. It is a question about the request's own
    /// bookkeeping and never about the socket: a server that has gone away is
    /// discovered by the statement that fails, since asking the wire would mean
    /// a round trip on a member a program writes in a condition.
    fn nvs_core_db_connection_is_open(ctx, args: [1]) {
        let (key, _) = connection_of(args[0], "isOpen")?;
        Ok(Value::bool(ctx.open_connection_mut(key).is_some()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nvs_runtime::{Ctx, OutputSink};

    /// `rule:security/net-address-policy`: the host of a settings object is
    /// refused by its length before the lookup or an error copies it.
    // covers: Core\Db::open
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    #[test]
    fn a_host_of_any_length_stops_at_the_memory_limit() {
        nvs_runtime::capability::install_resolver(|host, _| {
            // The copy that the pool's lookup makes.
            drop(std::hint::black_box(host.to_owned()));
            Err(std::io::ErrorKind::NotFound.into())
        });
        let config = crate::tests::granting("[capabilities.db]\nopen = true\n");
        let host = OwnedValue::text(&"a".repeat(1 << 20));
        let text = OwnedValue::text("shop");
        let mut args = [Value::null(); 17];
        args[1 + DRIVER_ARG] = driver_value(nvs_db::Driver::Postgres);
        args[1 + HOST_ARG] = host.get();
        args[1 + DATABASE_ARG] = text.get();
        args[1 + USER_ARG] = text.get();
        args[1 + PASSWORD_ARG] = text.get();
        args[1 + OPEN_SHARED_ARG] = Value::bool(true);

        let mut ctx = Ctx::buffered();
        ctx.set_config(std::sync::Arc::clone(&config));
        nvs_runtime::call(nvs_core_db_open::HELPER, &mut ctx, &args)
            .expect_err("no host has this name");
        let refused = ctx.take_pending().unwrap_or_default().into_owned();
        assert!(refused.contains("host name"), "{:.200}", refused);

        let past = crate::tests::limit::most_past_the_limit_under(
            &config,
            nvs_core_db_open::HELPER,
            &args,
        );
        assert!(past < 64 << 10, "{past} bytes past the limit");
    }

    /// `rule:core-classes/db-connection-is-named`: a name that no grant or no block has is read
    /// where it is, and no copy of it is made.
    // covers: Core\Db::connect
    #[cfg_attr(miri, ignore = "it reads many megabytes")]
    #[test]
    fn a_name_of_any_length_stops_at_the_memory_limit() {
        let name = OwnedValue::text(&"a".repeat(3 << 20));
        let args = [name.get(), Value::bool(true), Value::null()];
        for (grant, says) in [
            ("[capabilities.db]\nconnect = true\n", "nothing sets"),
            ("[capabilities.db]\nconnect = [\"shop\"]\n", "db.connect"),
        ] {
            let config = crate::tests::granting(grant);
            let mut ctx = Ctx::buffered();
            ctx.set_config(std::sync::Arc::clone(&config));
            nvs_runtime::call(nvs_core_db_connect::HELPER, &mut ctx, &args)
                .expect_err("no block has this name");
            let refused = ctx.take_pending().unwrap_or_default().into_owned();
            assert!(refused.contains(says), "{refused:.300}");

            let past = crate::tests::limit::most_past_the_limit_under(
                &config,
                nvs_core_db_connect::HELPER,
                &args,
            );
            assert!(past < 64 << 10, "{past} bytes past the limit: {grant}");
        }
    }

    /// `rule:core-classes/db-connection-is-named`: a `user`, a `database` and a `password` of a
    /// settings object are refused by their length before the block, the target and the wire's
    /// packet copy them.
    // covers: Core\Db::open
    #[cfg_attr(miri, ignore = "opens a TCP socket, which Miri does not emulate")]
    #[test]
    fn a_credential_of_any_length_stops_at_the_memory_limit() {
        // Each connection is closed at once, so a handshake fails with no wait.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("the OS refused a port");
        let port = listener
            .local_addr()
            .expect("a bound listener has an address")
            .port();
        std::thread::spawn(move || {
            while let Ok((stream, _)) = listener.accept() {
                drop(stream);
            }
        });
        let config = crate::tests::granting(
            "[capabilities.db]\nopen = [\"127.0.0.1\"]\n\
             [capabilities.net]\ninternal = [\"127.0.0.0/8\"]\n",
        );
        let host = OwnedValue::text("127.0.0.1");
        let short = OwnedValue::text("shop");
        let long = OwnedValue::text(&"a".repeat(3 << 20));
        for (at, key) in [
            (USER_ARG, "user"),
            (DATABASE_ARG, "database"),
            (PASSWORD_ARG, "password"),
        ] {
            let mut args = [Value::null(); 17];
            args[1 + DRIVER_ARG] = driver_value(nvs_db::Driver::Postgres);
            args[1 + HOST_ARG] = host.get();
            args[1 + PORT_ARG] = Value::uint(u64::from(port));
            for field in [USER_ARG, DATABASE_ARG, PASSWORD_ARG] {
                args[1 + field] = short.get();
            }
            args[1 + at] = long.get();
            args[1 + OPEN_SHARED_ARG] = Value::bool(true);

            let past = crate::tests::limit::most_past_the_limit_under(
                &config,
                nvs_core_db_open::HELPER,
                &args,
            );
            assert!(past < 64 << 10, "`{key}`: {past} bytes past the limit");

            let mut ctx = Ctx::buffered();
            ctx.set_config(std::sync::Arc::clone(&config));
            nvs_runtime::call(nvs_core_db_open::HELPER, &mut ctx, &args)
                .expect_err("no credential is this long");
            let refused = ctx.take_pending().unwrap_or_default().into_owned();
            assert!(
                refused.contains(&format!("`{key}` has 3145728 bytes")),
                "{refused:.200}"
            );
        }
    }

    /// `rule:security/db-pool-reset-is-a-boundary`'s key for `open` is the memo key of
    /// `rule:core-classes/db-connection-is-named`, so what that hash
    /// separates is what two requests are refused a shared connection over.
    ///
    /// **Asserted as a sweep that every field moves the key**, rather than as
    /// one pair per field: a key that dropped a field would still answer
    /// plausibly on every other pair, and the two the pool added — the declared
    /// zone and the statement cache's size — are exactly the ones a reader
    /// checking "did it hash the credentials?" would not miss. The count is the
    /// assertion, so a field added to the hash without a case here fails it.
    #[test]
    fn every_settings_field_the_pool_keys_on_moves_the_key() {
        let verifying = nvs_host::tls::CallPolicy::default();
        let key = |fields: &[&str], port, zone, cache| {
            settings_key(fields, port, zone, cache, verifying.view())
        };
        let base = key(&["h", "u", "d", "p", "postgres"], Some(5432), 0, Some(64));
        let variants = [
            key(
                &["other", "u", "d", "p", "postgres"],
                Some(5432),
                0,
                Some(64),
            ),
            key(
                &["h", "other", "d", "p", "postgres"],
                Some(5432),
                0,
                Some(64),
            ),
            key(
                &["h", "u", "other", "p", "postgres"],
                Some(5432),
                0,
                Some(64),
            ),
            key(
                &["h", "u", "d", "other", "postgres"],
                Some(5432),
                0,
                Some(64),
            ),
            key(&["h", "u", "d", "p", "mysql"], Some(5432), 0, Some(64)),
            key(&["h", "u", "d", "p", "postgres"], Some(3306), 0, Some(64)),
            key(&["h", "u", "d", "p", "postgres"], None, 0, Some(64)),
            key(
                &["h", "u", "d", "p", "postgres"],
                Some(5432),
                2 * 3600,
                Some(64),
            ),
            key(&["h", "u", "d", "p", "postgres"], Some(5432), 0, Some(32)),
            key(&["h", "u", "d", "p", "postgres"], Some(5432), 0, None),
            settings_key(
                &["h", "u", "d", "p", "postgres"],
                Some(5432),
                0,
                Some(64),
                nvs_host::tls::PolicyView {
                    insecure: true,
                    ..nvs_host::tls::PolicyView::default()
                },
            ),
        ];
        let mut keys: Vec<&str> = variants.iter().map(String::as_str).collect();
        keys.push(&base);
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), variants.len() + 1, "{keys:?}");
        assert_eq!(
            base,
            key(&["h", "u", "d", "p", "postgres"], Some(5432), 0, Some(64))
        );
        // The one property the memo needs of the spelling: a `connect` key is a
        // block's name and a name is a configuration key, so no settings hash
        // can be one.
        assert!(base.starts_with('\u{0}'));
    }

    /// `rule:core-classes/db-connection-is-named`'s memoization, asserted where it is written: a second
    /// `Core\Db::connect("main")` in one request answers the connection the
    /// first one opened, and performs no handshake of its own.
    ///
    /// **The first call is stood in for by its own last statement.** What sits
    /// between a `connect` and its memo entry is a socket, a TLS session and a
    /// login — a server, which no `-p nvs-stdlib` test has — and this case is
    /// about what the *second* call does. So the context starts where the
    /// first call leaves it: one connection filed under `main`, by the
    /// [`nvs_runtime::Ctx::hold_open_connection`] that is the line
    /// [`open_named`] ends on.
    ///
    /// **"No handshake" is asserted by making one impossible.** This context
    /// carries no configuration at all, so every path past the memo refuses
    /// before it can read a `[db.main]` block, let alone open a socket. The
    /// shared call answering a key is therefore proof it returned at
    /// [`nvs_runtime::Ctx::memoized_connection`] and nowhere later, and the
    /// `{ shared: false }` call reaching that refusal on the same context is the
    /// other half of the same evidence — that rule's opt-out is charged again, as
    /// [`CONNECT_DOC`] tells a caller it is.
    ///
    /// **One connection, counted rather than read off the key.** A memoized
    /// call that answered the right key and *also* filed a connection would
    /// pass every assertion above while leaving the request holding two, so
    /// once the first is closed no connection may answer to the name. The
    /// handle keys come from one counter for the whole process, so the case
    /// reads this context's table and never the distance between two keys.
    #[test]
    fn a_named_connection_is_memoized_for_the_request() {
        /// A connection that has already been opened, which is the whole of
        /// what this case needs one to be: the memo answers with a key and
        /// never asks what the key holds.
        #[derive(Debug)]
        struct Opened;

        impl nvs_runtime::HeldConnection for Opened {
            fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
                self
            }

            fn into_any(self: Box<Self>) -> Box<dyn std::any::Any> {
                self
            }
        }

        // The default the two bare calls in that rule's sentence are made under:
        // memoization is what a program gets for writing no option at all, and
        // `{ shared: false }` is the only way out of it.
        let connect = CLASS
            .methods
            .iter()
            .find(|row| row.name == "connect")
            .expect("`connect` is this class's own row");
        let Some(CoreTy::Options(options)) = connect.params.last() else {
            panic!("R2's one trailing options bag is `connect`'s last parameter")
        };
        let shared = options
            .iter()
            .find(|option| option.name == "shared")
            .expect("`shared: false` is an option of that bag");
        assert_eq!(
            format!("{:?}", shared.default),
            format!("{:?}", Const::Bool(true)),
            "a `connect` that writes no option is a shared one, which is what \
             makes the pair below the ordinary case rather than an opt-in"
        );

        let mut ctx = Ctx::new(OutputSink::Sink);
        let first = ctx.hold_open_connection(Some("main".to_owned()), None, Box::new(Opened));

        let second = open_named(&mut ctx, "main", true, None, CONNECT)
            .expect("the connection memo answers before anything reads a configuration");
        assert_eq!(
            first, second,
            "two `connect(\"main\")` calls in one request name one connection"
        );

        let refused = open_named(&mut ctx, "main", false, None, CONNECT).expect_err(
            "`{ shared: false }` bypasses the memo, and there is no `[db.main]` behind it",
        );
        let Fault::Thrown(ThrownClass::Runtime, message) = refused else {
            panic!("a name with no configuration behind it refuses as a plain `RuntimeError`")
        };
        assert!(
            message.contains("no configuration at all"),
            "the unshared call got past the memo and refused for want of a \
             block — which is what the shared one did not do: {message}"
        );

        assert_eq!(
            ctx.memoized_connection("main"),
            Some(first),
            "the name still resolves to the connection the first call opened"
        );
        assert!(
            ctx.close_open_connection(first),
            "the first connection is still filed"
        );
        assert_eq!(
            ctx.memoized_connection("main"),
            None,
            "the memoized call filed nothing, so closing the first connection \
             leaves none under the name — one connection, not two under one key"
        );
    }

    /// `Core\Db\Connection::close`, asserted as the pair of facts it is: the request
    /// stops holding the connection, and every member that needs one then
    /// refuses.
    ///
    /// **The refusal is asked of [`crate::db::pool::filed_connection`] rather
    /// than of `query`.** That helper is where every statement-running member
    /// reaches the table, so asking it is asking all four at once; asking
    /// `query` instead would need a server behind the handle to get past the
    /// bind, and would still be testing this one line.
    ///
    /// **A `LogicError` and not the `Fault::fatal` next to it.** Those two
    /// answers are one `None` from
    /// [`nvs_runtime::Ctx::open_connection_mut`] and they mean opposite things
    /// — a program that closed its own connection, and a key this crate wrote
    /// into a handle slot wrongly — so the case pins the class as well as the
    /// refusal.
    ///
    /// **`isOpen` is called through the ABI**, because it is the one member
    /// whose whole job is to still answer here, and calling the body directly
    /// would not prove the registered symbol reaches it.
    /// Every backend answers the `Core\Db\Driver` case of its own name, at the
    /// ordinal the registry declares for it: [`driver_value`] looks that
    /// ordinal up in [`DRIVER`] rather than writing it out, and this is what
    /// holds the two rosters together.
    ///
    /// **The member itself cannot be called here.** It reads the driver off an
    /// `nvs_db::Connection`, which this crate's tests cannot build, so what is
    /// asserted is the whole of the value it hands back.
    // covers: Core\Db\Connection::driver
    #[test]
    fn driver_answers_the_registered_case_for_every_backend() {
        for (driver, case) in [
            (nvs_db::Driver::MySql, "MySql"),
            (nvs_db::Driver::MariaDb, "MariaDb"),
            (nvs_db::Driver::Postgres, "Postgres"),
            (nvs_db::Driver::Sqlite, "Sqlite"),
            (nvs_db::Driver::SqlServer, "SqlServer"),
        ] {
            let (_, ordinal) = DRIVER
                .cases
                .iter()
                .find(|(name, _)| *name == case)
                .expect("`DRIVER` registers a case for every backend");
            assert_eq!(
                driver_value(driver).as_int(),
                Some(*ordinal),
                "`driver()` answers the registered case for {case}"
            );
        }
        assert_eq!(
            DRIVER.cases.len(),
            5,
            "a sixth backend owes a case here, which `driver_value`'s exhaustive \
             `match` is what asks for"
        );
    }

    // covers: Core\Db\Connection::close
    #[test]
    fn close_releases_the_connection_and_a_later_member_refuses() {
        /// The same stand-in [`a_named_connection_is_memoized_for_the_request`]
        /// files, and for the same reason: what a `close` does to the request's
        /// table is decided without asking the connection anything.
        #[derive(Debug)]
        struct Opened;

        impl nvs_runtime::HeldConnection for Opened {
            fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
                self
            }

            fn into_any(self: Box<Self>) -> Box<dyn std::any::Any> {
                self
            }
        }

        let mut ctx = Ctx::new(OutputSink::Sink);
        let key = ctx.hold_open_connection(Some("main".to_owned()), None, Box::new(Opened));
        let handle = crate::instance::build(&CONNECTION, [Value::uint(key), Value::text("main")]);

        let before = nvs_runtime::call(nvs_core_db_connection_is_open::HELPER, &mut ctx, &[handle])
            .expect("`isOpen` answers a `bool` and refuses nothing");
        assert_eq!(
            before.as_bool(),
            Some(true),
            "a connection the request is holding is open"
        );

        nvs_runtime::call(nvs_core_db_connection_close::HELPER, &mut ctx, &[handle])
            .expect("`close` answers `void`");

        let after = nvs_runtime::call(nvs_core_db_connection_is_open::HELPER, &mut ctx, &[handle])
            .expect("`isOpen` is the member a closed connection still answers");
        assert_eq!(
            after.as_bool(),
            Some(false),
            "the handle is still a handle, and it names nothing"
        );
        assert_eq!(
            ctx.memoized_connection("main"),
            None,
            "a connection is memoized, so a name whose connection has gone is \
             free for the next `connect` to open"
        );

        let refused = filed_connection(&mut ctx, key, QUERY)
            .expect_err("a statement needs the connection this program released");
        let Fault::Thrown(ThrownClass::Logic, message) = refused else {
            panic!("using a closed connection is the program's mistake, not the wire's")
        };
        assert!(
            message.contains("has been closed"),
            "the refusal says which of the two `None`s it was: {message}"
        );

        nvs_runtime::call(nvs_core_db_connection_close::HELPER, &mut ctx, &[handle])
            .expect("a second `close` asks for a state that already holds");
        assert!(
            !ctx.close_open_connection(key),
            "and it releases nothing a second time, which is what keeps the \
             pool's count of this lease at one"
        );
        released(handle);
    }

    /// `rule:core-classes/db-capabilities`'s asymmetry, asserted as the **contrast** it is: the very
    /// loopback address `rule:security/net-address-policy`'s door refuses is the address
    /// `Core\Db::connect` opens to, on a deployment that grants `db.connect`
    /// and writes nothing under `[capabilities.net]` at all.
    ///
    /// On its own, "`connect` reached `127.0.0.1`" is not the claim — an
    /// address nobody denies prints the same line. So the door is asked first,
    /// twice, and both of its refusals are pinned: with no `net.connect` the
    /// host never reaches the range table, and with `net.connect` but no
    /// `net.internal` the range table is what refuses. Only then is
    /// [`address_of`] asked, and it answers.
    ///
    /// The deepest half is a signature rather than an assertion, and is worth
    /// saying because no `assert!` can reach it: [`address_of`] takes no
    /// [`Ctx`], so there is no configuration in front of that path to consult.
    /// The pre-approval is structural, and adding a check to it later would
    /// have to change what the function is handed first.
    #[test]
    fn a_connect_named_private_endpoint_needs_no_net_connect_grant() {
        const HOST: &str = "127.0.0.1";

        // What the operator wrote: one block may be opened by name, and this
        // deployment reaches no host and excepts no address.
        let mut ctx = Ctx::new(OutputSink::Sink);
        ctx.set_config(crate::tests::granting(
            "[capabilities.db]\nconnect = [\"main\"]\n\
             [capabilities.net]\nconnect = []\ninternal = []\n",
        ));

        // The two capabilities answer different questions: the one this path
        // asks, and the neighbour it does not.
        nvs_runtime::capability::require(
            &ctx,
            nvs_config::Cap::DbConnect,
            nvs_config::capability::Scope::Name("main"),
            CONNECT,
        )
        .expect("`db.connect` grants the block by name, and this deployment granted it");
        let ungranted = nvs_runtime::capability::require(
            &ctx,
            nvs_config::Cap::NetConnect,
            nvs_config::capability::Scope::Host(HOST),
            CONNECT,
        )
        .expect_err("and nothing here grants `net.connect` for any host at all");

        // `rule:http-server/allow-url-pins-the-address`'s door on that same deployment, refusing the host before it
        // is resolved — the first of the two ways a database on loopback would
        // be unreachable if a named endpoint went through it.
        let by_door = nvs_runtime::capability::pin_host(&ctx, HOST, CONNECT, None)
            .expect_err("the door asks `net.connect` first — `rule:security/net-address-policy`");
        assert_eq!(
            format!("{by_door:?}"),
            format!("{ungranted:?}"),
            "the door's first question is the capability's own, unchanged"
        );

        // And the second way: buy the host back, and the denied-range table is
        // what refuses. That is the check `rule:core-classes/db-capabilities` says a named endpoint is not
        // additionally put through — where every database on `10/8`, a
        // container network or loopback lives.
        let mut reachable = Ctx::new(OutputSink::Sink);
        reachable.set_config(crate::tests::granting(
            "[capabilities.db]\nconnect = [\"main\"]\n\
             [capabilities.net]\nconnect = [\"127.0.0.1\"]\ninternal = []\n",
        ));
        let by_range = nvs_runtime::capability::pin_host(&reachable, HOST, CONNECT, None)
            .expect_err("loopback is the first denied range");
        assert!(
            format!("{by_range:?}").contains("net.internal"),
            "the range half names the key that would except it: {by_range:?}"
        );

        // The path `Core\Db::connect` actually takes, on the deployment that
        // granted neither `net` key: it returns the address both refusals above
        // just named.
        let pinned = address_of(HOST, Some(5432), nvs_db::pg::DEFAULT_PORT, "main", None).expect(
            "a `connect`-named endpoint is pre-approved — `rule:core-classes/db-capabilities`",
        );
        assert_eq!(
            pinned,
            SocketAddr::from(([127, 0, 0, 1], 5432)),
            "and it is the written host's own address, resolved once"
        );
    }

    /// `rule:core-classes/db-capabilities`'s other side, and the same address: a target
    /// `Core\Db::open` was *granted* is still refused when it resolves into one
    /// of `rule:security/net-address-policy`'s denied ranges, because a program-supplied address
    /// stays subject to that policy in full.
    ///
    /// The claim is the pair, not either half. `db.open` granting the host is
    /// asserted first, so the refusal that follows cannot be read as an
    /// ungranted one; and [`address_of`] — the path `connect` takes to the very
    /// same address — is asked last and answers, so the refusal cannot be read
    /// as "this runtime will not open loopback". What separates them is which
    /// authority wrote the endpoint, and that is the whole of the rule.
    ///
    /// The deepest half is again a signature: `pinned_address` takes the
    /// [`Ctx`], so the policy has a deployment's `net.internal` in front of it,
    /// where [`address_of`] has nothing in front of it at all.
    #[test]
    fn a_db_open_target_in_a_denied_range_fails() {
        const HOST: &str = "127.0.0.1";

        // What the operator wrote: this program may open a database at that
        // host, and nothing excepts any address from the denied-range table. `internal = []`
        // closes the loopback a test run otherwise reaches by default.
        let mut ctx = Ctx::new(OutputSink::Sink);
        ctx.set_config(crate::tests::granting(
            "[capabilities.db]\nopen = [\"127.0.0.1\"]\n[capabilities.net]\ninternal = []\n",
        ));

        nvs_runtime::capability::require(
            &ctx,
            nvs_config::Cap::DbOpen,
            nvs_config::capability::Scope::Host(HOST),
            OPEN,
        )
        .expect("`db.open` grants the host by name, and this deployment granted it");

        let by_range = nvs_runtime::capability::pinned_address(&ctx, HOST, OPEN, None).expect_err(
            "a granted host is not a permitted address — `rule:core-classes/db-capabilities`",
        );
        let said = format!("{by_range:?}");
        assert!(
            // `::open` and not [`OPEN`] itself: this is the `Debug` rendering
            // and it escapes the class's own backslash.
            said.contains("net.internal") && said.contains("::open"),
            "the refusal names the key that would except the range, and the member that \
             asked: {said}"
        );

        // And the same address down `connect`'s path, on a deployment that
        // grants no `net` key either: pre-approved, because an operator wrote
        // the endpoint into root-owned configuration.
        let pinned = address_of(HOST, Some(5432), nvs_db::pg::DEFAULT_PORT, "main", None).expect(
            "a `connect`-named endpoint is pre-approved — `rule:core-classes/db-capabilities`",
        );
        assert_eq!(
            pinned,
            SocketAddr::from(([127, 0, 0, 1], 5432)),
            "so the two members differ in the check and not in the address"
        );
    }

    /// A block that writes no `port` reaches **its own** driver's port —
    /// `rule:core-classes/db-connection-is-named`, where the `driver` field is what the rest of the block is read
    /// against.
    ///
    /// The claim is the disagreement rather than either number: [`address_of`]
    /// cannot see the block, so a default read off one driver would send a
    /// `mysql` block's handshake to 5432 and fail as a connection refused,
    /// which reads like a server that is down and not like a bug here. Both
    /// constants are asked for by the same expression the branch in
    /// [`open_named`] uses, so a third driver landing with a port of its own
    /// cannot quietly inherit one of these two.
    #[test]
    fn a_block_with_no_port_reaches_its_own_drivers_default() {
        const HOST: &str = "127.0.0.1";

        assert_ne!(
            nvs_db::pg::DEFAULT_PORT,
            nvs_db::mysql::DEFAULT_PORT,
            "the two servers do not listen in the same place, which is why the port is a \
             parameter at all"
        );
        for (default, expected) in [
            (nvs_db::pg::DEFAULT_PORT, 5432),
            (nvs_db::mysql::DEFAULT_PORT, 3306),
        ] {
            let pinned = address_of(HOST, None, default, "main", None)
                .expect("a literal host resolves to itself with no name service at all");
            assert_eq!(
                pinned,
                SocketAddr::from(([127, 0, 0, 1], expected)),
                "a block writing no `port` means the port its driver listens on"
            );
        }
    }

    /// Drops the one reference this frame was handed, which is what a member's
    /// caller owes every `Value` it built or was answered.
    fn released(value: Value) {
        #[expect(
            unsafe_code,
            reason = "the reference released here is the one this frame owns, \
                      and nothing else holds the text"
        )]
        drop(unsafe { nvs_runtime::OwnedValue::from_raw(value) });
    }

    /// `Core\Db::quoteIdentifier` decides with [`nvs_db::is_bare_identifier`]
    /// and with no second copy of the alphabet, asserted as the **agreement**
    /// it is rather than name by name: a copy written here would answer
    /// plausibly on every name the `.nvst` cases list, and would drift the day
    /// `rule:core-classes/schema-is-a-value`'s own validator
    /// moved. The count is the assertion, so one name the member decided on its
    /// own fails this.
    ///
    /// Only Rust can ask this — the two functions are one file apart and
    /// neither is reachable from a program — which is what this side of
    /// `rule:testing/feature-proofs` is for. The accepted
    /// name is answered byte for byte and the refused one is a throw naming the
    /// name, the two halves a caller reads.
    // covers: Core\Db::quoteIdentifier
    #[test]
    fn the_accepted_alphabet_is_the_schema_validator_and_not_a_second_copy() {
        let mut ctx = Ctx::buffered();
        let names = [
            "users",
            "created_at",
            "_internal",
            "Table2",
            "a",
            "_",
            "x9",
            "_9",
            "9a",
            "",
            "users users",
            "public.users",
            "users;",
            "`users`",
            "\"users\"",
            "[users]",
            "user$id",
            "naïve",
            "users--",
            "users\n",
        ];

        let mut agreed = 0_usize;
        for name in names {
            let subject = Value::text(name);
            let agrees =
                match nvs_runtime::call(nvs_core_db_quote_identifier::HELPER, &mut ctx, &[subject])
                {
                    Ok(answered) => {
                        let unchanged = answered.as_text() == Some(name);
                        released(answered);
                        nvs_db::is_bare_identifier(name) && unchanged
                    }
                    Err(_) => {
                        let message = ctx
                            .take_pending()
                            .expect("a refusal is a throw, and it carries a sentence");
                        !nvs_db::is_bare_identifier(name) && message.contains(name)
                    }
                };
            if agrees {
                agreed += 1;
            }
            released(subject);
        }

        assert_eq!(
            agreed,
            names.len(),
            "every name is accepted exactly when the schema validator accepts it, answered \
             unchanged when it is, and named in the refusal when it is not"
        );
    }

    /// A name a backend reads as a value when it is written bare is refused
    /// in any case, though its letters pass the alphabet: `SELECT current_user
    /// FROM orders` would read the database account into every row. A name
    /// that only starts like one still comes back.
    // covers: Core\Db::quoteIdentifier
    #[test]
    fn a_name_the_database_reads_as_a_value_is_refused() {
        let mut ctx = Ctx::buffered();
        let mut refused = Vec::new();
        for name in [
            "current_user",
            "SESSION_USER",
            "User",
            "current_role",
            "system_user",
            "current_schema",
            "current_timestamp",
            "localtime",
            "utc_date",
        ] {
            let subject = Value::text(name);
            match nvs_runtime::call(nvs_core_db_quote_identifier::HELPER, &mut ctx, &[subject]) {
                Ok(answered) => released(answered),
                Err(_) => {
                    let message = ctx.take_pending().expect("a refusal carries a sentence");
                    assert!(message.contains(name), "{message}");
                    refused.push(name);
                }
            }
            released(subject);
        }
        assert_eq!(refused.len(), 9, "only {refused:?} were refused");

        for name in ["users", "user_id", "current_users", "username"] {
            let subject = Value::text(name);
            let answered =
                nvs_runtime::call(nvs_core_db_quote_identifier::HELPER, &mut ctx, &[subject])
                    .unwrap_or_else(|_| panic!("`{name}` is an ordinary column name"));
            assert_eq!(answered.as_text(), Some(name));
            released(answered);
            released(subject);
        }
    }

    /// `fs.read` is asked **before** [`sqlite_settings`] looks at the path at
    /// all, and a file asks no `db.open`.
    ///
    /// **Only Rust can ask this.** A program cannot separate *asked before the
    /// file was opened* from *asked after a failed open was swallowed*. The
    /// context here has no configuration, so it grants nothing, and the `path`
    /// names a directory that is not there: a refusal naming `fs.read` is the
    /// evidence, because an `Io` throw would mean the open ran first and had
    /// handed an ungranted program the answer to *is this file there*, the
    /// oracle `rule:security/capability-check-at-the-door` exists to close.
    // covers: Core\Db::open
    #[test]
    fn a_sqlite_open_asks_fs_read_before_it_reads_the_path() {
        let mut ctx = Ctx::buffered();
        let absent = "/no-such-directory-here/notes.sqlite";
        let mut args = [Value::null(); 16];
        args[PATH_ARG] = Value::text(absent);
        args[OPEN_SHARED_ARG] = Value::bool(true);

        let refused = sqlite_settings(&mut ctx, &args, nvs_db::Driver::Sqlite, true)
            .expect_err("a context that grants nothing grants this nothing either");
        released(args[PATH_ARG]);

        let Fault::Thrown(class, message) = refused else {
            panic!("a denial is catchable and is never a fatal: {refused:?}")
        };
        assert_eq!(
            class,
            ThrownClass::Runtime,
            "an operator's no to an ability a program set out to use is a \
             `RuntimeError`, so a program may degrade instead of ending"
        );
        assert!(
            message.contains("fs.read") && !message.contains("db.open"),
            "a file asks the file rule alone: {message}"
        );
        assert!(
            message.contains(absent),
            "a scoped refusal names the argument that fell outside the grant: {message}"
        );
    }

    /// A pooled connection is drawn only by a call whose approved address it leads
    /// to. The name leads to `127.0.0.1` here, where nothing listens on port 1. With
    /// a connection pooled under another address, `open` dials and fails. With one
    /// pooled under `127.0.0.1`, it returns that one and dials nothing.
    ///
    /// The pooled connection is to a SQLite file, because this test has no server
    /// and the pool does not look at the driver.
    // covers: Core\Db::open
    #[cfg_attr(miri, ignore = "SQLite is C, which Miri cannot interpret")]
    #[test]
    fn a_pooled_connection_is_drawn_only_under_the_approved_address() {
        const HOST: &str = "db.example.com";
        nvs_runtime::capability::install_resolver(|_, _| {
            Ok(vec![std::net::IpAddr::from([127, 0, 0, 1])])
        });
        let folder = nvs_repo::scratch("db-open-pooled-address");
        let file = folder.join("notes.sqlite");
        let block = nvs_config::tree::Database {
            driver: Some("sqlite".to_owned()),
            path: Some(file.to_string_lossy().into_owned()),
            ..nvs_config::tree::Database::default()
        };
        let key = settings_key(
            &[
                HOST,
                "app",
                "shop",
                "hunter2",
                nvs_db::Driver::Postgres.matrix_name(),
            ],
            Some(1),
            0,
            None,
            nvs_host::tls::PolicyView::default(),
        );
        let opened_with_one_pooled_under = |address: [u8; 4]| {
            let target = nvs_db::SqliteTarget::resolve(&block).expect("the block names a file");
            let pooled = nvs_db::sqlite::open(&target).expect("the file opens");
            let ticket = nvs_runtime::pool::Ticket::for_settings(
                key.clone(),
                Some(address.into()),
                nvs_config::db::PoolBounds::DEFAULT,
            );
            let lease = nvs_runtime::pool::admit(ticket).expect("an empty pool has a slot");
            nvs_runtime::pool::release(
                lease,
                std::time::Instant::now(),
                Box::new(nvs_db::Connection::Sqlite(pooled)),
            );

            let mut ctx = Ctx::buffered();
            ctx.set_config(crate::tests::granting(
                "[capabilities.db]\nopen = [\"db.example.com\"]\n\
                 [capabilities.net]\ninternal = [\"127.0.0.0/8\"]\n",
            ));
            let mut args = [Value::null(); 17];
            args[1 + DRIVER_ARG] = driver_value(nvs_db::Driver::Postgres);
            args[1 + HOST_ARG] = Value::text(HOST);
            args[1 + PORT_ARG] = Value::uint(1);
            args[1 + DATABASE_ARG] = Value::text("shop");
            args[1 + USER_ARG] = Value::text("app");
            args[1 + PASSWORD_ARG] = Value::text("hunter2");
            args[1 + OPEN_SHARED_ARG] = Value::bool(true);
            let answered = nvs_runtime::call(nvs_core_db_open::HELPER, &mut ctx, &args);
            for arg in args {
                released(arg);
            }
            match answered {
                Ok(connection) => {
                    released(connection);
                    Ok(())
                }
                Err(_) => Err(ctx.take_pending().unwrap_or_default()),
            }
        };

        let refused = opened_with_one_pooled_under([203, 0, 113, 7])
            .expect_err("a connection to another address was drawn");
        assert!(refused.contains("127.0.0.1:1"), "{refused}");
        assert_eq!(opened_with_one_pooled_under([127, 0, 0, 1]), Ok(()));
    }

    /// `rule:http-server/an-unsafe-or-unbounded-default-is-a-defect`: a
    /// `connect` and an `open` with no `timeout` still end. The name lookup of
    /// each is given the shipped default, and a server that accepts and then
    /// sends nothing ends each handshake at the default, on every driver.
    ///
    /// The server closes a connection after a while, so a handshake with no
    /// limit fails this case and does not hang it.
    // covers: Core\Db::connect
    // covers: Core\Db::open
    #[cfg_attr(miri, ignore = "opens a TCP socket, which Miri does not emulate")]
    #[test]
    fn an_open_with_no_timeout_ends_at_the_default() {
        use nvs_db::Driver;
        use std::time::{Duration, Instant};

        const DRIVERS: [Driver; 4] = [
            Driver::MySql,
            Driver::MariaDb,
            Driver::Postgres,
            Driver::SqlServer,
        ];
        thread_local! {
            static GIVEN: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
        }

        /// The refusal of `Core\Db::connect` for a block of `driver` at the address.
        fn connected(driver: Driver, host: &str, port: u16) -> String {
            let mut ctx = Ctx::buffered();
            ctx.set_config(crate::tests::granting(&format!(
                "[db.main]\ndriver = \"{}\"\nhost = \"{host}\"\nport = {port}\nuser = \"app\"\n\
                 password = \"hunter2\"\ndatabase = \"shop\"\n",
                driver.matrix_name()
            )));
            match open_named(&mut ctx, "main", true, None, CONNECT) {
                Err(Fault::Thrown(ThrownClass::Io, message)) => message.to_string(),
                other => panic!("a silent server is an `IOError`: {other:?}"),
            }
        }

        /// The refusal of `Core\Db::open` for the same settings.
        fn opened(driver: Driver, host: &str, port: u16) -> String {
            let mut ctx = Ctx::buffered();
            ctx.set_config(crate::tests::granting(&format!(
                "[capabilities.db]\nopen = [\"{host}\"]\n\
                 [capabilities.net]\ninternal = [\"127.0.0.0/8\"]\n"
            )));
            let mut args = [Value::null(); 17];
            args[1 + DRIVER_ARG] = driver_value(driver);
            args[1 + HOST_ARG] = Value::text(host);
            args[1 + PORT_ARG] = Value::uint(u64::from(port));
            args[1 + DATABASE_ARG] = Value::text("shop");
            args[1 + USER_ARG] = Value::text("app");
            args[1 + PASSWORD_ARG] = Value::text("hunter2");
            args[1 + OPEN_SHARED_ARG] = Value::bool(true);
            nvs_runtime::call(nvs_core_db_open::HELPER, &mut ctx, &args)
                .expect_err("nothing answers there");
            for arg in args {
                released(arg);
            }
            ctx.take_pending().unwrap_or_default().into_owned()
        }

        // 1. The lookup.
        nvs_runtime::capability::install_resolver(|_, until| {
            GIVEN.set(until);
            Err(std::io::ErrorKind::NotFound.into())
        });
        let whole = nvs_config::defaults::DB_CONNECT_TIMEOUT;
        for looked_up in [connected, opened] {
            let began = Instant::now();
            looked_up(Driver::Postgres, "db.example.com", 1);
            let until = GIVEN.take().expect("the lookup was given no limit");
            assert!(until >= began + whole && until <= Instant::now() + whole);
        }

        // 2. The handshake.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("the OS refused a port");
        let port = listener
            .local_addr()
            .expect("a bound listener has an address")
            .port();
        let server = std::thread::spawn(move || {
            let mut left_first = 0;
            for _ in 0..DRIVERS.len() * 2 {
                let (mut stream, _) = listener.accept().expect("the connect was never accepted");
                stream
                    .set_read_timeout(Some(Duration::from_secs(20)))
                    .expect("a connected stream takes a read timeout");
                let mut sink = [0_u8; 512];
                let ended = loop {
                    match std::io::Read::read(&mut stream, &mut sink) {
                        Ok(read) if read > 0 => {}
                        ended => break ended,
                    }
                };
                // Windows and Unix name a passed read timeout differently. Every other
                // end is the client's.
                left_first += usize::from(!matches!(
                    ended.map_err(|err| err.kind()),
                    Err(std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock)
                ));
            }
            left_first
        });
        CONNECT_LIMIT.set(Duration::from_millis(50));
        for driver in DRIVERS {
            for refused in [
                connected(driver, "127.0.0.1", port),
                opened(driver, "127.0.0.1", port),
            ] {
                assert!(refused.contains("did not open"), "{driver:?}: {refused}");
            }
        }
        assert_eq!(
            server.join().expect("the server thread"),
            DRIVERS.len() * 2,
            "a handshake waited for the server and not for its own limit"
        );
    }

    /// A context for server work in `folder`, with nothing written under
    /// `[capabilities]`.
    fn serving_in(folder: &std::path::Path) -> Ctx {
        let mut ctx = Ctx::buffered();
        ctx.set_config(crate::tests::granting(""));
        ctx.set_run_kind(nvs_runtime::RunKind::Job);
        ctx.set_app_folder(std::sync::Arc::from(folder));
        ctx
    }

    /// With `pool = false` no `max` bounds a block, so a served request that
    /// opens connections with `shared: false` stops at its share of the
    /// process's descriptors.
    // covers: Core\Db::connect
    #[cfg_attr(
        miri,
        ignore = "reads a limit with `getrlimit`, which Miri does not emulate"
    )]
    #[test]
    fn a_block_with_no_pool_stops_at_the_requests_share() {
        #[derive(Debug)]
        struct Opened;

        impl nvs_runtime::HeldConnection for Opened {
            fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
                self
            }

            fn into_any(self: Box<Self>) -> Box<dyn std::any::Any> {
                self
            }
        }

        let mut ctx = Ctx::buffered();
        ctx.set_config(crate::tests::granting(
            "[db]\npool = false\n[db.notes]\ndriver = \"sqlite\"\npath = \":memory:\"\n",
        ));
        ctx.set_run_kind(nvs_runtime::RunKind::Job);
        open_named(&mut ctx, "notes", false, None, CONNECT).expect("the share has room");
        while ctx.room_for_handle(CONNECT).is_ok() {
            ctx.hold_open_connection(None, None, Box::new(Opened));
        }
        let refused = open_named(&mut ctx, "notes", false, None, CONNECT);
        let Err(Fault::Thrown(ThrownClass::Io, message)) = refused else {
            panic!("a full share is an `IOError`: {refused:?}");
        };
        assert!(message.contains("one request may have"), "{message}");
    }

    /// `rule:core-classes/db-capabilities`' SQLite defaults. `:memory:` and the
    /// empty path need no grant in server work. A file in the app folder opens
    /// read-only there, a file outside it is refused naming `fs.read`, and a
    /// CLI run opens the same file read-write. A `file:` URI is refused in
    /// both, whatever is granted.
    // covers: Core\Db::open
    #[test]
    fn a_sqlite_file_asks_the_file_rule_and_opens_read_only_where_it_is_not_writable() {
        let app = nvs_repo::scratch("db-open-app");
        use nvs_config::resolve::Files as _;
        let canonical = |dir: &std::path::Path| {
            nvs_config::resolve::Disk
                .canonical(dir)
                .expect("the scratch folder exists")
        };
        let app_dir = canonical(&app);
        let outside = nvs_repo::scratch("db-open-outside");
        let outside_dir = canonical(&outside);
        let inside = app_dir.join("notes.sqlite");
        std::fs::write(&inside, b"").expect("the case writes its database file");
        let elsewhere = outside_dir.join("notes.sqlite");
        std::fs::write(&elsewhere, b"").expect("the case writes its database file");

        let read_only = |ctx: &Ctx, path: &str| sqlite_file(ctx, path, true).map(|(_, only)| only);

        let server = serving_in(&app_dir);
        for private in ["", ":memory:"] {
            assert!(
                matches!(read_only(&server, private), Ok(false)),
                "`{private}` needs no grant"
            );
        }
        assert!(
            matches!(read_only(&server, &inside.to_string_lossy()), Ok(true)),
            "a file in the app folder is read and not written"
        );
        let Err(Fault::Thrown(_, message)) = read_only(&server, &elsewhere.to_string_lossy())
        else {
            panic!("a file outside the app folder is refused");
        };
        assert!(message.contains("fs.read"), "{message}");
        let Err(Fault::Thrown(_, message)) = read_only(&server, "file:notes.sqlite?mode=rwc")
        else {
            panic!("a URI opened in server work");
        };
        assert!(message.contains("file:"), "{message}");

        let mut cli = Ctx::buffered();
        cli.set_config(crate::tests::granting(""));
        cli.set_app_folder(std::sync::Arc::from(app_dir.as_path()));
        assert!(
            matches!(read_only(&cli, &elsewhere.to_string_lossy()), Ok(false)),
            "a CLI run reads and writes any file"
        );
        assert!(
            matches!(
                sqlite_file(&cli, &elsewhere.to_string_lossy(), false),
                Ok((_, true))
            ),
            "a namespace without `fs.write` only reads it"
        );
        // Every grant is there, and a URI is still refused: SQLite would decode
        // `%2E%2E` and open a file the grant was never asked about.
        for uri in [
            "file:/../data/%2E%2E/%2E%2E/escaped.sqlite",
            "file:notes?mode=memory&cache=shared",
            "file::memory:",
        ] {
            assert!(
                matches!(read_only(&cli, uri), Err(Fault::Thrown(..))),
                "`{uri}` opened under every grant"
            );
        }
    }

    /// `Core\Db::inList` carries the caller's own array and retains it, rather
    /// than copying the values into a marker of its own — which is what makes a
    /// list of a thousand ids cost one reference and not a second array, as
    /// [`nvs_core_db_in_list`]'s own doc states.
    ///
    /// **Only Rust can ask this.** An array is a value with copy-on-write
    /// storage, so a program is answered identically whether the marker shares
    /// the caller's allocation or holds a copy of it: no `.nvst` case can see
    /// which one happened, and a copy would only show up as the page of memory
    /// it costs under a list long enough to matter.
    ///
    /// The count is asserted on both sides of the release, because a member
    /// that retained without the carrier ever giving the reference back reads
    /// exactly like this one until the marker is dropped.
    // covers: Core\Db::inList
    #[test]
    fn a_marker_carries_the_callers_own_array_rather_than_a_copy_of_it() {
        let mut ctx = Ctx::buffered();
        let mut list = nvs_runtime::NvsArray::new();
        for id in 0..1000i64 {
            list.append(Value::int(id));
        }
        let values = Value::array(list);
        let array = values
            .array_ptr()
            .expect("the argument this built is an array");

        #[expect(
            unsafe_code,
            reason = "this frame owns the one reference the array was built with, \
                      so it is live for the whole test"
        )]
        let before = unsafe { nvs_runtime::NvsArray::refcount_of(array) };

        let marker = nvs_runtime::call(super::nvs_core_db_in_list::HELPER, &mut ctx, &[values])
            .expect("a run of a thousand ids is a run the member accepts");
        let carried = crate::instance::slot(
            marker.obj_ptr().expect("an `InList` is an object"),
            VALUES_AT,
        );
        assert_eq!(
            carried.array_ptr(),
            Some(array),
            "the marker carries the array it was given and not a copy of it"
        );

        #[expect(
            unsafe_code,
            reason = "the array is still this frame's, and the marker holds a \
                      second reference to it"
        )]
        let held = unsafe { nvs_runtime::NvsArray::refcount_of(array) };
        assert_eq!(
            held,
            before + 1,
            "the marker outlives the call, so the member retained before it \
             answered"
        );

        #[expect(
            unsafe_code,
            reason = "this frame owns the marker it was answered and the array it \
                      built, and releases each exactly once"
        )]
        unsafe {
            drop(nvs_runtime::OwnedValue::from_raw(marker));
            assert_eq!(
                nvs_runtime::NvsArray::refcount_of(array),
                before,
                "dropping the marker gives back exactly the one reference it \
                 took, so a request marking a list per row neither leaks the \
                 lists nor frees one the caller is still holding"
            );
            drop(nvs_runtime::OwnedValue::from_raw(values));
        }
    }

    /// `Core\Db::connect` asks its grant **before** it reads any configuration,
    /// so a program with no grant learns nothing about which blocks a deployment
    /// wrote — [`nvs_core_db_connect`]'s own doc, asserted as the pair it is.
    ///
    /// **Only Rust can ask this.** Which names a program may open is written in
    /// `nvs.toml`, and one program runs under one deployment: separating
    /// *refused because the grant is missing* from *refused because the block is
    /// missing* takes two deployments asked about one name, which is two runs of
    /// the same program and no assertion a `.nvst` case can make.
    ///
    /// The ungranted context holds `[db.notes]` and no `[db.absent]`, and both
    /// names are refused by the same sentence with only the name in it moved.
    /// Then the granted context is asked about the absent name and answers a
    /// different sentence, so the first half is the *order* the two questions
    /// are asked in rather than a reader nothing ever reaches.
    // covers: Core\Db::connect
    #[test]
    fn an_ungranted_connect_says_the_same_thing_for_a_written_block_and_an_absent_one() {
        const WRITTEN: &str = "[db.notes]\ndriver = \"sqlite\"\npath = \":memory:\"\n";

        let refusal = |config: &str, name: &str| -> String {
            let mut ctx = Ctx::buffered();
            ctx.set_config(crate::tests::granting(config));
            let args = [Value::text(name), Value::bool(true), Value::null()];
            let answered = nvs_runtime::call(super::nvs_core_db_connect::HELPER, &mut ctx, &args);
            released(args[0]);
            assert!(
                answered.is_err(),
                "no name asked for here reaches a connection at all"
            );
            ctx.take_pending()
                .expect("a refusal is a throw, and it carries a sentence")
                .into_owned()
        };

        let written = refusal(WRITTEN, "notes");
        let absent = refusal(WRITTEN, "absent");
        assert_eq!(
            written.replace("notes", "<the name>"),
            absent.replace("absent", "<the name>"),
            "a deployment that granted nothing answers one sentence for both \
             names, so a refusal says nothing about which blocks it holds"
        );
        assert!(
            written.contains("db.connect"),
            "and that sentence is the grant's own: {written}"
        );

        // The same missing name on a deployment that granted it. The
        // configuration is read this time, which is what makes the two refusals
        // above an ordering rather than a reader nothing reaches.
        let told = refusal("[capabilities.db]\nconnect = [\"absent\"]\n", "absent");
        assert!(
            told.contains("[db.absent]"),
            "a granted program is told the block is what is missing: {told}"
        );
    }

    /// `Core\Db\Connection::isOpen` is the one member a
    /// released connection still answers, asserted as the **contrast** that
    /// makes it worth declaring: the same handle, the same empty table, and two
    /// different outcomes.
    ///
    /// A handle whose key the request's table does not hold is what a closed
    /// connection is — [`nvs_runtime::Ctx::open_connection_mut`] is where
    /// `close` removed it — so a fresh context and a handle built over any key
    /// is that state exactly. `driver` needs the connection and throws for it;
    /// `isOpen` needs only the key and answers `false`, which is what lets a
    /// caller test a connection without catching an error.
    ///
    /// The `true` half is one filed connection away and no `-p nvs-stdlib` test
    /// can file one, because this crate cannot build an `nvs_db::Connection` at
    /// all — the playbook's own bullet owns why, and
    /// `docs/examples/core/Db-Connection/isOpen/` is where both answers are run.
    // covers: Core\Db\Connection::isOpen
    #[test]
    fn a_connection_the_request_no_longer_holds_answers_false_where_every_other_member_throws() {
        let mut ctx = Ctx::buffered();
        let handle = crate::instance::build(&CONNECTION, [Value::uint(7), Value::text("notes")]);

        let open = nvs_runtime::call(nvs_core_db_connection_is_open::HELPER, &mut ctx, &[handle])
            .expect("`isOpen` answers rather than throwing");
        assert_eq!(
            open.as_bool(),
            Some(false),
            "a handle the request's table does not hold read as open"
        );

        // And the member beside it, on the same handle: it wants the connection
        // itself, so the answer is the `LogicError` every other member gives.
        let refused =
            nvs_runtime::call(nvs_core_db_connection_driver::HELPER, &mut ctx, &[handle]).is_err();
        assert!(
            refused && ctx.take_pending().is_some(),
            "a member needing the connection answered for a handle that names none"
        );

        // Asked again after that refusal, which is the sequence a cleanup step
        // runs: the second reading is the first one.
        let again = nvs_runtime::call(nvs_core_db_connection_is_open::HELPER, &mut ctx, &[handle])
            .expect("`isOpen` answers rather than throwing");
        assert_eq!(
            again.as_bool(),
            Some(false),
            "the answer moved under a throw that did not touch the table"
        );

        #[expect(
            unsafe_code,
            reason = "the handle released here is the one this frame built, and \
                      nothing else holds it"
        )]
        drop(unsafe { nvs_runtime::OwnedValue::from_raw(handle) });
    }

    fn connect_main(ctx: &mut Ctx) -> String {
        crate::tests::silent::refusal(open_named(ctx, "main", false, None, CONNECT))
    }

    /// A block's written `max` and `acquire` are the ones a `connect` is held to.
    // covers: Core\Db::connect
    #[cfg_attr(miri, ignore = "opens a TCP socket, which Miri does not emulate")]
    #[test]
    fn a_connect_past_the_written_max_is_refused_at_the_written_acquire() {
        crate::tests::silent::refused_at_the_max(connect_main, |port| {
            format!(
                "[db.main]\ndriver = \"postgres\"\nhost = \"127.0.0.1\"\nport = {port}\n\
                 user = \"app\"\npassword = \"pw\"\ndatabase = \"app\"\n\
                 [db.main.pool]\nmax = 1\nidle = 1\nacquire = \"50ms\"\n"
            )
        });
    }
}
