//! `Core\Ldap`'s connections: a `[ldap.<name>]` block opened under `ldap.connect`, a program's settings opened under `ldap.open`, and the pool a block's connections return to
//!
//! `crates/nvs-ldap` is the wire this module drives.
//! What lives here is the half that reads configuration and grants, which that
//! crate never does: its [`nvs_ldap::Endpoint`] arrives with the address
//! already resolved and the cleartext answer already given.
//!
//! **[`connect`] and [`open`] differ in who wrote the address**, as
//! `rule:core-classes/db-capabilities` splits `Core\Db`'s two. A block's URLs
//! are the operator's, granted by name under `ldap.connect`, and resolved with
//! no address policy in front of them. A settings URL is the program's: its host
//! is asked of `ldap.open` and its address of `rule:security/net-address-policy`
//! before anything is dialled. Both ask `ldap.cleartext` about the host when
//! `tls` is `"none"`, and [`nvs_ldap::Connection::open`] refuses the dial without
//! that answer.
//!
//! **A block's URL list fails over in order**
//! (`rule:core-classes/ldap-capabilities`), and so does every
//! address one URL's host resolves to. A server that does not answer, or whose
//! TLS handshake fails, moves the walk to the next address or URL. A
//! server that answers and refuses the bind stops it, because the next server
//! would refuse the same credentials and the walk would only add to the
//! account's lockout count.
//!
//! **A block's connection is pooled and stays bound as the block**
//! (`rule:security/ldap-pool-is-bound-as-its-block`). Nothing here rebinds a
//! connection, so the identity a pooled one carries is the block's `user` for
//! its whole life. LDAP keeps no other session state a program can set, so the
//! release gate is [`nvs_ldap::Connection::is_settled`]: a connection with an
//! operation still outstanding is closed at teardown rather than pooled. The
//! pool key is `rule:security/db-pool-reset-is-a-boundary`'s generation-scoped
//! block key under an `ldap:` prefix, and a pooled entry is downcast to
//! [`Held`] before it is reused, so a `Core\Db` connection can never come back
//! from an LDAP key. An `open` connection is not pooled and closes with the
//! request.
//!
//! **A login is checked on a connection of its own.** [`authenticate`] dials
//! the server the receiver reached, the block's URL list or the address
//! `open` pinned, binds as the login and closes the connection, so the
//! receiver never changes identity. Every `InvalidCredentials` it throws has
//! one message, because AD's diagnostic would say whether the account
//! exists. Each login pays one TCP and TLS handshake and holds nothing after
//! it returns.
//!
//! **A search is an [`Entries`] the program owns**
//! (`rule:core-classes/ldap-search-pages-and-never-follows-a-referral`): the key of
//! the connection it runs on and an [`nvs_ldap::Cursor`] holding one page. The
//! first page is read by [`search`] itself, so a base that does not exist or a
//! filter the server refuses throws at the call. Every later page is read
//! when the loop reaches it. A size or time limit the server hit throws, and
//! the page it came with is dropped. A connection released with a search still
//! paging is not settled, so it is closed and not pooled. [`read`] is a
//! base-scope search that returns `None` for `noSuchObject`.
//!
//! **A Novis program's search is parked on its connection.** An object slot
//! holds a `Value`, so [`Entries::park`] moves the cursor into [`Held`] under
//! an id, and `Ldap\Entries` carries the connection's key and that id. [`step`]
//! reads the next entry, and a search leaves [`Held`] at its last entry or its
//! first failure. At its last entry [`Step::Ended`] hands back its
//! continuation references, which `Ldap\Entries` keeps for `references()`,
//! and its sync cookie, which `Ldap\Changes` keeps for `cookie()`,
//! so nothing of a finished search stays on a pooled connection. One the program stops reading stays until the request ends,
//! and a pooled connection drops what is left before it is reused. `search.rs`
//! is the Novis half: the helpers for `Ldap\Connection`, `Ldap\Entries`,
//! `Ldap\Entry` and `Ldap\Filter`. `write.rs` is the writing half: `add`,
//! `modify`, `delete`, `rename` and `Ldap\Change`.
//!
//! **The schema is read once per pool** (`rule:core-classes/ldap-value-types`).
//! [`schema`] reads it with [`nvs_ldap::schema::read`] the first time a
//! connection needs it, and keeps it for the block's pool on this core, keyed
//! by the block's name and with the configuration it was read under
//! ([`read_schema`]), so a reload that repoints the block reads it again and
//! replaces it.
//! It is immutable after: every connection of the pool shares the one
//! [`nvs_ldap::Schema`]. An `open` connection has no pool and keeps the
//! schema it read for its own life.
//!
//! **What it spends:** one socket and one TLS session per connection a request
//! holds, and up to the block's `pool.idle` of them per core between requests.
//! A search holds one page of up to [`PAGE_SIZE`] entries by default, per
//! search a request has open, and an `Ldap\Entry` holds its attributes' values
//! for as long as the program keeps it, a ranged attribute merged whole. One
//! schema per block per core, a map of every attribute type's names to its
//! syntax, which is O(blocks) and not O(requests).
//!
//! **Every failure the directory or the wire reports is one `Ldap\LdapError`**
//! (`rule:core-classes/ldap-error`), built by [`fault_of`]: `$kind` is the [`ERROR_KIND`] case
//! [`nvs_ldap::Kind`] names, and `$code` is the LDAP result code, or `null`
//! where no server sent one. A pool with no free slot is an `IOError` and a
//! malformed URL or DN is the program's own `LogicError` or `RuntimeError`, as
//! for `Core\Db`. No message carries a password.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use nvs_config::Cap;
use nvs_config::capability::Scope;
use nvs_config::snapshot::Snapshot;
use nvs_host::tls::CallPolicy;
use nvs_runtime::{Ctx, Fault, Tag, ThrownClass, Value};

use crate::http::text_copy_of;

mod dn;
mod flags;
mod registry;
mod search;
mod sid;
mod value;
mod write;

pub(crate) use self::registry::*;
pub(crate) use self::search::{
    CHANGES_ADVANCE_SYMBOL, CHANGES_CURRENT_SYMBOL, CHANGES_ITERATE_SYMBOL, ENTRIES_ADVANCE_SYMBOL,
    ENTRIES_CURRENT_SYMBOL, ENTRIES_ITERATE_SYMBOL,
};
pub use self::write::{
    ADD, CHANGE_PASSWORD, COMPARE, DELETE, MODIFY, RENAME, SET_PASSWORD, add, change_password,
    compare, delete, modify, rename, set_password,
};

/// `Core\Ldap::connect`, as its refusals spell it.
pub const CONNECT: &str = r"Core\Ldap::connect";

/// `Core\Ldap::open`, as its refusals spell it.
pub const OPEN: &str = r"Core\Ldap::open";

/// `Core\Ldap\Connection::whoami`, as its refusals spell it.
pub const WHOAMI: &str = r"Core\Ldap\Connection::whoami";

/// `Core\Ldap\Connection::authenticate`, as its refusals spell it.
pub const AUTHENTICATE: &str = r"Core\Ldap\Connection::authenticate";

/// `Core\Ldap\Connection::search`, as its refusals spell it.
pub const SEARCH: &str = r"Core\Ldap\Connection::search";

/// `Core\Ldap\Connection::read`, as its refusals spell it.
pub const READ: &str = r"Core\Ldap\Connection::read";

/// `Core\Ldap\Connection::searchChanges`, as its refusals spell it.
pub const CHANGES: &str = r"Core\Ldap\Connection::searchChanges";

/// `Core\Ldap\Entries`, as a failure reading its next page spells it.
pub const ENTRIES_MEMBER: &str = r"Core\Ldap\Entries";

/// `Core\Ldap\Changes`, as a failure reading its next answer spells it.
pub const CHANGES_MEMBER: &str = r"Core\Ldap\Changes";

/// How many entries one page of a search holds when the program does not say.
pub const PAGE_SIZE: u32 = 1000;

/// One open LDAP connection, as a request holds it and the pool keeps it.
#[derive(Debug)]
pub struct Held {
    /// The connection, bound as whoever opened it.
    conn: nvs_ldap::Connection,
    /// How long one operation on it may take.
    timeout: Duration,
    /// The block's `base`, where a search that names none starts, or `None`
    /// for a connection `open` made.
    base: Option<String>,
    /// The searches a program is reading on this connection, by the id its
    /// `Ldap\Entries` carries. A search leaves when its last entry is read.
    searches: BTreeMap<u64, nvs_ldap::Cursor>,
    /// The id the next parked search gets.
    next_search: u64,
    /// The block's name and the configuration it was opened under, or `None`
    /// for a connection `open` made, which has no pool.
    pool: Option<(String, Weak<Snapshot>)>,
    /// The schema, once [`schema`] has read or found it for this connection.
    schema: Option<Arc<nvs_ldap::Schema>>,
    /// The server a connection `open` made was dialled at, which
    /// [`authenticate`] dials again, or `None` for a block's connection, which
    /// dials the block's URL list.
    redial: Option<Arc<Redial>>,
}

/// Where [`open`] dialled a connection: the URL, the one address its host was
/// pinned to, how it encrypts, and the TLS policy its options were judged to.
/// A login shares it, so it copies no certificate text.
#[derive(Debug)]
struct Redial {
    url: nvs_ldap::Url,
    address: SocketAddr,
    tls: nvs_config::ldap::Tls,
    cleartext: bool,
    policy: CallPolicy,
}

/// A schema, and the configuration it was read under.
type ReadSchema = (Weak<Snapshot>, Arc<nvs_ldap::Schema>);

thread_local! {
    /// The schema each block's pool on this core has read, by the block's
    /// name, with the configuration it was read under.
    static SCHEMAS: RefCell<HashMap<String, ReadSchema>> = RefCell::new(HashMap::new());
}

/// The schema this core read for `block` under `generation`, or `None` when it
/// read none or read it under another configuration.
///
/// A block's name says which server it is only within one configuration, so
/// the two configurations are compared, by address. The kept [`Weak`] makes
/// that safe: while it exists, no later configuration can be at the address.
///
/// **What it spends:** the empty allocation of a replaced configuration, per
/// block per core, until the block's next schema replaces it. What the
/// configuration contained, its passwords included, is freed.
fn read_schema(block: &str, generation: &Weak<Snapshot>) -> Option<Arc<nvs_ldap::Schema>> {
    SCHEMAS.with_borrow(|schemas| {
        schemas
            .get(block)
            .filter(|(read_under, _)| read_under.ptr_eq(generation))
            .map(|(_, schema)| Arc::clone(schema))
    })
}

/// Keeps `schema` as what [`read_schema`] finds for `block` under `generation`,
/// in place of the one an earlier configuration left.
fn keep_schema(block: &str, generation: &Weak<Snapshot>, schema: &Arc<nvs_ldap::Schema>) {
    SCHEMAS.with_borrow_mut(|schemas| {
        schemas.insert(
            block.to_owned(),
            (Weak::clone(generation), Arc::clone(schema)),
        );
    });
}

impl Held {
    /// A connection just opened, with nothing parked on it.
    fn new(conn: nvs_ldap::Connection, timeout: Duration) -> Self {
        Self {
            conn,
            timeout,
            base: None,
            searches: BTreeMap::new(),
            next_search: 0,
            pool: None,
            schema: None,
            redial: None,
        }
    }

    /// The connection, with a fresh deadline filed for the operation about to run.
    fn ready(&mut self) -> &mut nvs_ldap::Connection {
        self.conn.set_deadline(Some(self.until()));
        &mut self.conn
    }

    /// When an operation starting now ends: `timeout` from now. The scheduler
    /// ends its park at the request's wall deadline if that is sooner
    /// (`rule:errors/on-limit`).
    fn until(&self) -> Instant {
        Instant::now() + self.timeout
    }

    /// What the search parked under `id` reads next. A search that ended, or
    /// failed, is no longer parked.
    fn advance(&mut self, id: u64) -> Result<Step, nvs_ldap::Error> {
        let until = self.until();
        let Some(cursor) = self.searches.get_mut(&id) else {
            return Ok(Step::Gone);
        };
        self.conn.set_deadline(Some(until));
        let next = cursor.next(&mut self.conn);
        if let Some(Ok(entry)) = next {
            return Ok(Step::Entry(entry));
        }
        let ended = self.searches.remove(&id);
        match next {
            Some(Err(error)) => Err(error),
            _ => {
                let (urls, cookie) = ended.map(nvs_ldap::Cursor::into_ended).unwrap_or_default();
                Ok(Step::Ended(urls, cookie))
            }
        }
    }

    /// The cookie of the sync parked under `id`, or `None` when no search is
    /// parked under it.
    fn cookie(&self, id: u64) -> Option<&[u8]> {
        self.searches.get(&id).map(nvs_ldap::Cursor::cookie)
    }

    /// The continuation references the search parked under `id` returned so
    /// far, or `None` when no search is parked under it.
    fn references(&self, id: u64) -> Option<&[String]> {
        self.searches.get(&id).map(nvs_ldap::Cursor::references)
    }
}

impl nvs_runtime::HeldConnection for Held {
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn into_any(self: Box<Self>) -> Box<dyn std::any::Any> {
        self
    }

    /// `rule:security/ldap-pool-is-bound-as-its-block`'s release gate: every
    /// operation started on the connection has finished.
    fn is_poolable(&self) -> bool {
        self.conn.is_settled()
    }

    /// The searches go too. One the request left unread holds no page the
    /// server is still sending, or the connection would not be poolable, and its
    /// id belongs to an `Ldap\Entries` that request freed.
    fn free_spare_room(&mut self) {
        self.searches.clear();
        self.conn.free_spare_room();
    }
}

/// What `Core\Ldap::open` dials: the fields of `Ldap\Settings` that decide the
/// connection, already read out of the program's value.
#[derive(Clone, Copy, Debug)]
pub struct Settings<'a> {
    /// One `ldap://` or `ldaps://` URL.
    pub url: &'a str,
    /// The bind name, or `None` for an anonymous session that never binds.
    pub user: Option<&'a str>,
    /// The bind password. A `user` with an empty one is refused before anything is sent.
    pub password: &'a [u8],
    /// `Required`, or `None` for a host on `[capabilities.ldap] cleartext`.
    pub tls: nvs_config::ldap::Tls,
    /// How long one operation may take, or `None` for [`nvs_config::ldap::DEFAULT_TIMEOUT`].
    pub timeout: Option<Duration>,
    /// Where a search that names no base starts, or `None` for none.
    pub base: Option<&'a str>,
}

/// The `Ldap\LdapError` an LDAP failure becomes, worded for `member`.
#[must_use]
pub fn fault_of(member: &str, error: &nvs_ldap::Error) -> Fault {
    let message = format!("{member}: {}: {}", error.kind().name(), error.message());
    ldap_error(message, error)
}

/// An empty list with room for `count` items, once the request can afford it.
///
/// # Errors
///
/// [`nvs_runtime::affordable`]'s.
fn list_for<T>(count: usize, member: &str) -> Result<Vec<T>, Fault> {
    nvs_runtime::affordable(count.checked_mul(size_of::<T>()), member)?;
    Ok(Vec::with_capacity(count))
}

/// The `Ldap\LdapError` a refused login becomes, worded for `member`. Every
/// `InvalidCredentials` has the one message, because AD's diagnostic says
/// `data 525` for an account that does not exist and `data 52e` for a wrong
/// password, and a message that kept it would tell the two apart.
fn login_fault(member: &str, error: &nvs_ldap::Error) -> Fault {
    if error.kind() == nvs_ldap::Kind::InvalidCredentials {
        let message = format!(
            "{member}: InvalidCredentials: the server did not accept this login and password"
        );
        return ldap_error(message, error);
    }
    fault_of(member, error)
}

/// [`fault_of`] for a dial to `host` and `port` that failed. A failed TLS connection says what
/// happened and who can fix it (`crate::tls_fix`).
fn dial_fault(
    member: &str,
    error: &nvs_ldap::Error,
    (host, port): (&str, u16),
    fix: crate::tls_fix::Settings<'_>,
) -> Fault {
    let Some(diagnosis) = error.diagnosis() else {
        return fault_of(member, error);
    };
    let message = format!(
        "{member}: {}: {}",
        error.kind().name(),
        crate::tls_fix::failure(diagnosis, host, port, fix),
    );
    ldap_error(message, error)
}

/// An `Ldap\LdapError` with `message`, carrying `error`'s kind and, where a
/// server sent one, its result code. A code the client found itself leaves
/// `$code` unwritten, and an unwritten slot reads `null`.
fn ldap_error(message: String, error: &nvs_ldap::Error) -> Fault {
    let mut slots = vec![(nvs_runtime::LDAP_KIND_SLOT, error_kind_value(error.kind()))];
    if let Some(code) = error.code() {
        slots.push((nvs_runtime::LDAP_CODE_SLOT, Value::int(i64::from(code))));
    }
    #[expect(
        unsafe_code,
        reason = "a case of the error's own kind enum for `kind`, the one slot that is not \
                  `?T`, and an `int` for `code`"
    )]
    unsafe {
        Fault::thrown_with_slots(ThrownClass::LdapError, message, slots)
    }
}

/// An [`nvs_ldap::Kind`] as the [`ERROR_KIND`] case a program matches on,
/// which at runtime is that case's ordinal under the enum tag
/// (`rule:enums/representation`). The two enums are joined by name,
/// and `every_ldap_kind_names_a_registered_case` makes the `expect` unreachable.
pub(crate) fn error_kind_value(kind: nvs_ldap::Kind) -> Value {
    let (_, ordinal) = ERROR_KIND
        .cases
        .iter()
        .find(|(name, _)| *name == kind.name())
        .expect("every `nvs_ldap::Kind` names a case `ERROR_KIND` registers");
    Value::enum_int(*ordinal)
}

/// Whether `error` is the server refusing the credentials, which stops a
/// block's URL walk rather than moving it on. A failed TLS connection, a
/// StartTLS the server did not start included, moves it on, and the last one
/// is worded by `crate::tls_fix`.
fn refused_the_bind(error: &nvs_ldap::Error) -> bool {
    error.diagnosis().is_none()
        && !matches!(
            error.kind(),
            nvs_ldap::Kind::Unavailable | nvs_ldap::Kind::Timeout
        )
}

/// The block's `tls` as the wire crate spells it.
fn wire_tls(tls: nvs_config::ldap::Tls) -> nvs_ldap::Tls {
    match tls {
        nvs_config::ldap::Tls::Required => nvs_ldap::Tls::Required,
        nvs_config::ldap::Tls::None => nvs_ldap::Tls::None,
    }
}

/// Whether `ldap.cleartext` grants `host`, asked only where the connection says `tls = "none"`.
fn cleartext_granted(ctx: &Ctx, tls: nvs_config::ldap::Tls, host: &str) -> bool {
    tls == nvs_config::ldap::Tls::None
        && nvs_runtime::capability::granted(ctx, Cap::LdapCleartext, Scope::Host(host))
}

/// The name of an `[ldap.<name>]` block's pool for this request: `memo`, a hash of `policy`, and
/// for a block with `tls = "none"` whether `ldap.cleartext` grants the host of each URL.
///
/// The policy is in it, so a connection opened under a relaxation never serves one that verifies
/// (`rule:security/tls-trust-is-relaxed-only-under-a-host-grant`).
///
/// The grants are in it because two requests of one configuration can have different ones:
/// `grants:` narrows a spawned isolate, and an `[[app]]` block has its own. A kept connection
/// without TLS therefore serves only a request that may open it itself
/// (`rule:security/ldap-cleartext-bind-is-granted-per-host`).
///
/// **What it spends:** for a block without TLS alone, one question per URL per `connect`, and a
/// pool per core for each different set of answers.
fn pool_name(
    ctx: &Ctx,
    memo: &str,
    block: &nvs_config::tree::LdapDirectory,
    policy: &CallPolicy,
) -> String {
    let mut named = format!("{memo}:{:016x}", policy.fingerprint());
    let tls = nvs_config::ldap::tls_of(block);
    if tls == nvs_config::ldap::Tls::None {
        named.push(':');
        for written in nvs_config::ldap::urls_of(block) {
            let granted = nvs_ldap::Url::parse(written)
                .is_some_and(|url| cleartext_granted(ctx, tls, &url.host));
            named.push(if granted { '1' } else { '0' });
        }
    }
    named
}

/// The TLS policy an `[ldap.<name>]` block's keys describe: its `tls_ca_file`
/// as the bundle, and the relaxations boot already checked against their grants.
fn block_policy(block: &nvs_config::tree::LdapDirectory) -> CallPolicy {
    nvs_db::sql::block_policy(&nvs_db::sql::BlockTls {
        ca_file: block.tls_ca_file.as_deref(),
        pin: block.tls_pin.as_ref(),
        verify_host: block.tls_verify_host,
        verify: block.tls_verify,
        min_version: block.tls_min_version.as_deref(),
    })
}

/// Dials `url` at `address` under `policy` and binds as `user`, or not at all
/// for an anonymous session.
///
/// The connect ends at the settings' `timeout`. The scheduler ends its park at
/// the request's wall deadline if that comes first (`rule:errors/on-limit`).
fn dial(
    url: &nvs_ldap::Url,
    address: SocketAddr,
    settings: &Settings<'_>,
    policy: &CallPolicy,
    cleartext: bool,
    until: Instant,
) -> Result<Held, nvs_ldap::Error> {
    let mut conn = nvs_ldap::Connection::open(&nvs_ldap::Endpoint {
        url,
        address,
        tls: wire_tls(settings.tls),
        policy,
        cleartext_granted: cleartext,
        deadline: Some(until),
    })?;
    if let Some(user) = settings.user {
        conn.bind(user, settings.password)?;
    }
    Ok(Held::new(conn, wait_of(settings)))
}

/// `settings`' `timeout`, or the default a program that wrote none gets.
fn wait_of(settings: &Settings<'_>) -> Duration {
    settings
        .timeout
        .unwrap_or(nvs_config::ldap::DEFAULT_TIMEOUT)
}

/// `Core\Ldap::connect`'s body: opens `[ldap.<name>]` for this request, or
/// returns the connection this request already holds under that name, and
/// returns the key it is held under.
///
/// The grant is asked before the configuration is read, so a program with no
/// grant learns nothing about which blocks exist. The block is read from the
/// boot snapshot, which no program can write to.
///
/// # Errors
///
/// A `RuntimeError` for a name outside `ldap.connect` and for a name with no
/// block. An `Ldap\LdapError` for a bind the server refused, and for a block
/// whose URLs did not answer, naming the last failure. An `IOError` when the
/// pool's `max` is reached and no slot frees within the block's `timeout`.
pub fn connect(ctx: &mut Ctx, name: &str) -> Result<u64, Fault> {
    nvs_runtime::capability::require(ctx, Cap::LdapConnect, Scope::Name(name), CONNECT)?;
    nvs_runtime::affordable(Some(name.len().saturating_mul(3)), CONNECT)?;
    let memo = format!("ldap:{name}");
    if let Some(key) = ctx.memoized_connection(&memo) {
        return Ok(key);
    }

    let snapshot = ctx
        .config()
        .map(|config| Arc::clone(config.snapshot()))
        .ok_or_else(|| {
            Fault::thrown(format!(
                "{CONNECT}: this program is running with no configuration, so there is no \
                 `[ldap.{name}]` block to open",
                name = nvs_runtime::quoted(name)
            ))
        })?;
    let block = snapshot.config.ldap.get(name).ok_or_else(|| {
        Fault::thrown(format!(
            "{CONNECT}: nothing sets `[ldap.{name}]` up, so the name resolves to no block",
            name = nvs_runtime::quoted(name)
        ))
    })?;
    // `nvs_config::ldap::validate` accepted these at boot, so the fallbacks
    // below are never taken: a block that cannot be read is closed with the
    // request rather than pooled.
    let none = BTreeMap::new();
    let timeout = nvs_config::ldap::timeout_for(name, block, &none)
        .unwrap_or(nvs_config::ldap::DEFAULT_TIMEOUT);
    let bounds =
        nvs_config::ldap::pool_for(name, block, &none).unwrap_or(nvs_config::db::PoolBounds::OFF);
    let settings = Settings {
        url: "",
        user: block.user.as_deref(),
        password: block.password.as_deref().unwrap_or_default().as_bytes(),
        tls: nvs_config::ldap::tls_of(block),
        timeout: Some(timeout),
        base: block.base.as_deref(),
    };
    let policy = block_policy(block);

    let pool_name = pool_name(ctx, &memo, block, &policy);
    let ticket = nvs_runtime::pool::Ticket::for_block(&snapshot, &pool_name, bounds);
    let pool = (name.to_owned(), Arc::downgrade(&snapshot));
    let max = bounds.max;
    let full = |waited: &str| {
        Fault::thrown_as(
            ThrownClass::Io,
            format!(
                "{CONNECT}: `[ldap.{name}]` already holds its `max` of {max} connections on \
                 this core, and {waited}. Raise `[ldap.{name}.pool] max`, or hold fewer \
                 connections open at once"
            ),
        )
    };
    let lease = match nvs_runtime::pool::admit(ticket.clone()) {
        Some(lease) => lease,
        None => crate::db::pool::wait_for_slot(ctx, ticket, &full, Some(Instant::now() + timeout))?,
    };
    let pooled = if bounds.enabled {
        nvs_runtime::pool::take(&lease, Instant::now())
            .and_then(|warm| warm.into_any().downcast::<Held>().ok())
    } else {
        None
    };
    let mut held = match pooled {
        Some(warm) => *warm,
        None => walk(ctx, CONNECT, name, block, &settings, &policy, fault_of)?,
    };
    held.base.clone_from(&block.base);
    held.pool = Some(pool);
    Ok(ctx.hold_open_connection(Some(memo), Some(lease), Box::new(held)))
}

/// Tries the block's URLs in order under the block's `policy` and returns the
/// first connection that opened and bound, for `member`. A bind the server
/// refused becomes `refused`'s fault.
fn walk(
    ctx: &Ctx,
    member: &str,
    name: &str,
    block: &nvs_config::tree::LdapDirectory,
    settings: &Settings<'_>,
    policy: &CallPolicy,
    refused: fn(&str, &nvs_ldap::Error) -> Fault,
) -> Result<Held, Fault> {
    let mut last = None;
    let mut last_host = String::new();
    let mut last_port = 0;
    for written in nvs_config::ldap::urls_of(block) {
        let Some(url) = nvs_ldap::Url::parse(written) else {
            return Err(Fault::thrown(format!(
                "{member}: `[ldap.{name}] url` names `{written}`, which is not an `ldap://` \
                 or `ldaps://` URL"
            )));
        };
        // The operator wrote this host, so every address it resolves to is
        // dialled in turn with no address policy in front of it. `localhost`
        // resolves to `::1` and `127.0.0.1`, and a server may listen on one.
        // The lookup runs on the blocking pool and waits no longer than the
        // block's `timeout`, which each address then has for itself.
        let lookup_by = ctx.off_core_by(Some(Instant::now() + wait_of(settings)));
        let addresses: Vec<SocketAddr> =
            nvs_runtime::capability::resolve_addresses(&url.host, member, lookup_by)
                .unwrap_or_default()
                .into_iter()
                .map(|address| SocketAddr::new(address, url.port))
                .collect();
        if addresses.is_empty() {
            last = Some(nvs_ldap::Error::new(
                nvs_ldap::Kind::Unavailable,
                format!(
                    "`{}` resolves to no address",
                    nvs_runtime::quoted(&url.host)
                ),
            ));
        }
        let cleartext = cleartext_granted(ctx, settings.tls, &url.host);
        for address in addresses {
            let until = Instant::now() + wait_of(settings);
            match dial(&url, address, settings, policy, cleartext, until) {
                Ok(held) => return Ok(held),
                Err(error) if refused_the_bind(&error) => return Err(refused(member, &error)),
                Err(error) => {
                    last = Some(error);
                    last_host.clone_from(&url.host);
                    last_port = url.port;
                }
            }
        }
    }
    let error = last.unwrap_or_else(|| {
        nvs_ldap::Error::new(nvs_ldap::Kind::Unavailable, "the block names no URL")
    });
    let message = match error.diagnosis() {
        Some(diagnosis) => {
            let block = format!("ldap.{name}");
            let fix = crate::tls_fix::Settings::Block {
                block: &block,
                address: "url",
                mode: None,
            };
            format!(
                "{member}: no URL in `[ldap.{name}]` answered. For the last one, {}",
                crate::tls_fix::failure(diagnosis, &last_host, last_port, fix)
            )
        }
        None => format!(
            "{member}: no URL in `[ldap.{name}]` answered, and the last one said: {}",
            error.message()
        ),
    };
    Err(ldap_error(message, &error))
}

/// `Core\Ldap::open`'s body: dials the one URL `settings` names and returns the
/// key the connection is held under for the rest of the request.
///
/// The host is asked of `ldap.open` before anything is resolved. Then each of
/// the five TLS keys in `options`, the flattened `Ldap\Settings`, is asked of
/// its `[capabilities.tls]` grant for that host, by `Core\Http\Client`'s own
/// table (`rule:security/tls-trust-is-relaxed-only-under-a-host-grant`).
/// `None` is a caller with no such keys, and its connection verifies. The
/// address the host resolves to is asked of `rule:security/net-address-policy`,
/// and the socket opens to exactly that address.
///
/// # Errors
///
/// A `RuntimeError` for a URL that does not parse, a host outside `ldap.open`,
/// an address the policy denies, and every refusal the server makes. A
/// `LogicError` for a TLS key whose grant does not list the host. An `IOError`
/// for a server that does not answer.
pub fn open(
    ctx: &mut Ctx,
    settings: &Settings<'_>,
    options: Option<&[Value]>,
) -> Result<u64, Fault> {
    // The parse copies the host, before the lookup judges its length.
    nvs_runtime::affordable(Some(settings.url.len()), OPEN)?;
    let url = nvs_ldap::Url::parse(settings.url).ok_or_else(|| {
        Fault::thrown(format!(
            "{OPEN}: `url` is not an `ldap://` or `ldaps://` URL"
        ))
    })?;
    nvs_runtime::capability::require(ctx, Cap::LdapOpen, Scope::Host(&url.host), OPEN)?;
    let policy = match options {
        Some(options) => {
            let tls_slots = crate::http::Relaxing::at(TLS_CA_ARG);
            crate::http::judge_trust_at(ctx, options, &url.host, OPEN, tls_slots)?;
            crate::http::trusted_policy(options, OPEN, tls_slots)?
        }
        None => CallPolicy::default(),
    };
    ctx.room_for_handle(OPEN)?;
    // One `timeout` over the lookup and the connection.
    let until = Instant::now() + wait_of(settings);
    let pinned = nvs_runtime::capability::pinned_address(ctx, &url.host, OPEN, Some(until))?;
    let cleartext = cleartext_granted(ctx, settings.tls, &url.host);
    let address = SocketAddr::new(pinned, url.port);
    let mut held = dial(&url, address, settings, &policy, cleartext, until).map_err(|error| {
        let fix = crate::tls_fix::Settings::Program {
            own_ca: policy.anchors.is_some(),
            identity: false,
        };
        dial_fault(OPEN, &error, (&url.host, url.port), fix)
    })?;
    held.base = settings
        .base
        .map(|base| text_copy_of(base, OPEN))
        .transpose()?;
    held.redial = Some(Arc::new(Redial {
        url,
        address,
        tls: settings.tls,
        cleartext,
        policy,
    }));
    Ok(ctx.hold_open_connection(None, None, Box::new(held)))
}

/// `Core\Ldap\Connection::authenticate`'s body: binds as `login` with
/// `password` on a new connection to the server the receiver reached, and
/// closes it whether the bind succeeded or not
/// (`rule:security/ldap-pool-is-bound-as-its-block`).
///
/// A block's connection dials the block's URL list as it reads now, with the
/// block's TLS and CA file, and a connection `open` made dials the one
/// address `open` pinned. The receiver itself sends nothing and stays bound
/// as whoever opened it. An empty login is refused before anything is sent,
/// as an empty password is, because a bind with no name is anonymous.
///
/// # Errors
///
/// [`held`]'s. An `Ldap\LdapError` whose `$kind` is `InvalidCredentials` for
/// a wrong password and for an account that does not exist, with the one
/// message [`login_fault`] writes, and AD's other reasons as their own kinds.
/// A block's URL walk fails as [`connect`]'s does.
pub fn authenticate(ctx: &mut Ctx, key: u64, login: &str, password: &str) -> Result<(), Fault> {
    let held = held(ctx, key, AUTHENTICATE)?;
    let timeout = held.timeout;
    let redial = held.redial.clone();
    let block = held.pool.as_ref().map(|(name, _)| name.clone());
    if login.is_empty() {
        let error = nvs_ldap::Error::new(
            nvs_ldap::Kind::InvalidCredentials,
            "the login is empty, so nothing was sent",
        );
        return Err(login_fault(AUTHENTICATE, &error));
    }
    let bound = match (redial, block) {
        (Some(redial), _) => {
            let settings = Settings {
                url: "",
                user: Some(login),
                password: password.as_bytes(),
                tls: redial.tls,
                timeout: Some(timeout),
                base: None,
            };
            dial(
                &redial.url,
                redial.address,
                &settings,
                &redial.policy,
                redial.cleartext,
                Instant::now() + timeout,
            )
            .map_err(|error| login_fault(AUTHENTICATE, &error))?
        }
        (None, Some(name)) => {
            let snapshot = ctx
                .config()
                .map(|config| Arc::clone(config.snapshot()))
                .ok_or_else(|| {
                    Fault::thrown(format!(
                        "{AUTHENTICATE}: this program is running with no configuration, so \
                         there is no `[ldap.{name}]` block to dial"
                    ))
                })?;
            let block = snapshot.config.ldap.get(&name).ok_or_else(|| {
                Fault::thrown(format!(
                    "{AUTHENTICATE}: `[ldap.{name}]` is no longer set up, so there is no \
                     block to dial"
                ))
            })?;
            let settings = Settings {
                url: "",
                user: Some(login),
                password: password.as_bytes(),
                tls: nvs_config::ldap::tls_of(block),
                timeout: Some(timeout),
                base: None,
            };
            let policy = block_policy(block);
            walk(
                ctx,
                AUTHENTICATE,
                &name,
                block,
                &settings,
                &policy,
                login_fault,
            )?
        }
        // Unreachable: `connect` files the pool and `open` the redial on
        // every connection either one holds.
        (None, None) => {
            return Err(Fault::fatal(format!(
                "{AUTHENTICATE}: the connection names neither a block nor a server"
            )));
        }
    };
    // The login succeeded, and an unbind the server did not read changes
    // nothing: the socket closes when `bound` is dropped either way.
    bound.conn.unbind().ok();
    Ok(())
}

/// What an `ldap` event names as its peer for the connection under `key`: the block's name, or
/// the address `open` dialled, and `None` for a key that names no open LDAP connection.
fn peer_of(ctx: &mut Ctx, key: u64) -> Option<String> {
    let held = ctx
        .open_connection_mut(key)?
        .as_any_mut()
        .downcast_mut::<Held>()?;
    held.pool
        .as_ref()
        .map(|(name, _)| name.clone())
        .or_else(|| {
            held.redial
                .as_ref()
                .map(|redial| redial.address.to_string())
        })
}

/// Runs `body`, one call on the connection under `key` that reaches the server, and files one
/// `ldap` event for it when the request is recorded (`rule:observability/trace-events-carry-a-kind`).
/// The event names the member and the connection's peer, and never a DN, a filter or a value.
///
/// # Errors
///
/// What `body` returns.
pub(crate) fn traced<T>(
    ctx: &mut Ctx,
    key: u64,
    member: &str,
    body: impl FnOnce(&mut Ctx) -> Result<T, Fault>,
) -> Result<T, Fault> {
    crate::site::outbound(ctx, nvs_runtime::TraceKind::Ldap, member, body, |ctx, _| {
        peer_of(ctx, key)
    })
}

/// The connection a request holds under `key`.
///
/// # Errors
///
/// A `LogicError` for a key that names no open LDAP connection, which is a
/// connection already closed.
pub fn held<'c>(ctx: &'c mut Ctx, key: u64, member: &str) -> Result<&'c mut Held, Fault> {
    ctx.open_connection_mut(key)
        .and_then(|conn| conn.as_any_mut().downcast_mut::<Held>())
        .ok_or_else(|| {
            Fault::thrown_as(
                ThrownClass::Logic,
                format!("{member}: this connection is closed"),
            )
        })
}

/// `Core\Ldap\Connection::whoami`'s body: the identity the server says the
/// connection is bound as, in RFC 4532's `dn:` or `u:` form, and empty for an
/// anonymous session.
///
/// # Errors
///
/// [`held`]'s, and every failure the server reports.
pub fn who_am_i(ctx: &mut Ctx, key: u64) -> Result<String, Fault> {
    held(ctx, key, WHOAMI)?
        .ready()
        .who_am_i()
        .map_err(|error| fault_of(WHOAMI, &error))
}

/// A search a request is reading: the connection it runs on, by key, and the
/// page it holds.
#[derive(Debug)]
pub struct Entries {
    key: u64,
    cursor: nvs_ldap::Cursor,
}

impl Entries {
    /// The next entry, reading the next page when this one is used up, or
    /// `None` after the last one.
    ///
    /// # Errors
    ///
    /// [`held`]'s, a size or time limit the server hit, and every other
    /// failure the server reports.
    pub fn next(&mut self, ctx: &mut Ctx) -> Result<Option<nvs_ldap::Entry>, Fault> {
        if self.cursor.is_finished() && self.cursor.held() == 0 {
            return Ok(None);
        }
        let conn = held(ctx, self.key, ENTRIES_MEMBER)?.ready();
        self.cursor
            .next(conn)
            .transpose()
            .map_err(|error| fault_of(ENTRIES_MEMBER, &error))
    }

    /// The continuation references the search returned so far, none of them followed.
    #[must_use]
    pub fn references(&self) -> &[String] {
        self.cursor.references()
    }

    /// How many entries the whole sorted result has, which a search with a
    /// window knows from its first answer, or `None` for one without a window.
    #[must_use]
    pub fn total(&self) -> Option<u32> {
        self.cursor.total()
    }

    /// The cookie a later [`changes`] starts from, which covers every entry
    /// [`Entries::next`] has returned. Empty for a search that is not a sync.
    #[must_use]
    pub fn cookie(&self) -> &[u8] {
        self.cursor.cookie()
    }

    /// Moves the search onto the connection it runs on and returns the id
    /// [`step`] reads it back by, which is what an `Ldap\Entries` carries:
    /// an object slot holds a `Value`, and a cursor is not one.
    ///
    /// # Errors
    ///
    /// [`held`]'s.
    pub fn park(self, ctx: &mut Ctx) -> Result<u64, Fault> {
        let held = held(ctx, self.key, SEARCH)?;
        let id = held.next_search;
        held.next_search += 1;
        held.searches.insert(id, self.cursor);
        Ok(id)
    }
}

/// What one [`step`] of a parked search read.
#[derive(Debug)]
pub enum Step {
    /// The next entry.
    Entry(nvs_ldap::Entry),
    /// The search ended. These are the continuation references it returned,
    /// none of them followed, and its sync cookie, empty for a search that
    /// is not a sync.
    Ended(Vec<String>, Vec<u8>),
    /// No search is parked under the id, because it ended or failed before.
    Gone,
}

/// What the search [`Entries::park`] parked under `id` on the connection held
/// under `key` reads next.
///
/// # Errors
///
/// [`held`]'s, a size or time limit the server hit, and every other failure
/// the server reports.
pub fn step(ctx: &mut Ctx, key: u64, id: u64, member: &str) -> Result<Step, Fault> {
    held(ctx, key, member)?
        .advance(id)
        .map_err(|error| fault_of(member, &error))
}

/// The cookie of the sync [`Entries::park`] parked under `id` on the
/// connection held under `key`, or `None` when no search is parked under it.
///
/// # Errors
///
/// [`held`]'s.
pub fn cookie(ctx: &mut Ctx, key: u64, id: u64) -> Result<Option<&[u8]>, Fault> {
    Ok(held(ctx, key, CHANGES_MEMBER)?.cookie(id))
}

/// The continuation references the search parked under `id` on the
/// connection held under `key` returned so far, or `None` when no search is
/// parked under it.
///
/// # Errors
///
/// [`held`]'s.
pub fn references(ctx: &mut Ctx, key: u64, id: u64) -> Result<Option<&[String]>, Fault> {
    Ok(held(ctx, key, ENTRIES_MEMBER)?.references(id))
}

/// The schema of the server the connection held under `key` talks to, read
/// the first time the connection's pool needs it and shared after.
///
/// # Errors
///
/// [`held`]'s, and every failure the server reports while it is read, which
/// leaves nothing cached.
pub fn schema(ctx: &mut Ctx, key: u64, member: &str) -> Result<Arc<nvs_ldap::Schema>, Fault> {
    let held = held(ctx, key, member)?;
    if let Some(schema) = &held.schema {
        return Ok(Arc::clone(schema));
    }
    let cached = held
        .pool
        .as_ref()
        .and_then(|(block, generation)| read_schema(block, generation));
    let schema = match cached {
        Some(schema) => schema,
        None => {
            let read = Arc::new(
                nvs_ldap::schema::read(held.ready()).map_err(|error| fault_of(member, &error))?,
            );
            if let Some((block, generation)) = &held.pool {
                keep_schema(block, generation, &read);
            }
            read
        }
    };
    held.schema = Some(Arc::clone(&schema));
    Ok(schema)
}

/// The `base` of the block the connection held under `key` was opened from,
/// or `None` for a connection `open` made.
///
/// # Errors
///
/// [`held`]'s.
pub fn base_of(ctx: &mut Ctx, key: u64) -> Result<Option<String>, Fault> {
    held(ctx, key, SEARCH)?
        .base
        .as_deref()
        .map(|base| text_copy_of(base, SEARCH))
        .transpose()
}

/// `Core\Ldap\Connection::search`'s body: starts `request` on the connection
/// held under `key` and reads its first page.
///
/// # Errors
///
/// [`held`]'s, and every failure the server reports for the first page.
pub fn search(
    ctx: &mut Ctx,
    key: u64,
    request: &nvs_ldap::SearchRequest<'_>,
) -> Result<Entries, Fault> {
    let mut cursor = nvs_ldap::Cursor::new(request);
    cursor
        .start(held(ctx, key, SEARCH)?.ready())
        .map_err(|error| fault_of(SEARCH, &error))?;
    Ok(Entries { key, cursor })
}

/// `Core\Ldap\Connection::searchChanges`' body: starts a DirSync for `request`'s
/// entries changed since `cookie`, or for every entry when it is empty, and
/// reads the first answer.
///
/// # Errors
///
/// [`held`]'s, `Unsupported` from a server without DirSync, and every other
/// failure the server reports for the first answer.
pub fn changes(
    ctx: &mut Ctx,
    key: u64,
    request: &nvs_ldap::SearchRequest<'_>,
    cookie: &[u8],
) -> Result<Entries, Fault> {
    let mut cursor = nvs_ldap::Cursor::changes(request, cookie);
    cursor
        .start(held(ctx, key, CHANGES)?.ready())
        .map_err(|error| fault_of(CHANGES, &error))?;
    Ok(Entries { key, cursor })
}

/// `Core\Ldap\Connection::read`'s body: the entry at `dn` with `attributes`,
/// or `None` when no entry is there.
///
/// # Errors
///
/// [`held`]'s, and every failure the server reports but `noSuchObject`.
pub fn read(
    ctx: &mut Ctx,
    key: u64,
    dn: &str,
    attributes: &[&str],
) -> Result<Option<nvs_ldap::Entry>, Fault> {
    let every = nvs_ldap::Filter::Present("objectClass".to_owned());
    let mut cursor = nvs_ldap::Cursor::new(&nvs_ldap::SearchRequest {
        base: dn,
        scope: nvs_ldap::Scope::Base,
        filter: &every,
        attributes,
        page_size: 1,
        size_limit: 0,
        time_limit: 0,
        sort: None,
        window: None,
        show_deleted: false,
    });
    let conn = held(ctx, key, READ)?.ready();
    let mut found = None;
    // A base search has one entry at most, and the loop runs to the end so
    // the connection is settled when it returns.
    while let Some(next) = cursor.next(conn) {
        match next {
            Ok(entry) => found = found.or(Some(entry)),
            Err(error) if error.kind() == nvs_ldap::Kind::NoSuchObject => return Ok(None),
            Err(error) => return Err(fault_of(READ, &error)),
        }
    }
    Ok(found)
}

/// A [`CONNECTION`] over the connection held under `key`.
fn connection(key: u64) -> Value {
    crate::instance::build(&CONNECTION, [Value::uint(key)])
}

/// An optional text field of `Ldap\Settings`, or `None` for the `null` an
/// omitting call site passed.
fn settings_text<'a>(args: &'a [Value], at: usize, key: &str) -> Result<Option<&'a str>, Fault> {
    if matches!(args[at].tag(), Some(Tag::Null)) {
        return Ok(None);
    }
    args[at].as_text().map(Some).ok_or_else(|| {
        Fault::fatal(format!(
            "{OPEN} expected a `string` for `{key}`, got tag {}",
            args[at].tag_byte()
        ))
    })
}

/// `Ldap\Settings.tls`, where an absent value is `Tls::Required`.
fn settings_tls(value: &Value) -> Result<nvs_config::ldap::Tls, Fault> {
    match value.as_int() {
        None | Some(0) => Ok(nvs_config::ldap::Tls::Required),
        Some(1) => Ok(nvs_config::ldap::Tls::None),
        Some(_) => Err(Fault::fatal(format!(
            "{OPEN} expected a `{TLS_NAME}` case for `tls`, got tag {}",
            value.tag_byte()
        ))),
    }
}

/// `Ldap\Settings.timeout`, or `None` where the program left it out.
fn settings_timeout(args: &[Value]) -> Result<Option<Duration>, Fault> {
    if matches!(args[TIMEOUT_ARG].tag(), Some(Tag::Null)) {
        return Ok(None);
    }
    let nanos = crate::time::nanos_of(args, TIMEOUT_ARG, "timeout")?;
    if nanos <= 0 {
        return Err(Fault::thrown(format!(
            "{OPEN}: `timeout` must be a positive duration, and this one is {nanos}ns"
        )));
    }
    Ok(Some(Duration::from_nanos(nanos.unsigned_abs())))
}

nvs_runtime::nvs_helper! {
    /// `Core\Ldap::connect(string $name): Ldap\Connection` — [`connect`] for a
    /// Novis program.
    fn nvs_core_ldap_connect(ctx, args: [1]) {
        // Unreachable from source: the parameter is a `string` in `CLASS`.
        let name = args[0]
            .as_text()
            .ok_or_else(|| {
                Fault::fatal(format!(
                    "{CONNECT} expected a `string` name, got tag {}",
                    args[0].tag_byte()
                ))
            })?;
        let key = crate::site::outbound(
            ctx,
            nvs_runtime::TraceKind::Ldap,
            CONNECT,
            |ctx| connect(ctx, name),
            |_, _| Some(nvs_runtime::server_text(name).to_string()),
        )?;
        Ok(connection(key))
    }
}

nvs_runtime::nvs_helper! {
    /// `Core\Ldap::open(Ldap\Settings $settings): Ldap\Connection` — [`open`]
    /// for a Novis program, over the eleven slots [`SETTINGS`] flattens to.
    fn nvs_core_ldap_open(ctx, args: [11]) {
        // Unreachable from source: `url` is a required `string` field.
        let url = settings_text(args, URL_ARG, "url")?.unwrap_or_default();
        let user = settings_text(args, USER_ARG, "user")?;
        let password = settings_text(args, PASSWORD_ARG, "password")?.unwrap_or_default();
        let base = dn::dn_arg(args[BASE_ARG], OPEN)?;
        let settings = Settings {
            url,
            user,
            password: password.as_bytes(),
            tls: settings_tls(&args[TLS_ARG])?,
            timeout: settings_timeout(args)?,
            base: base.as_deref(),
        };
        let key = crate::site::outbound(
            ctx,
            nvs_runtime::TraceKind::Ldap,
            OPEN,
            |ctx| open(ctx, &settings, Some(args)),
            |ctx, key| key.and_then(|key| peer_of(ctx, *key)),
        )?;
        Ok(connection(key))
    }
}

/// The address of one of this module's symbols, or `None` for a symbol that
/// belongs to another domain. See [`crate::address`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_ldap_connect" => nvs_core_ldap_connect::ENTRY,
        "nvs_core_ldap_open" => nvs_core_ldap_open::ENTRY,
        _ => {
            if let Some(entry) = search::address(symbol) {
                return Some(entry);
            }
            return dn::address(symbol)
                .or_else(|| sid::address(symbol))
                .or_else(|| flags::address(symbol))
                .or_else(|| value::address(symbol))
                .or_else(|| write::address(symbol))
                .map(nvs_runtime::Entry::borrowed);
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reload can point a block's name at another server, so a schema read under one
    /// configuration is never found under another. The entry holds the address of its
    /// configuration, so no later one can be made there and be taken for it, and it frees what
    /// the configuration contained.
    // covers: Core\Ldap::connect
    #[test]
    fn a_schema_is_found_only_under_the_configuration_it_was_read_under() {
        let before = Arc::new(Snapshot::default());
        let named = Arc::downgrade(&before);
        let schema = Arc::new(nvs_ldap::Schema::default());
        keep_schema("corp", &named, &schema);
        let found = read_schema("corp", &named).expect("the schema just kept");
        assert!(Arc::ptr_eq(&found, &schema));
        assert!(read_schema("staff", &named).is_none(), "another block");

        assert_eq!(
            Arc::weak_count(&before),
            2,
            "the entry does not hold its configuration's address"
        );
        drop(before);
        assert_eq!(named.strong_count(), 0, "the entry keeps the configuration");

        let after = Arc::new(Snapshot::default());
        assert!(
            read_schema("corp", &Arc::downgrade(&after)).is_none(),
            "a later configuration found the schema of an earlier one"
        );
    }

    /// `[ldap.corp]` on the silent server at `port`, with `keys` added to the block.
    fn corp(port: u16, keys: &str) -> String {
        format!(
            "[capabilities.ldap]\nconnect = [\"corp\"]\n\n\
             [ldap.corp]\nurl = \"ldaps://127.0.0.1:{port}\"\n{keys}"
        )
    }

    fn connect_corp(ctx: &mut Ctx) -> String {
        crate::tests::silent::refusal(connect(ctx, "corp"))
    }

    /// A block's written `max` and `acquire` are the ones a `connect` is held to.
    // covers: Core\Ldap::connect
    #[cfg_attr(miri, ignore = "opens a TCP socket, which Miri does not emulate")]
    #[test]
    fn a_connect_past_the_written_max_is_refused_at_the_written_acquire() {
        crate::tests::silent::refused_at_the_max(connect_corp, |port| {
            corp(
                port,
                "timeout = \"30s\"\n[ldap.corp.pool]\nmax = 1\nidle = 1\nacquire = \"50ms\"\n",
            )
        });
    }

    /// `rule:security/ldap-pool-is-bound-as-its-block`: the URL, the `base` and the certificates
    /// of a settings object ask the memory limit before each copy, also the copies that a search
    /// and a login make later.
    // covers: Core\Ldap::open, Core\Ldap\Connection::authenticate
    // covers: Core\Ldap\Connection::search
    #[cfg_attr(miri, ignore = "opens a TCP socket, which Miri does not emulate")]
    #[test]
    fn the_settings_of_an_open_stop_at_the_memory_limit() {
        use crate::tests::limit::{most_past_each_limit, most_past_the_limit_under};
        use nvs_runtime::OwnedValue;

        // Each connection is closed at once, so a login fails with no wait.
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
            "[capabilities.ldap]\nopen = true\ncleartext = [\"127.0.0.1\"]\n\
             [capabilities.tls]\nanchors = [\"127.0.0.1\"]\n\
             [capabilities.net]\ninternal = [\"127.0.0.0/8\"]\n",
        );
        let url = OwnedValue::text(&format!("ldap://127.0.0.1:{port}"));
        let long = "a".repeat(3 << 19);
        let long_url = OwnedValue::text(&format!("ldap://{long}"));
        let long = OwnedValue::text(&long);
        let settings = |url: &OwnedValue| {
            let mut args = [Value::null(); 11];
            args[URL_ARG] = url.get();
            args[TLS_ARG] = Value::enum_int(1);
            args
        };

        let mut past = vec![(
            "url",
            most_past_the_limit_under(&config, nvs_core_ldap_open::HELPER, &settings(&long_url)),
        )];

        for (at, name) in [(BASE_ARG, "base"), (TLS_CA_ARG, "tlsCa")] {
            let mut args = settings(&url);
            args[at] = long.get();
            let opened = std::cell::Cell::new(0);
            let most = most_past_each_limit(Some(&config), |ctx| {
                let settings = Settings {
                    url: args[URL_ARG].as_text().expect("the URL is text"),
                    user: None,
                    password: b"",
                    tls: nvs_config::ldap::Tls::None,
                    timeout: None,
                    base: args[BASE_ARG].as_text(),
                };
                let Ok(key) = open(ctx, &settings, Some(&args)) else {
                    return;
                };
                opened.set(opened.get() + 1);
                drop(base_of(ctx, key));
                authenticate(ctx, key, "a", "b").expect_err("the server closes each connection");
            });
            assert!(opened.get() > 0, "no `open` with a long `{name}` succeeded");
            past.push((name, most));
        }
        assert!(
            past.iter().all(|(_, most)| *most < 256 << 10),
            "bytes past the limit: {past:?}"
        );
    }

    /// `rule:security/ldap-cleartext-bind-is-granted-per-host`: a request without the
    /// `ldap.cleartext` grant gets no connection without TLS, also where a request of the same
    /// configuration that has the grant left one in the pool. A second request that has the
    /// grant does get it.
    // covers: Core\Ldap::connect
    #[cfg_attr(miri, ignore = "opens a TCP socket, which Miri does not emulate")]
    #[test]
    fn a_pooled_connection_without_tls_serves_only_a_request_with_the_grant() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("the OS refused a port");
        let port = listener
            .local_addr()
            .expect("a bound listener has an address")
            .port();
        let config = crate::tests::granting(&format!(
            "[capabilities.ldap]\nconnect = [\"corp\"]\ncleartext = [\"127.0.0.1\"]\n\n\
             [ldap.corp]\nurl = \"ldap://127.0.0.1:{port}\"\ntls = \"none\"\n"
        ));
        let request = || {
            let mut ctx = Ctx::buffered();
            ctx.set_config(Arc::clone(&config));
            ctx
        };

        let mut first = request();
        connect(&mut first, "corp").expect("the host is granted");
        let kept = listener.accept().expect("the first request connected");
        drop(first);
        listener
            .set_nonblocking(true)
            .expect("a listener can be made non-blocking");

        let mut narrowed = request();
        request().narrow(
            &mut narrowed,
            &nvs_runtime::host::Narrowing {
                limits: Vec::new(),
                grants: Some(vec!["ldap.connect".to_owned()]),
            },
        );
        let refused = connect(&mut narrowed, "corp")
            .map(|_| ())
            .map_err(|fault| crate::tests::silent::refusal::<()>(Err(fault)));
        assert!(
            refused.as_ref().is_err_and(|why| why.contains("cleartext")),
            "a request without the grant: {refused:?}"
        );
        drop(narrowed);

        connect(&mut request(), "corp").expect("the host is granted");
        assert!(
            listener.accept().is_err(),
            "the request with the grant did not reuse the kept connection"
        );
        drop(kept);
    }

    /// A server that sends nothing ends a `connect` at the block's written `timeout`.
    // covers: Core\Ldap::connect
    #[cfg_attr(miri, ignore = "opens a TCP socket, which Miri does not emulate")]
    #[test]
    fn a_connect_to_a_silent_server_ends_at_the_written_timeout() {
        use crate::tests::silent;
        silent::ends_at_its_timeout(Duration::from_secs(20), connect_corp, |port| {
            corp(port, &format!("timeout = \"{}\"\n", silent::TIMEOUT))
        });
    }
}
