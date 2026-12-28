//! `rule:security/capability-check-at-the-door`'s check, and `rule:security/denial-is-a-runtime-error`'s
//! refusal: the one function a door to the operating system calls
//! before it opens.
//!
//! [`require`] is deliberately the only *decision* here, and [`granted`] is that same decision
//! without the sentence — a door needs to say what it refused, and `rule:security/optional-capability-degrades`'s `Core\Cap::has`
//! needs only the yes or no. The decision procedure is
//! [`nvs_config::capability`] and is pure; this is the half that knows about a request — where the
//! snapshot comes from, and what a denial looks like to the program that hit it. Below are
//! the filesystem doors — [`open_read`], [`metadata`], [`metadata_if_present`], [`exists`],
//! [`canonicalize`], [`resolve_existing`] and
//! [`read_dir`] behind `fs.read`, [`write()`],
//! [`remove_file`], [`remove_dir`] and [`temp_dir`] behind `fs.write`, and [`open`] behind whichever
//! of the two its [`Access`] names — [`exec`] is the process
//! door behind `process.exec`, and [`pin_host`] is the outbound one behind `net.connect`, which
//! answers an address rather than a yes for `rule:http-server/allow-url-pins-the-address`'s reason; each of them calls [`require`]
//! before it names a spelling that
//! performs the effect, which is what makes the rule's claim structural rather than a convention: a member
//! reaches the OS through a door or not at all, and every door has already asked.
//!
//! Every door that reads also records what it read — the file, the directory listed or the path
//! tested — through [`nvs_footprint`], which writes nothing unless `NVS_FOOTPRINT_LOG` names a log.
//! Being the one way a program reaches the filesystem is what makes the doors the place to record it.
//!
//! **A context with no configuration grants nothing.** That is not a special case for tests — it is the
//! same deny-by-default the absent block gets, and a request path that reached a capability check
//! without a snapshot has a bug that should fail closed rather than quietly succeed.
//!
//! **The one call here that leaves the thread is a name lookup.** [`install_resolver`] is that seam:
//! a worker installs a resolver handing the lookup to its blocking pool, because this crate is the
//! bottom of the tree and cannot reach `nvs_host` itself
//! (`rule:http-server/a-core-is-never-blocked-on-a-syscall`). Everything either side of it — the
//! grant, and `rule:security/net-address-policy`'s table over every address the name answered —
//! stays on the core.
//!

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// What [`metadata`] and [`metadata_if_present`] hand back, re-exported so that their callers can
/// name it.
///
/// `nvs-stdlib` may not write `std::fs` anywhere —
/// `nvs_stdlib_reaches_the_os_only_through_the_gate` is the scan that holds `rule:security/capability-check-at-the-door`'s door
/// shut — so a `Core` member that passes one of these to a helper of its own would otherwise have
/// no spelling for the parameter, and would have to re-derive each field at the call site instead.
/// Re-exporting the type grants nothing: every way of *obtaining* one still goes through a door
/// above that has already asked.
pub use std::fs::Metadata;

use crate::reserved;

/// What [`Ctx::open_file_mut`](crate::Ctx::open_file_mut) lends, re-exported for the same
/// reason as [`Metadata`]: a byte source keeps a second descriptor on a file the program already
/// opened through a door.
pub use std::fs::File;

/// What [`read_dir`] lists, re-exported for the same reason as [`Metadata`].
pub use crate::beneath::{Entry, Kind};

/// The two ways a member opens a socket by its path, once [`resolve_for`] checked
/// [`Cap::NetLocal`] on it. They check no grant of their own.
#[cfg(unix)]
pub use crate::beneath::{bind_local, connect_local};

use nvs_config::capability::{Cap, PATH_BYTES, Scope};

use crate::ctx::Ctx;
use crate::{Fault, ThrownClass};

/// `rule:security/capability-question-is-grant-and-scope`'s question, asked of `ctx`'s own snapshot,
/// and `rule:security/denial-is-a-runtime-error`'s `RuntimeError` when the answer is no.
///
/// `member` is what the message names as the thing that wanted the capability — `Core\IO::write`,
/// or `spawn script` for the language construct, which is not a `Core` member at all and is checked
/// through the same function for exactly that reason.
///
/// # Errors
///
/// [`Fault::thrown`] — a `RuntimeError`, catchable, naming the capability in the spelling `nvs.toml`
/// grants it under and, for a scoped check, the argument that fell outside the grant, over a second
/// line naming the file and the table that grant is written in ([`denial`]). A path scope that does
/// not start at a root throws the same class first, before any grant is read
/// ([`relative_refusal`]). It is never a
/// `FATAL`: a denial is known before any work is done and leaves nothing behind, so a program that
/// degrades when a capability is missing is a reasonable program (`rule:security/denial-is-a-runtime-error`).
pub fn require(ctx: &Ctx, cap: Cap, scope: Scope<'_>, member: &str) -> Result<(), Fault> {
    require_as(ctx, cap, scope, ThrownClass::Runtime, member)
}

/// [`require`]'s question with the class of the throw chosen by the door, so that one sentence
/// serves both readings of a missing grant.
///
/// A grant that unlocks an **ability** is `rule:security/denial-is-a-runtime-error`'s
/// `RuntimeError`: the operator said no to something the program set out to do, and a program that
/// degrades instead is a reasonable program. A grant that unlocks a **relaxation** —
/// `rule:security/tls-trust-is-relaxed-only-under-a-host-grant`'s four — is a `LogicError`, which
/// is the class for a program's own mistake: the program asked
/// for its own guarantee to be weakened at a host nobody said it could be, and that is a mistake in
/// the program rather than a verdict on the world.
///
/// The class is the only thing that varies. The message stays [`denial`]'s, because an operator
/// reading either one is about to paste the same grant name into the same table.
///
/// # Errors
///
/// [`require`]'s message, thrown as `class`.
pub fn require_as(
    ctx: &Ctx,
    cap: Cap,
    scope: Scope<'_>,
    class: ThrownClass,
    member: &str,
) -> Result<(), Fault> {
    if let Scope::Path(path) = scope {
        relative_refusal(path, member)?;
        device_refusal(path, member)?;
        alias_refusal(path, member)?;
    }
    match refusal(ctx, cap, scope, member) {
        Some(message) => Err(Fault::thrown_as(class, message)),
        None => Ok(()),
    }
}

/// `rule:programs/relative-paths-resolve-from-their-file`'s run-time half: a path that does not
/// start at a root throws before any grant is asked about it.
///
/// Nothing resolves a path against the process's working directory. Under `nvs serve` that
/// directory is shared by every mounted app and is the system folder under a service manager, so
/// a relative path would name a different file depending on how the server was started. A
/// relative **literal** never reaches here: the compiler has already joined it to the folder of the
/// file that wrote it. What arrives relative is a value the program built, and the message says
/// the two ways to make it absolute.
///
/// "Starts at a root" is [`Path::has_root`], the test the compiler's join makes, so the two halves
/// agree on which paths need no resolving. On Windows it accepts `\data` (the root of the current
/// drive) and refuses `C:data`, which is relative to that drive's own working directory.
///
/// **Cost:** one scan of the path's first component per door call.
///
/// # Errors
///
/// A catchable `RuntimeError` naming `member` and the path. A path past [`PATH_BYTES`] is refused
/// here too, because this check is the first one of every door.
fn relative_refusal(path: &Path, member: &str) -> Result<(), Fault> {
    match relative(path, member) {
        Some(message) => Err(Fault::thrown(message)),
        None => Ok(()),
    }
}

/// `rule:errors/path-component-refusals`' device names, refused in every path a door is asked
/// about, before any grant is read and on every platform.
///
/// On Windows `C:\data\CON.txt` opens the console and `NUL.` opens the null device, from any
/// folder, so a granted folder does not contain the file the name opens. A read of `CONIN$` waits
/// for a key that never comes. Each component of the path as given is tested with
/// [`nvs_config::capability::is_reserved_device`]; a drive or a root is not a component.
///
/// **Cost:** one scan of the path's components per door call.
///
/// # Errors
///
/// A catchable `RuntimeError` naming `member`, the path and the component.
fn device_refusal(path: &Path, member: &str) -> Result<(), Fault> {
    let device = path.components().find_map(|component| match component {
        Component::Normal(name) => name
            .to_str()
            .filter(|name| nvs_config::capability::is_reserved_device(name)),
        _ => None,
    });
    match device {
        Some(name) => Err(Fault::thrown(format!(
            "{member} cannot use the path {}: `{name}` is a Windows device name. A path may not \
             contain one on any platform.",
            path.display()
        ))),
        None => Ok(()),
    }
}

/// `rule:errors/path-component-refusals`' Windows aliases, refused in every path a door is asked
/// about, by its text, before any grant is read and on every platform.
///
/// The grant's own check canonicalizes the path, and on Windows that opens it. Opening
/// `\\host\share\x` connects to `host` and sends this account's credentials, and the core waits
/// on the network for as long as the redirector takes. So a network, device or verbatim path,
/// a stream after a `:`, a trailing dot or space and an 8.3 short name are refused here, with
/// no system call. [`nvs_config::capability::windows_alias`] is the test.
///
/// **Cost:** one scan of the path per door call.
///
/// # Errors
///
/// A catchable `RuntimeError` naming `member`, the path and what it spells.
pub fn alias_refusal(path: &Path, member: &str) -> Result<(), Fault> {
    if let Some(message) = long_refusal(path, member) {
        return Err(Fault::thrown(message));
    }
    let text = path.to_string_lossy();
    match nvs_config::capability::windows_alias(&text) {
        Some(why) => Err(Fault::thrown(format!(
            "{member} cannot use the path {}: it {why}. A path may not be written this way on any \
             platform.",
            path.display()
        ))),
        None => Ok(()),
    }
}

/// The refusal of a path past [`PATH_BYTES`], before anything copies it.
///
/// A door resolves the path it is asked about, and the resolution has one entry per folder and
/// copies of the text. A path of 2 MiB took more than 50 MiB that way, and no ask of the memory
/// limit saw it. The length is judged as written, so a path that only its `..` make long is refused
/// too.
///
/// **Cost:** one length comparison per door call.
fn long_refusal(path: &Path, member: &str) -> Option<String> {
    let bytes = path.as_os_str().len();
    (bytes > PATH_BYTES).then(|| {
        format!(
            "{member} cannot use a path with {bytes} bytes. A path may have at most {PATH_BYTES} \
             bytes."
        )
    })
}

/// [`relative_refusal`]'s message as data: `None` for a path that starts at a root and is no longer
/// than a door accepts.
///
/// For the places that name the script an isolate runs. `spawn script`, `Core\Socket::upgrade`
/// and `Core\Sse::upgrade` ask it first so the throw names their own member, and
/// [`crate::script::resolve`] asks it again for every caller, so a queued job, a `[[schedule]]`
/// entry and a `[log] handler` whose path arrived relative are refused too.
#[must_use]
pub fn relative(path: &Path, member: &str) -> Option<String> {
    if let Some(message) = long_refusal(path, member) {
        return Some(message);
    }
    if path.has_root() {
        return None;
    }
    Some(format!(
        "{member} needs an absolute path, and `{}` is relative\nhelp: build the path with \
         `Core\\Path::join` from a folder you know, or with `Core\\Path::fromWorkingDirectory` for a path \
         typed on the command line",
        path.display()
    ))
}

/// The process's working directory, for `Core\Path::fromWorkingDirectory` — the one way a program reads it,
/// and only outside a request.
///
/// A command-line program is started from a directory its user chose, and a path typed on its
/// command line means a file in that directory, so the program needs to read it. A request has no
/// such directory: under `nvs serve` every mounted app shares the server's, and under a service
/// manager it is a system folder. So a context answering a request throws instead of answering.
///
/// No grant is asked. The answer names a directory and reads nothing in it; every door that then
/// opens a path under it still asks its own capability.
///
/// # Errors
///
/// A catchable `RuntimeError` naming `member` when `ctx` is answering a request, or [`io_failure`]'s
/// `IOError` when the operating system cannot say what the directory is — it was deleted while the
/// process was in it.
pub fn working_dir(ctx: &Ctx, member: &str) -> Result<PathBuf, Fault> {
    if ctx.inbound().is_some() {
        return Err(Fault::thrown(format!(
            "{member} cannot be used while answering a request, because a server's working \
             directory is not the app's folder\nhelp: write the path directly in the code, in \
             quotes. It is then relative to the file that contains it. You can also build it \
             with `Core\\Path::join`"
        )));
    }
    std::env::current_dir().map_err(|err| io_failure(member, Path::new("."), &err))
}

/// [`require`]'s answer as data: `None` when the capability covers `scope`, and the denial's
/// message otherwise.
///
/// For the doors [`require`] does not fit. [`crate::script::resolve`] cannot hand back a [`Fault`]:
/// it owns an error type of its own, because a spawn's other ways of failing are not capability
/// questions. `Core\Db::open` asks a path-scoped grant about SQLite's `:memory:`, which is a name
/// and not a file, so [`relative_refusal`] has nothing to say about it. Both ask this rather than
/// re-deriving the sentence, so the message a denial prints has exactly one author whichever door
/// produced it.
///
/// A path that is granted is then asked [`data_folder_refusal`], so a grant that covers a reserved
/// folder still does not reach it.
pub fn refusal(ctx: &Ctx, cap: Cap, scope: Scope<'_>, member: &str) -> Option<String> {
    if !granted(ctx, cap, scope) {
        return Some(denial(cap, scope, member));
    }
    let Scope::Path(path) = scope else {
        return None;
    };
    if reserved::is_empty() {
        return None;
    }
    nvs_config::capability::resolved(path, &nvs_config::resolve::Disk)
        .and_then(|at| data_folder_refusal(&at, path, member))
}

/// Resolves the data folder's reserved folders now, once the data folder is prepared. `nvs serve`
/// calls it at its start, so the first request or job that names a path does not make the list. A
/// list made on first use would be in the live heap of every rest after that use, and of none
/// before it.
pub fn resolve_reserved_folders() {
    reserved::resolve();
}

/// Keeps every program and extension out of `dir` for the rest of the process, whatever a grant
/// covers: the folder `[opcache] file_cache_dir` names, whose files run as native code. The compile
/// cache calls it before a program runs, and at each reload that brings another folder.
pub fn reserve_compile_cache(dir: &Path) {
    reserved::reserve(dir);
}

/// The refusal of a resolved path `at` inside a reserved folder (`crate::reserved`), whatever a
/// grant covers. `shown` is the path as the program wrote it, for the message.
///
/// `at` and each folder are resolved by the same function the grant check uses, and compared by
/// whole components as a grant's prefix is. So a different case or separator on Windows, a `..` or
/// a link resolves to the same path before the comparison.
///
/// **Cost:** one resolution of the path per granted door call that takes a path, beside the one
/// the grant check makes. A door that resolved the path already ([`allow`]) passes its result
/// and resolves nothing again.
fn data_folder_refusal(at: &Path, shown: &Path, member: &str) -> Option<String> {
    let folder = reserved::holding(at)?;
    Some(format!(
        "{member} cannot use the path {}: it is inside {}. No program can use this folder, \
         whatever its grants say.",
        shown.display(),
        folder.name
    ))
}

/// [`data_folder_refusal`]'s twin for a door that moves, replaces or removes the name `at`: that
/// name leads to a reserved folder ([`reserved::on_the_way`]).
fn on_the_way_refusal(at: &Path, shown: &Path, member: &str) -> Option<String> {
    let folder = reserved::on_the_way(at)?;
    Some(format!(
        "{member} cannot use the path {}: it leads to {}. No program can move, replace or remove \
         it, whatever its grants say.",
        shown.display(),
        folder.name
    ))
}

/// `rule:security/capability-question-is-grant-and-scope`'s question as a `bool`, with no message
/// built for the `false` side.
///
/// [`require`]'s own decision, factored out for the one caller that is not a door: `Core\Cap::has`,
/// which is `rule:security/optional-capability-degrades`
/// 's way for a package that declared a capability *optional* to degrade instead of failing a
/// build. Every door goes on calling `require`, because a door needs the sentence a denial prints
/// and this answers only the yes or no.
///
/// **Reporting a grant is not widening one.** `rule:security/no-runtime-grant`'s runtime layer may
/// only ever drop, and this
/// reads the same effective configuration a door reads at the same instant — so an answer of `true`
/// is a fact about what the request already holds, never a step towards holding it. Nothing here
/// records the question either: a member that answered and then let the program proceed on the
/// strength of the answer would still meet `require` at the door.
#[must_use]
pub fn granted(ctx: &Ctx, cap: Cap, scope: Scope<'_>) -> bool {
    // `rule:security/isolate-shares-nothing`'s `grants:` narrowing, asked first
    // and beside the overlay rather than instead of it: the list a spawn site
    // wrote can only ever subtract, so a capability this context's own
    // configuration does not hold is not granted by being named in one.
    // The configuration's authority adds the default for an unwritten key,
    // read for this run's kind and app folder.
    granted_with(ctx, cap, scope, ctx.temporary_dirs())
}

/// [`granted`], with `temporary` as the directories this context made: what server work writes
/// by default. [`temp_dir`] passes the list with the directory it is about to create.
///
/// A path past [`PATH_BYTES`] is never granted, because resolving it copies it many times.
fn granted_with(ctx: &Ctx, cap: Cap, scope: Scope<'_>, temporary: &[PathBuf]) -> bool {
    if let Scope::Path(path) = scope
        && path.as_os_str().len() > PATH_BYTES
    {
        return false;
    }
    ctx.grants_allow(cap)
        && (ctx.config().is_some_and(|config| {
            config.authority().with_temporary(temporary).allows(
                cap,
                scope,
                &nvs_config::resolve::Disk,
            )
        }) || own_file(ctx, cap, scope))
}

/// Whether a `Core\IO` read of a package's own file passes `fs.read` with no scope that covers it
/// (`rule:packaging/a-package-carries-only-its-source-and-what-it-lists`): `cap` is `fs.read`, and
/// the own-file word the call site was compiled with is the word of `scope`'s path, resolved again
/// now. Asked only after the operator's scope said no, so a read the scope covers resolves nothing
/// twice. **Cost:** one resolution and one hash, for a refused read inside a read that has a word.
fn own_file(ctx: &Ctx, cap: Cap, scope: Scope<'_>) -> bool {
    let Scope::Path(path) = scope else {
        return false;
    };
    cap == Cap::FsRead
        && ctx.has_own_file()
        && nvs_config::capability::resolved(path, &nvs_config::resolve::Disk)
            .is_some_and(|at| ctx.owns_file(&at))
}

/// The longest path or host a denial writes whole, in bytes: the longest path Windows opens is
/// 32767 UTF-16 units, no other system opens a longer one, and a host name is at most 253 bytes.
const SCOPE_BYTES: usize = 32 << 10;

/// `rule:security/denial-is-a-runtime-error`'s message. The capability's name comes first after the member because the reader is usually
/// the operator, and that string is what they are about to paste into a configuration file.
///
/// **The second line is the line to add and where**: [`nvs_config::capability::grant_line`]'s
/// line, the table it is written under, which is [`Cap::family`] because a dotted capability name
/// and a `[capabilities.<family>]` block are the same TOML input, and `nvs.toml`. A refusal is the
/// documentation its reader is already looking at, and a line they can paste is what turns "which
/// is not granted" into an instruction.
///
/// It rides on the message rather than on the record an uncaught throw renders, which is what
/// `rule:security/denial-is-a-runtime-error` costs: a denial is catchable, so most of them are read
/// by a program rather than by the floor, and a help line the floor owned would be absent from
/// exactly the path — `catch`, then log `$e->message` — that an operator debugs from. The price is
/// that a program comparing `$e->message` against a literal compares two lines.
///
/// **A path or host past [`SCOPE_BYTES`] is cut and has no help line.** Both lines copy the scope,
/// so an 8 MiB path would hold its own size several times over inside the message's `format!`.
/// No grant could name such a scope, so the help line is dropped and the subject quotes it through
/// [`crate::quoted`]. A scope within the bound is written whole, because it is the text the
/// operator pastes. **What it spends:** one length comparison per denial.
/// Whether `message` is a denial this module wrote: [`denial`]'s capability that is not granted, or
/// the address table's `net.internal` refusal. A recorded request names its cause with it
/// ([`crate::spool::Refused::thrown`]). Both sentences are written in this module alone, so the two
/// cannot drift apart unnoticed: `a_refusal_cause_is_read_off_every_denial` writes each. A record's
/// message may be cut inside a long path ([`crate::floor::bounded`]), and such a one counts too.
#[must_use]
pub fn is_denial(message: &str) -> bool {
    let first = message.lines().next().unwrap_or_default();
    let ends = first.ends_with("which is not granted") || crate::floor::is_cut(first);
    (first.contains(" needs the capability `") && ends)
        || (first.contains(" cannot connect to ")
            && first.contains("`net.internal` does not except"))
}

fn denial(cap: Cap, scope: Scope<'_>, member: &str) -> String {
    let name = cap.name();
    let text = match scope {
        Scope::Path(path) => Some(path.to_string_lossy()),
        Scope::Host(host) | Scope::Name(host) => Some(std::borrow::Cow::Borrowed(host)),
        Scope::Unscoped | Scope::Endpoint(_) => None,
    };
    if let Some(text) = text.filter(|text| text.len() > SCOPE_BYTES) {
        return format!(
            "{member} needs the capability `{name}` for {}, which is not granted",
            crate::quoted(&text)
        );
    }
    let subject = match scope {
        Scope::Unscoped => format!("{member} needs the capability `{name}`, which is not granted"),
        Scope::Path(path) => format!(
            "{member} needs the capability `{name}` for {}, which is not granted",
            path.display()
        ),
        Scope::Host(host) | Scope::Name(host) => {
            format!("{member} needs the capability `{name}` for {host}, which is not granted")
        }
        Scope::Endpoint(endpoint) => {
            format!("{member} needs the capability `{name}` for {endpoint}, which is not granted")
        }
    };
    let header = cap.header("capabilities");
    let line = nvs_config::capability::grant_line(cap, scope);
    format!("{subject}\nhelp: add `{line}` under `{header}` in nvs.toml")
}

/// `rule:http-server/allow-url-pins-the-address`'s outbound door: the first address
/// `host` is approved to be reached at, once [`Cap::NetConnect`] has been shown to cover the name
/// and `rule:security/net-address-policy` has been shown to cover every address that name answered.
///
/// [`pin_host_addresses`] is this same door answering the whole approved set, which is what
/// `Core\Http\Target` carries; this one is for a member that connects to a single address, and the
/// address it hands back is the head of that set.
///
/// **The address is the answer, and that is the rule's load-bearing part.** A door that said only "yes"
/// would leave a gap between this check and the connection in which a second DNS resolution could
/// answer differently — the rebinding attack — so the caller is handed the address that was
/// approved and connects to *that*. Every retry of a call reuses it and only a redirect hop asks
/// again (`rule:http-server/retry-is-opt-in-jittered-and-closed`).
///
/// **Here rather than in `nvs-stdlib`**, for `rule:security/the-policy-lives-in-the-capability`'s
/// reason and for this crate's: the policy is one
/// policy across `Core\Http`, `Core\Net` and `Core\Db::open`, and resolution is an operating-system
/// effect, which every `Core` member reaches through a door in this module and through nothing
/// else.
///
/// **The lookup is the only part of this that leaves the thread.** The grant is asked here, on the
/// core, before any name is looked up; the lookup goes through whatever [`install_resolver`] put on
/// this thread, which on a worker is a handoff to the blocking pool
/// (`rule:http-server/a-core-is-never-blocked-on-a-syscall`); and the denied-range table is asked back on the
/// core, once per address the name answered.
///
/// `member` is what a refusal names — see [`require`].
///
/// # Errors
///
/// [`require`]'s catchable `RuntimeError` when the configuration does not grant `net.connect` for
/// `host`; a `RuntimeError` when the name resolves to no address at all; and a `RuntimeError`
/// naming the range when **any** address the name answered is one
/// `rule:security/net-address-policy` denies and this deployment's
/// `net.internal` does not except ([`nvs_config::tree::CapNet::internal`]) — one denied address
/// refuses the whole host. The order is the point: a host outside the grant is refused before it is
/// looked up, so an ungranted program cannot use this door as a resolver. A `TimeoutError` when
/// the lookup is still running at `deadline`, as [`pinned_addresses`] says.
pub fn pin_host(
    ctx: &Ctx,
    host: &str,
    member: &str,
    deadline: Option<std::time::Instant>,
) -> Result<std::net::IpAddr, Fault> {
    require(ctx, Cap::NetConnect, Scope::Host(host), member)?;
    pinned_address(ctx, host, member, deadline)
}

/// [`pin_host`]'s whole answer: every address `host` resolved to that the address policy approves, in the
/// resolver's order and at most [`PINNED_ADDRESSES`] of them.
///
/// `rule:http-server/an-outbound-call-tries-every-approved-address` is what the set is for — a call
/// falls back across it when the first address does not connect, and a retry reuses it rather than
/// resolving again, so a retried call still performs exactly one lookup. The set is never empty: a
/// name answering nothing is the error below rather than an approval of no addresses.
///
/// # Errors
///
/// [`pin_host`]'s, in the same order — the grant before the lookup, and one denied address refusing
/// the whole host.
pub fn pin_host_addresses(
    ctx: &Ctx,
    host: &str,
    member: &str,
    deadline: Option<std::time::Instant>,
) -> Result<Vec<std::net::IpAddr>, Fault> {
    require(ctx, Cap::NetConnect, Scope::Host(host), member)?;
    pinned_addresses(ctx, host, member, deadline)
}

/// The address `host` resolves to, and nothing asked about it — [`pinned_address`]'s first half,
/// for the doors whose endpoint an operator wrote into root-owned configuration.
///
/// `rule:config/cache-shared-is-the-grant-over-the-configured-store` is why one exists: a store the
/// operator named is authorized by that naming, so the grant over it is asked at the door and
/// `rule:security/net-address-policy`'s denied-range table is not asked at all — the table exists to keep a *program-supplied* endpoint
/// away from the local machine, which is precisely where such a store usually lives. Splitting it
/// out rather than resolving in `nvs-stdlib` keeps `rule:security/capability-check-at-the-door`'s
/// shape: name resolution is an operating-system effect, and every `Core` member reaches one
/// through this module.
///
/// It answers no policy question, so a caller that has not already shown its own grant is calling
/// the wrong function — [`pin_host`] is the one for an endpoint a program named.
///
/// # Errors
///
/// [`resolve_addresses`]'s: a `RuntimeError` when the name resolves to no address at all, and a
/// `TimeoutError` when the lookup is still running at `deadline`. Every refusal
/// [`pinned_address`] can add is one this door's callers do not ask.
pub fn resolve_host(
    host: &str,
    member: &str,
    deadline: Option<std::time::Instant>,
) -> Result<std::net::IpAddr, Fault> {
    resolve_addresses(host, member, deadline)?
        .into_iter()
        .next()
        .ok_or_else(|| unresolved(host, member))
}

/// How many of the addresses one name answers an approval keeps.
///
/// **Eight**, which is `rule:http-server/an-outbound-call-tries-every-approved-address`'s number:
/// falling back across the set is what a name's second address is for, and a set as long as
/// whatever a resolver felt like answering is a connect budget nothing bounds. The cap is applied in
/// the resolver's order and before the policy is asked, so a caller holds the head of the answer
/// rather than a sample of it.
pub const PINNED_ADDRESSES: usize = 8;

/// The most bytes a host may have. A DNS name has at most 253 characters and a dot at its end
/// (RFC 1035 § 2.3.4), and an address is shorter.
pub const HOST_BYTES: usize = 254;

/// The refusal of a host past [`HOST_BYTES`], before anything copies it.
///
/// The lookup copies the host for its own thread, and each error about it has the whole text. No ask
/// of the memory limit sees those copies, so the length is judged first and the error has no part of
/// the host.
///
/// **Cost:** one length comparison per lookup.
fn long_host(host: &str, member: &str) -> Result<(), Fault> {
    let bytes = host.len();
    if bytes <= HOST_BYTES {
        return Ok(());
    }
    Err(Fault::thrown(format!(
        "{member} cannot use a host with {bytes} bytes. A host name or an address has at most \
         {HOST_BYTES} bytes."
    )))
}

/// How a name becomes addresses, for the crate that has a pool to hand the lookup to.
///
/// `rule:http-server/a-core-is-never-blocked-on-a-syscall` sends name resolution to the blocking
/// pool, and this crate is the bottom of the tree: it cannot reach `nvs_host`, where that pool
/// lives. So the handoff arrives as a function pointer, [`install_resolver`] installs it, and every
/// door here reaches it through [`resolve_addresses`]. An [`std::io::Error`] and an empty answer are
/// the same outcome to a caller — the name has no address — and the sentence it reads is the door's
/// either way.
///
/// The instant is the latest the caller waits, by `rule:http-server/time-is-bounded-inside-a-helper`:
/// a lookup still running then is left to finish on its own thread, and the caller reads an error.
/// `None` waits for the answer. A `ResourceBusy` error is a lookup that was not started, because
/// too many earlier ones are still running that way.
pub type Resolver = fn(&str, Option<std::time::Instant>) -> std::io::Result<Vec<std::net::IpAddr>>;

thread_local! {
    /// This thread's resolver, or none, in which case [`lookup_on_this_thread`] is it.
    ///
    /// Per thread rather than per process, which is what makes the fallback *exact* rather than
    /// merely safe: a worker installs a resolver that hands the lookup to its own pool, and a thread
    /// that is not a worker — a test, a CLI path — has no core to protect and resolves inline, which
    /// is what `nvs_host::blocking::run` does off a core anyway.
    static RESOLVER: std::cell::Cell<Option<Resolver>> = const { std::cell::Cell::new(None) };
}

/// Installs `resolver` as this thread's, replacing whatever was installed before it.
///
/// Called once per worker thread at boot, by the crate that owns the blocking pool. Nothing on the
/// request path installs anything, so the answer a door gets is fixed for the life of the thread.
pub fn install_resolver(resolver: Resolver) {
    RESOLVER.with(|slot| slot.set(Some(resolver)));
}

/// Every address `host` answers, resolved **on this thread** — the lookup a [`Resolver`] wraps, and
/// the one spelling of it in the tree.
///
/// `nvs-host` calls this from inside its pool, so that the grammar of resolution stays here beside
/// the policy that judges what comes back rather than being written a second time in the crate that
/// owns the handoff.
///
/// # Errors
///
/// Whatever the platform resolver reported. A caller turns it into the door's own sentence, since
/// only the door knows which member to name.
pub fn lookup_on_this_thread(host: &str) -> std::io::Result<Vec<std::net::IpAddr>> {
    use std::net::ToSocketAddrs;

    Ok((host, 0_u16)
        .to_socket_addrs()?
        .map(|socket| socket.ip())
        .collect())
}

/// [`lookup_on_this_thread`] as a [`Resolver`]: off a worker there is no other thread to leave a
/// lookup on, so the deadline is not read.
fn lookup_inline(
    host: &str,
    _deadline: Option<std::time::Instant>,
) -> std::io::Result<Vec<std::net::IpAddr>> {
    lookup_on_this_thread(host)
}

/// Every address `host` resolves to that a door will carry: the resolver's order, no address twice,
/// and at most [`PINNED_ADDRESSES`] of them.
///
/// It answers no policy question — [`pinned_addresses`] is the one that does — and a host given as
/// an IP address is a set of one that reaches no resolver at all, on a core or off it, because there is nothing for a
/// lookup to answer differently.
///
/// # Errors
///
/// A `RuntimeError` for a host past [`HOST_BYTES`]. A `RuntimeError` when the name answers no
/// address, which is also what a resolver's own failure looks like from here. It is one too when the
/// resolver started no lookup, because too many earlier ones still run past their time limit. A
/// `TimeoutError` when the lookup is still running at `deadline`.
pub fn resolve_addresses(
    host: &str,
    member: &str,
    deadline: Option<std::time::Instant>,
) -> Result<Vec<std::net::IpAddr>, Fault> {
    use std::net::IpAddr;

    long_host(host, member)?;
    // A bracketed IPv6 address is written `[::1]` inside an authority and is not one anywhere else,
    // so the brackets come off before the address is read and stay off afterwards.
    let bare = host
        .strip_prefix('[')
        .and_then(|held| held.strip_suffix(']'))
        .unwrap_or(host);
    if let Ok(literal) = bare.parse::<IpAddr>() {
        return Ok(vec![literal]);
    }

    let resolver = RESOLVER.with(std::cell::Cell::get).unwrap_or(lookup_inline);
    let answered = match resolver(host, deadline) {
        Ok(answered) => answered,
        // The caller's own instant passed. A name server's timeout before it is a failed lookup.
        Err(err)
            if err.kind() == std::io::ErrorKind::TimedOut
                && deadline.is_some_and(|at| std::time::Instant::now() >= at) =>
        {
            return Err(Fault::thrown_as(
                crate::ThrownClass::Timeout,
                format!("{member} ran out of time while it resolved {host}"),
            ));
        }
        Err(err) if err.kind() == std::io::ErrorKind::ResourceBusy => {
            return Err(Fault::thrown(format!(
                "{member} did not look up {host}: too many earlier name lookups still wait for a \
                 name server after their time limit"
            )));
        }
        Err(_) => Vec::new(),
    };
    let mut kept: Vec<IpAddr> = Vec::new();
    for address in answered {
        if kept.len() == PINNED_ADDRESSES {
            break;
        }
        // The same address twice is one connect attempt and not two: a resolver answering the same
        // machine under two records, or the same record over both families, is ordinary.
        if !kept.contains(&address) {
            kept.push(address);
        }
    }
    if kept.is_empty() {
        return Err(unresolved(host, member));
    }
    Ok(kept)
}

/// The sentence a name with no address gets, from whichever door asked for it.
fn unresolved(host: &str, member: &str) -> Fault {
    Fault::thrown(format!(
        "{member} could not resolve {host}, so there is no address to pin"
    ))
}

/// [`pin_host`]'s second half on its own: [`resolve_addresses`] once, and the whole host refused if
/// `rule:security/net-address-policy`'s table denies any address the name answered.
///
/// **Split out because one member asks the capability question differently and the address
/// question identically.** `Core\Db::open`'s grant is `db.open`, whose scope is the host its
/// settings object named (`rule:core-classes/db-capabilities`), so asking
/// `net.connect` as well would demand a second grant for the same host; what that rule does say is that
/// an `open` target "stays subject to that policy in full", and *that* policy is this function.
/// Calling [`pin_host`] there instead would collapse two capabilities into one, and re-implementing
/// the range check beside it would be a second home for the rule — which is the reason this is a
/// door here rather than a few lines in `nvs-stdlib`.
///
/// Every caller still owes its own capability check first, and every caller in this module makes
/// it before it reaches here: a host outside the grant is refused before it is looked up, so an
/// ungranted program cannot use this as a resolver.
///
/// `deadline` is the caller's own time limit, and the lookup ends at the earlier of it and the
/// request's wall deadline (`rule:http-server/one-deadline-covers-the-whole-call`). It is a
/// parameter and not an option, so a member with a limit cannot forget to pass it. `None` is a
/// member that has none.
///
/// # Errors
///
/// A `RuntimeError` for a host past [`HOST_BYTES`]; a
/// `RuntimeError` when `host` is a socket path, which is a target this door cannot authorize
/// whatever the roster holds — the grant over one is `Cap::NetLocal`, asked of a path by the member
/// that takes a path; a `RuntimeError` when the name resolves to no address at all; and a
/// `RuntimeError` naming the range when the address it resolves to is one the address policy denies
/// and this deployment's `net.internal` does not except. A `TimeoutError` when the lookup is
/// still running at the earlier instant.
pub fn pinned_addresses(
    ctx: &Ctx,
    host: &str,
    member: &str,
    deadline: Option<std::time::Instant>,
) -> Result<Vec<std::net::IpAddr>, Fault> {
    // The refusal of a socket path quotes it, so the length comes first.
    long_host(host, member)?;
    // `rule:config/a-unix-socket-is-admitted-only-where-an-operator-wrote-it`: a socket path is a
    // way onto the local machine that the denied-range table cannot see, because there is no address for it to
    // match. It is refused here, in front of the resolution and of every caller's socket, so the
    // answer is the same whether or not anything is bound at the path -- a refusal that had to open
    // the path first would report the difference, and the difference is what a probe reads. A
    // separator is the whole test: no name and no IP address carries one, where a list of the
    // sockets a host keeps would be wrong on the machine nobody tested.
    if host.contains('/') || host.contains('\\') {
        return Err(Fault::thrown(format!(
            "{member} refuses `{host}`: a socket path is not something this door can authorize, \
             since the address policy `net.connect` carries has no address to read — the grant \
             that answers a socket path is `net.local`, and it is asked by the member that takes \
             a path rather than by this one, which takes a host"
        )));
    }

    // A lookup that ends at the request's wall deadline is this door's own error, and the
    // request's flag stops it at its next poll.
    let addresses = resolve_addresses(host, member, ctx.off_core_by(deadline))?;

    // `rule:security/net-address-policy`'s table, less whatever this deployment excepted from it with `net.internal`, asked of
    // every address the name answered: one denied refuses the whole host and names that address,
    // per `rule:http-server/an-outbound-call-tries-every-approved-address`. A context with no
    // snapshot, and one whose snapshot grants no capability at all, both get the table itself -- an
    // exception is something an operator wrote, so its absence is the default and not a reason to
    // skip the question.
    for &address in &addresses {
        let refused = match ctx.config() {
            Some(config) => config.authority().address_refused(address),
            None => nvs_config::capability::denied_by_default(address),
        };
        if let Some(range) = refused {
            let line = nvs_config::capability::internal_line(address);
            return Err(Fault::thrown(format!(
                "{member} cannot connect to {address}: it is {range}, which `net.internal` does \
                 not except\nhelp: add `{line}` under `[capabilities.net]` in nvs.toml"
            )));
        }
    }

    Ok(addresses)
}

/// [`pinned_addresses`]'s first address: the head of the approved set, for a door whose member
/// connects to one address and a caller that has already shown its own grant.
///
/// # Errors
///
/// [`pinned_addresses`]'s, unchanged — every address the name answered is still judged, so the
/// address this hands back is the first of a set none of which was refused.
pub fn pinned_address(
    ctx: &Ctx,
    host: &str,
    member: &str,
    deadline: Option<std::time::Instant>,
) -> Result<std::net::IpAddr, Fault> {
    pinned_addresses(ctx, host, member, deadline)?
        .into_iter()
        .next()
        .ok_or_else(|| unresolved(host, member))
}

/// The read door: the file at `path`, open for reading, once [`Cap::FsRead`] has been shown to
/// cover it.
///
/// The open handle rather than the bytes, because one door has to serve a whole-file read and an
/// incremental one alike, and the capability question belongs to the *handle*: a descriptor already
/// open is a descriptor already checked, so nothing downstream of this call has to ask again.
///
/// `member` is what a refusal names — see [`require`].
///
/// # Errors
///
/// [`require`]'s catchable `RuntimeError` when the configuration does not grant `fs.read` for
/// `path`, or [`io_failure`]'s `IOError` when the open itself fails. The order is the point: a path
/// outside the grant is refused as a capability whether or not it exists, so a program cannot use
/// the difference between the two messages to probe a directory it was never allowed to read.
/// The open is [`resolve`]'s path through [`crate::beneath`], so a link planted after the check
/// fails it. A served request that has its share of descriptors open gets an `IOError` here, from
/// [`open`] and from [`create`] ([`Ctx::room_for_handle`]).
pub fn open_read(ctx: &Ctx, path: &Path, member: &str) -> Result<File, Fault> {
    let at = resolve_file(ctx, path, &[Cap::FsRead], member)?;
    ctx.room_for_handle(member)?;
    nvs_footprint::file(path);
    crate::beneath::open_file(&at, crate::beneath::Mode::Read)
        .map_err(|err| io_failure(member, path, &err))
}

/// What a program asked an open handle for, and so which capability [`open`] has to show.
///
/// Declared here rather than in `nvs-stdlib` because the capability question is this module's and
/// the answer differs per variant: a door that took an already-built [`std::fs::OpenOptions`] could
/// not ask what the caller intended, since nothing on that type reports back what was set. The
/// surface enum a program writes is `Core\IO::FileMode`, which maps onto this one and adds nothing —
/// the two are separate so that `nvs-runtime` does not learn a spelling from the standard library's
/// roster, exactly as [`Scope`] is `nvs_config`'s rather than a `Core` type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Reading only, from the start of an existing file: `fs.read`.
    Read,
    /// Writing only, truncating what was there and creating the path if it is not: `fs.write`.
    Write,
    /// Writing only, at the end of the file, creating the path if it is not: `fs.write`.
    Append,
    /// Reading and writing, creating the path if it is not and truncating nothing: **both**
    /// `fs.read` and `fs.write`, because a handle that can do either is a handle that can do both.
    ReadWrite,
}

/// The handle door: the file at `path`, open for what `access` names, once every capability that
/// access needs has been shown to cover it.
///
/// This is [`open_read`] generalised to the writing accesses, and the split between them is
/// deliberate: `open_read` is the whole-file read every `Core\IO` reader shares, and this is the one
/// a `Core\IO\File` handle comes out of. A writing open **creates** the path it names, which
/// [`write()`]'s own doc calls a reason to keep the create on the door's side — it is on this side
/// too, because the check below runs before anything is opened. Every access opens the path
/// [`resolve`] checked, through [`crate::beneath`], so no link planted after the check is followed.
///
/// A descriptor this answers with is a descriptor already checked: nothing downstream asks the
/// capability question again, which is why `Core\IO\File`'s own members declare no capability of
/// their own.
///
/// # Errors
///
/// [`require`]'s catchable `RuntimeError` when the configuration does not grant a capability
/// `access` needs for `path`, or [`io_failure`]'s `IOError` when the open itself fails. The
/// capability is checked first for [`open_read`]'s reason, and for [`Access::ReadWrite`] both are
/// checked before either is used, so a path granted for reading and not for writing refuses as a
/// capability rather than as a failed open.
pub fn open(ctx: &Ctx, path: &Path, access: Access, member: &str) -> Result<File, Fault> {
    let caps: &[Cap] = match access {
        Access::Read => &[Cap::FsRead],
        Access::Write | Access::Append => &[Cap::FsWrite],
        Access::ReadWrite => &[Cap::FsRead, Cap::FsWrite],
    };
    let at = resolve_file(ctx, path, caps, member)?;
    ctx.room_for_handle(member)?;
    if matches!(access, Access::Read | Access::ReadWrite) {
        nvs_footprint::file(path);
    }
    let mode = match access {
        Access::Read => crate::beneath::Mode::Read,
        Access::Write => crate::beneath::Mode::Truncate,
        Access::Append => crate::beneath::Mode::Append,
        // No truncate: a read-write handle that emptied the file before its
        // holder had read a byte is `fopen`'s `w+`, and the mode a program
        // reaches for when it wants both is the one that keeps what is there.
        Access::ReadWrite => crate::beneath::Mode::ReadWrite,
    };
    crate::beneath::open_file(&at, mode).map_err(|err| io_failure(member, path, &err))
}

/// The streaming-write door: a handle on `path`, ready to become the whole of its content, once
/// [`Cap::FsWrite`] has been shown to cover it.
///
/// [`write()`] hands back the finished effect because it already holds every byte; this is the same
/// door for a caller that does not — `Core\IO::writeStream` writes what it is handed as it is handed
/// it, so the handle has to cross. The create is still on this side of it, which is [`write()`]'s own
/// reason for taking the bytes.
///
/// **`overwrite` is a parameter rather than another [`Access`] case**, because that enum is
/// `Core\IO::FileMode`'s cases and nothing else: a case no mode spells would be a variant the
/// surface enum could never produce. And **`overwrite == false` refuses through the operating
/// system** — `create_new`, which is `O_EXCL` — rather than through an [`exists`] call first: a check
/// followed by a create is a window another process can create the file in, and `rule:core-classes/io-write-stream` makes
/// this the default precisely because the destination is usually named by a client.
///
/// # Errors
///
/// [`require`]'s catchable `RuntimeError` when the configuration does not grant `fs.write` for
/// `path`, checked before anything is created for [`write()`]'s reason. [`io_failure`]'s `IOError`
/// when the create itself fails — including `AlreadyExists`, which is what a refused overwrite is.
pub fn create(ctx: &Ctx, path: &Path, overwrite: bool, member: &str) -> Result<File, Fault> {
    let at = resolve_file(ctx, path, &[Cap::FsWrite], member)?;
    ctx.room_for_handle(member)?;
    crate::beneath::create_file(&at, overwrite).map_err(|err| io_failure(member, path, &err))
}

/// The write doors' check: [`resolve`] for [`Cap::FsWrite`].
///
/// # Errors
///
/// [`resolve`]'s.
fn resolve_write(ctx: &Ctx, path: &Path, member: &str) -> Result<PathBuf, Fault> {
    resolve(ctx, path, &[Cap::FsWrite], member)
}

/// The opening doors' check: `path` resolved once, and each of `caps` asked about that resolved
/// path as it is written, which is the path the caller then opens with [`crate::beneath`].
///
/// **One resolution, and the open follows no link** (`rule:security/writes-open-beneath-a-handle`).
/// [`require`] resolves the path inside the grant check, and a door that then opened the path by
/// name would resolve it a second time. A folder replaced by a link between the two would be
/// followed outside the grant. Here the check and the open use the same resolved path, and a link
/// planted after the check fails the open.
///
/// # Errors
///
/// [`relative_refusal`]'s `RuntimeError` for a path with no root, and [`require`]'s `RuntimeError`
/// when the grant does not cover the resolved path. When no ancestor of `path` resolves at all,
/// [`require`]'s answer on `path` decides: its denial when the grant does not cover it, or an
/// `IOError` when it does, because then there is nothing to open.
fn resolve(ctx: &Ctx, path: &Path, caps: &[Cap], member: &str) -> Result<PathBuf, Fault> {
    relative_refusal(path, member)?;
    device_refusal(path, member)?;
    alias_refusal(path, member)?;
    let at = nvs_config::capability::resolved(path, &nvs_config::resolve::Disk);
    allow(ctx, path, at, caps, member)
}

/// [`resolve`] for a door that opens a file, which a path ending with a separator never names.
///
/// The resolved path has no separator at its end, so it would open a file named like the folder
/// that path spells. This checks the path as the program wrote it, after the grant, so a path
/// outside the grant is still refused as a capability.
///
/// # Errors
///
/// [`resolve`]'s, or an `IOError` for a path that ends with a separator.
fn resolve_file(ctx: &Ctx, path: &Path, caps: &[Cap], member: &str) -> Result<PathBuf, Fault> {
    let at = resolve(ctx, path, caps, member)?;
    separator_refusal(path, member)?;
    Ok(at)
}

/// The `IOError` for a file's path that ends with a separator, which only a folder's may.
fn separator_refusal(path: &Path, member: &str) -> Result<(), Fault> {
    if !path
        .as_os_str()
        .to_string_lossy()
        .ends_with(std::path::is_separator)
    {
        return Ok(());
    }
    let err = std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        "a path that ends with a separator names a folder, not a file",
    );
    Err(io_failure(member, path, &err))
}

/// The door of a file that is sent after the call returns: what is at `path`, and the resolved
/// path [`Cap::FsRead`] was checked on.
///
/// The caller hands that path to [`crate::host::FileBody`], whose open follows no link, so a link
/// planted between this check and the send fails the send
/// (`rule:security/writes-open-beneath-a-handle`). A folder is an answer here and no error, so
/// the member words that refusal itself.
///
/// # Errors
///
/// [`metadata`]'s, and an `IOError` for a file whose path ends with a separator.
pub fn file_to_send(
    ctx: &Ctx,
    path: &Path,
    member: &str,
) -> Result<(crate::host::FileBody, Metadata), Fault> {
    let at = resolve(ctx, path, &[Cap::FsRead], member)?;
    nvs_footprint::exists(path);
    let found = crate::beneath::metadata(&at).map_err(|err| io_failure(member, path, &err))?;
    if found.is_file() {
        separator_refusal(path, member)?;
    }
    Ok((crate::host::FileBody::new(path, &at), found))
}

/// The door of a file the engine itself writes for the program: the resolved path `cap` was
/// checked on. [`crate::TraceSink::create`] and [`crate::Profiler::create`] open that path and
/// follow no link, so a link planted after this check fails the create. A Unix socket's path is
/// checked here too, and `connect_local` and `bind_local` open it.
///
/// # Errors
///
/// [`create`]'s before its open, with `cap` in place of `fs.write`.
pub fn resolve_for(ctx: &Ctx, cap: Cap, path: &Path, member: &str) -> Result<PathBuf, Fault> {
    resolve_file(ctx, path, &[cap], member)
}

/// [`resolve_write`] for a door that changes the name itself rather than the file it names: the
/// parent of `path` resolved, and its last name kept as written.
///
/// [`rename`] moves the entry, and [`remove_file`] and [`remove_dir`] remove it, so a link at the
/// name is the entry to move, replace or remove. Resolving it would put the link's target in its
/// place, and a rename onto a link would then replace the file the link points at.
///
/// # Errors
///
/// [`resolve`]'s.
fn resolve_name(ctx: &Ctx, path: &Path, member: &str) -> Result<PathBuf, Fault> {
    relative_refusal(path, member)?;
    device_refusal(path, member)?;
    alias_refusal(path, member)?;
    let at = match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => {
            nvs_config::capability::resolved(parent, &nvs_config::resolve::Disk)
                .map(|parent| parent.join(name))
        }
        _ => None,
    };
    let at = allow(ctx, path, at, &[Cap::FsWrite], member)?;
    match on_the_way_refusal(&at, path, member) {
        Some(message) => Err(Fault::thrown(message)),
        None => Ok(at),
    }
}

/// The grant check [`resolve`] and [`resolve_name`] share: each of `caps` on `at`, the resolved
/// spelling of `path`, or `None` when it did not resolve. The first capability not granted is the
/// one the denial names.
fn allow(
    ctx: &Ctx,
    path: &Path,
    at: Option<PathBuf>,
    caps: &[Cap],
    member: &str,
) -> Result<PathBuf, Fault> {
    let Some(at) = at else {
        for &cap in caps {
            require(ctx, cap, Scope::Path(path), member)?;
        }
        let err = std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "no ancestor of this path could be resolved",
        );
        return Err(io_failure(member, path, &err));
    };
    for &cap in caps {
        if !allows_at(ctx, cap, &at) {
            return Err(Fault::thrown(denial(cap, Scope::Path(path), member)));
        }
    }
    if let Some(message) = data_folder_refusal(&at, path, member) {
        return Err(Fault::thrown(message));
    }
    Ok(at)
}

/// [`allow`]'s grant question for one capability on the resolved path `at`, with no message: the
/// grant, this context's temporary folders, and for `fs.read` the program's own files. It does not
/// ask [`reserved::holding`]. [`read_dir`] asks this for each entry it lists.
fn allows_at(ctx: &Ctx, cap: Cap, at: &Path) -> bool {
    ctx.grants_allow(cap)
        && (ctx.config().is_some_and(|config| {
            config
                .authority()
                .with_temporary(ctx.temporary_dirs())
                .allows_resolved(cap, at)
        }) || (cap == Cap::FsRead && ctx.owns_file(at)))
}

/// The write door: `bytes` become the whole content of `path`, once [`Cap::FsWrite`] has been
/// shown to cover it.
///
/// The finished effect rather than an open handle, unlike [`open_read`], because a write *creates*
/// the path it names: the argument side of `rule:security/path-scope-canonicalise-then-prefix`, in
/// `nvs_config::capability`, resolves the deepest existing ancestor precisely so this check can happen before anything is created, and handing back a
/// handle would put the create on the caller's side of the door.
///
/// # Errors
///
/// [`require`]'s catchable `RuntimeError` when the configuration does not grant `fs.write` for
/// `path`, or [`io_failure`]'s `IOError` when the write itself fails.
pub fn write(ctx: &Ctx, path: &Path, bytes: &[u8], member: &str) -> Result<(), Fault> {
    let at = resolve_file(ctx, path, &[Cap::FsWrite], member)?;
    crate::beneath::create_file(&at, true)
        .and_then(|mut file| std::io::Write::write_all(&mut file, bytes))
        .map_err(|err| io_failure(member, path, &err))
}

/// The copy door: `to` becomes a duplicate of `from`, once [`Cap::FsRead`] has been shown to cover
/// the source and [`Cap::FsWrite`] the destination.
///
/// **Two paths, two capabilities, and both are checked before either is used**, for [`open`]'s
/// reason: a source a program may read and a destination it may not write refuses as a capability
/// rather than half-way through an effect. The split is the honest one — a copy reads one name and
/// writes another — so a grant that opens a directory for reading never becomes a way to fill it.
///
/// **The destination is replaced if it is there**, exactly as [`write()`] replaces, and unlike
/// [`create`]'s `overwrite: false`: the difference is who names the path. A stream's destination is
/// usually a name a client supplied, and this one is a name the program wrote beside a source it
/// already holds.
///
/// The source is opened as [`open_read`] opens one, and the destination as [`write()`] opens one
/// (`rule:security/writes-open-beneath-a-handle`), and the source's permissions are copied onto it after its bytes. The byte count is not returned,
/// because `Core\IO::copy` has nothing to say about it.
///
/// **A destination that is the source itself is refused**, under any spelling and through a hard
/// link. The destination is opened without emptying it, the two handles are compared, and only a
/// destination that is another file is emptied. Emptying first would copy an empty file onto itself.
///
/// # Errors
///
/// [`require`]'s catchable `RuntimeError` when the configuration does not grant `fs.read` for
/// `from` or `fs.write` for `to`, or [`io_failure`]'s `IOError` when the source is not a file, the
/// two paths name one file, or the copy itself fails. The message names [`pair`]'s both-ends
/// spelling, because either end can be the one at fault.
pub fn copy(ctx: &Ctx, from: &Path, to: &Path, member: &str) -> Result<(), Fault> {
    let from_at = resolve_file(ctx, from, &[Cap::FsRead], member)?;
    let at = resolve_file(ctx, to, &[Cap::FsWrite], member)?;
    let fail = |err: &std::io::Error| io_failure(member, &pair(from, to), err);
    let refuse = |why: &str| fail(&std::io::Error::new(std::io::ErrorKind::InvalidInput, why));
    let mut source = crate::beneath::open_file(&from_at, crate::beneath::Mode::Read)
        .map_err(|err| fail(&err))?;
    let permissions = source.metadata().map_err(|err| fail(&err))?;
    if !permissions.is_file() {
        return Err(refuse("the source is not a file"));
    }
    let mut destination =
        crate::beneath::open_file(&at, crate::beneath::Mode::Write).map_err(|err| fail(&err))?;
    if crate::beneath::same_file(&source, &destination).map_err(|err| fail(&err))? {
        return Err(refuse("the source and the destination are the same file"));
    }
    destination
        .set_len(0)
        .and_then(|()| std::io::copy(&mut source, &mut destination))
        .and_then(|_| destination.set_permissions(permissions.permissions()))
        .map_err(|err| fail(&err))
}

/// The rename door: the name `from` becomes the name `to`, once [`Cap::FsWrite`] has been shown to
/// cover **both**.
///
/// `fs.write` on the source and not [`copy`]'s `fs.read`, which is the whole difference between the
/// two doors: a move takes the source away, and taking a file away is destroying it. A grant that
/// let a program read a directory would otherwise let it empty one.
///
/// **A rename across filesystems fails rather than falling back to a copy and a removal.** The
/// operating system's rename is atomic — the destination is the whole file or the old one — and a
/// copy followed by a delete is neither atomic nor the same failure surface. A program that wants
/// the fallback spells it with [`copy`] and [`remove_file`], which is two capability checks in the
/// order it chose.
///
/// Both ends are checked by [`resolve_name`] and renamed by [`crate::beneath::rename`]
/// (`rule:security/writes-open-beneath-a-handle`): a link at either end is the name that moves or is
/// replaced, and a link planted above either end after the check fails the rename.
///
/// # Errors
///
/// [`resolve_name`]'s catchable `RuntimeError` when the configuration does not grant `fs.write` for
/// either path, or [`io_failure`]'s `IOError` when the rename itself fails — nothing at the source,
/// a destination directory that is not there, or the two paths on different filesystems.
pub fn rename(ctx: &Ctx, from: &Path, to: &Path, member: &str) -> Result<(), Fault> {
    let source = resolve_name(ctx, from, member)?;
    let destination = resolve_name(ctx, to, member)?;
    crate::beneath::rename(&source, &destination)
        .map_err(|err| io_failure(member, &pair(from, to), &err))
}

/// [`rename`]'s door for a rename that never replaces: the name `from` becomes `to` only when
/// nothing is at `to`, once [`Cap::FsWrite`] has been shown to cover both.
///
/// The check that `to` is free and the rename are one call, [`crate::beneath::rename_new`], so a
/// name made at `to` after a check is never replaced. `Core\Zip::extract` renames each finished
/// entry's part file with it.
///
/// # Errors
///
/// [`rename`]'s, and an `IOError` when `to` already names anything, the source unchanged.
pub fn rename_new(ctx: &Ctx, from: &Path, to: &Path, member: &str) -> Result<(), Fault> {
    let source = resolve_name(ctx, from, member)?;
    let destination = resolve_name(ctx, to, member)?;
    crate::beneath::rename_new(&source, &destination)
        .map_err(|err| io_failure(member, &pair(from, to), &err))
}

/// The mkdir door: a directory exists at `path` when this returns, once [`Cap::FsWrite`] has been
/// shown to cover it.
///
/// **Missing parents are created, where [`remove_dir`] refuses to recurse**, and the asymmetry is
/// the point rather than an inconsistency. A recursive removal is one grant check standing in for a
/// whole tree of *destructions*, any one of which is unrecoverable; a recursive creation makes empty
/// directories that are all, necessarily, under the path the check just covered — a grant is a root,
/// so an ancestor of a granted path that this creates is one the grant already reaches through.
/// Nothing is destroyed and nothing outside the grant is touched.
///
/// **A directory that is already there is success, not a refusal.** The member's contract is that
/// the directory exists afterwards, and a refusal would leave every caller writing an [`exists`]
/// check in front of it — which is the window between a question and an act that [`create`]'s own
/// doc refuses to open. A *file* at the path is still a failure: that is not the directory the
/// caller asked for.
///
/// # Errors
///
/// [`require`]'s catchable `RuntimeError` when the configuration does not grant `fs.write` for
/// `path`, checked before anything is created for [`write()`]'s reason, or [`io_failure`]'s
/// `IOError` when the creation itself fails — a component that exists and is not a directory, a
/// folder replaced by a link after the check, or a permission the process lacks. The levels are
/// created from the root down by [`crate::beneath::create_dirs`], for [`resolve_write`]'s reason.
pub fn create_dir(ctx: &Ctx, path: &Path, member: &str) -> Result<(), Fault> {
    let at = resolve_write(ctx, path, member)?;
    crate::beneath::create_dirs(&at).map_err(|err| io_failure(member, path, &err))
}

/// The two ends of a [`copy`] or a [`rename`], as the one path [`io_failure`] names.
///
/// A two-path member has two candidate culprits and the operating system's error says which kind of
/// failure it was without saying which end it was about, so the message carries both, in the
/// direction the member reads. This is a spelling for a message and never a path anything opens.
fn pair(from: &Path, to: &Path) -> PathBuf {
    PathBuf::from(format!("{} -> {}", from.display(), to.display()))
}

/// The metadata door: what the operating system knows about `path`, once [`Cap::FsRead`] has been
/// shown to cover it.
///
/// Reading a file's size, kind or timestamps is reading the file, so this is the same capability
/// [`open_read`] asks for and not a weaker one: a program that can measure a path it was not granted
/// can enumerate a directory it was never allowed to open.
///
/// The whole [`Metadata`] rather than the one field a caller wants, because every question a
/// `Core\IO` metadata member asks is answered by one `stat` and a second door per field would be a
/// second syscall for the same permission.
///
/// # Errors
///
/// [`require`]'s catchable `RuntimeError` when the configuration does not grant `fs.read` for
/// `path`, or [`io_failure`]'s `IOError` when the `stat` itself fails — a path that is not there is
/// a failure here, because a member asking for a size has no answer for one.
///
/// The path is resolved once by [`resolve`] and read by [`crate::beneath::metadata`]
/// (`rule:security/writes-open-beneath-a-handle`), so a folder replaced by a link after the check
/// fails the read, and a link at the last name is not followed.
pub fn metadata(ctx: &Ctx, path: &Path, member: &str) -> Result<Metadata, Fault> {
    let at = resolve(ctx, path, &[Cap::FsRead], member)?;
    nvs_footprint::exists(path);
    crate::beneath::metadata(&at).map_err(|err| io_failure(member, path, &err))
}

/// The kind door: the [`Metadata`] at `path` if there is anything there, once [`Cap::FsRead`] has
/// been shown to cover it, and `None` if there is not.
///
/// Separate from [`metadata`] for the same reason [`exists`] is: **absence is an answer here, not a
/// failure**, because the members over this door — `Core\IO::isFile` and `Core\IO::isDirectory` — ask what
/// kind of thing is at a name, and *nothing* is a complete answer to that. It is one door rather
/// than an [`exists`] followed by a [`metadata`] so that the two questions are one `stat`: the pair
/// answers the wrong thing for a name something else removes between them, and a member whose
/// falsity depends on losing that race is not one this class will ship.
///
/// Only [`std::io::ErrorKind::NotFound`] becomes `None`. Every other failure stays a failure, so a
/// parent directory the process may not traverse throws here rather than reporting the name as
/// absent — which is the same line [`exists`] draws, and for the same reason: a `false` that can
/// mean *not allowed* tells a program nothing.
///
/// # Errors
///
/// [`require`]'s catchable `RuntimeError` when the configuration does not grant `fs.read` for
/// `path`, or [`io_failure`]'s `IOError` when the `stat` failed for any reason other than the path
/// not being there. The read is [`metadata`]'s, so a link at the last name that leads nowhere is
/// `None`.
pub fn metadata_if_present(
    ctx: &Ctx,
    path: &Path,
    member: &str,
) -> Result<Option<Metadata>, Fault> {
    let at = resolve(ctx, path, &[Cap::FsRead], member)?;
    nvs_footprint::exists(path);
    match crate::beneath::metadata(&at) {
        Ok(found) => Ok(Some(found)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(io_failure(member, path, &err)),
    }
}

/// The `realpath` door: what `path` resolves to **when every component of it already exists**,
/// once [`Cap::FsRead`] has been shown to cover it.
///
/// The other resolution door, and the difference from [`canonicalize`] is **only** what it does
/// about a path that is not there: that one answers by pinning the deepest existing ancestor,
/// because `Core\IO::within` has to prove containment for a name about to be created, and this one
/// refuses, because `Core\IO::canonicalize` is `realpath` and `realpath` has no answer for a name
/// with nothing at it.
///
/// **The walk is the same walk**, and that is the load-bearing part rather than an implementation
/// detail: a class whose two resolving members answered different *spellings* of one file — a
/// verbatim `\\?\C:\…` from [`std::fs::canonicalize`] against a plain path from
/// [`nvs_config::capability::resolved`] — would hand a program comparing them a wrong answer on one
/// platform and a right one on the next. So existence is asked here as its own question and the
/// resolution is delegated, rather than reaching for the standard library's resolver and getting a
/// second spelling with it.
///
/// # Errors
///
/// [`require`]'s catchable `RuntimeError` when the configuration does not grant `fs.read` for
/// `path`, or [`io_failure`]'s `IOError` when there is nothing at `path` — including a symbolic
/// link that leads nowhere, since the `stat` follows it — or when nothing about the path could be
/// resolved.
pub fn resolve_existing(ctx: &Ctx, path: &Path, member: &str) -> Result<PathBuf, Fault> {
    let at = resolve(ctx, path, &[Cap::FsRead], member)?;
    nvs_footprint::exists(path);
    std::fs::metadata(&at).map_err(|err| io_failure(member, path, &err))?;
    Ok(at)
}

/// The existence door: whether anything is at `path`, once [`Cap::FsRead`] has been shown to cover
/// it.
///
/// Separate from [`metadata`] for the one reason that matters to a caller: **absence is an answer
/// here, not a failure.** Everything else about the two is the same, including which capability is
/// asked and that it is asked first — so a path outside the grant is refused whether or not it
/// exists, and the difference between a missing file and an unreadable one leaks nothing.
///
/// # Errors
///
/// [`require`]'s catchable `RuntimeError` when the configuration does not grant `fs.read` for
/// `path`, or [`io_failure`]'s `IOError` when the operating system could answer neither yes nor no —
/// a parent directory it will not traverse, for instance, which is not the same as "no".
///
/// It is [`metadata_if_present`] with the metadata dropped, so the read is [`metadata`]'s.
pub fn exists(ctx: &Ctx, path: &Path, member: &str) -> Result<bool, Fault> {
    metadata_if_present(ctx, path, member).map(|found| found.is_some())
}

/// The access door for reading: whether the operating system would let **this process** read what
/// is at `path`, once [`Cap::FsRead`] has been shown to cover it.
///
/// **The two gates answer differently on purpose, and this is the whole design of the pair.** The
/// capability is the configuration's answer to "may this program touch that name at all", and it
/// **refuses** — a path outside the grant throws here exactly as it does at every other door. Only
/// then does the member ask the operating system's question, which is about this process's uid, the
/// mode bits and the mount, and that one answers `false`. Folding the first into the second would
/// hand a program a boolean it could sweep the filesystem with to map its own configuration, which
/// is precisely the enumeration [`exists`] is behind a capability to prevent.
///
/// Absence is `false` and not a failure — a name that is not there is not readable, which is the
/// same answer PHP's `is_readable` gives and is what makes this member usable as a guard before a
/// read rather than a second thing to wrap in a `try`.
///
/// # Errors
///
/// [`require`]'s catchable `RuntimeError` when the configuration does not grant `fs.read` for
/// `path`. Nothing else: every operating-system outcome, absence included, is one of the two
/// booleans.
pub fn readable(ctx: &Ctx, path: &Path, member: &str) -> Result<bool, Fault> {
    access(ctx, path, Cap::FsRead, member)
}

/// [`readable`] and [`writable`]: the grant for `cap`, and then the operating system's answer about
/// the resolved path the grant was checked on. A granted path that does not resolve is `false`.
fn access(ctx: &Ctx, path: &Path, cap: Cap, member: &str) -> Result<bool, Fault> {
    relative_refusal(path, member)?;
    device_refusal(path, member)?;
    alias_refusal(path, member)?;
    let Some(at) = nvs_config::capability::resolved(path, &nvs_config::resolve::Disk) else {
        require(ctx, cap, Scope::Path(path), member)?;
        return Ok(false);
    };
    let at = allow(ctx, path, Some(at), &[cap], member)?;
    nvs_footprint::exists(path);
    Ok(permitted(&at, cap == Cap::FsWrite))
}

/// The access door for writing: whether the operating system would let **this process** write what
/// is at `path`, once [`Cap::FsWrite`] has been shown to cover it.
///
/// [`readable`]'s doc is the home of why the capability refuses where the operating system answers
/// `false`. What is decided *here* is which capability: `fs.write` and not `fs.read`, by the same
/// reading that puts `size` behind `fs.read` — a member's capability is about the effect its
/// question is *about*, and this question is entirely about writing. A program granted only reads
/// therefore cannot ask where it could write, which is the answer a read-only program has no use for
/// and an escaping one has every use for.
///
/// # Errors
///
/// [`require`]'s catchable `RuntimeError` when the configuration does not grant `fs.write` for
/// `path`, and nothing else.
pub fn writable(ctx: &Ctx, path: &Path, member: &str) -> Result<bool, Fault> {
    access(ctx, path, Cap::FsWrite, member)
}

/// Whether this process may write (or, for `write` false, read) what is at `path`, as the operating
/// system itself would decide it at the moment of the call.
///
/// **`access(2)` on Unix, and the read-only attribute on Windows**, which is exactly the split PHP's
/// own `is_readable`/`is_writable` make and for the same reason: only one of the two platforms has a
/// question to ask. Unix permission is a function of the process's real uid and gid against the mode
/// bits of the file *and* of every directory above it, so nothing short of the syscall answers it —
/// `std::fs::Permissions::readonly` is true only when no write bit is set for *anybody*, which says
/// nothing about whether this process is the owner. Windows has no uid in that sense at this layer:
/// a handle-based check would need a full access-token comparison against the DACL, and the
/// attribute is what its own CRT's `_waccess` reports.
///
/// **This is inherently a snapshot**, on both platforms and in PHP alike: the answer is about the
/// instant it was asked, and anything may change the permission before the caller acts on it. That
/// is a reason to prefer attempting the operation and catching the failure, and it is why this is a
/// door under a member rather than something any `Core` writer consults on a caller's behalf.
///
/// A path that cannot be spelled for the platform call — a Unix path holding an interior NUL — is
/// `false`, because there is nothing there for the answer to be about.
#[cfg(unix)]
fn permitted(path: &Path, write: bool) -> bool {
    use std::os::unix::ffi::OsStrExt;

    let Ok(name) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    let mode = if write { libc::W_OK } else { libc::R_OK };
    #[expect(
        unsafe_code,
        reason = "`access` reads the NUL-terminated string it is handed and nothing else, and \
                  `name` owns that allocation for the length of the call"
    )]
    let answer = unsafe { libc::access(name.as_ptr(), mode) };
    answer == 0
}

/// See the `unix` half above, which is the home of this pair's reasoning.
#[cfg(windows)]
fn permitted(path: &Path, write: bool) -> bool {
    let Ok(stat) = std::fs::metadata(path) else {
        return false;
    };
    !write || !stat.permissions().readonly()
}

/// The resolution door: what `path` actually names, once [`Cap::FsRead`] has been shown to cover
/// it: every `..` removed by [`nvs_config::capability::without_climbs`], and then every symlink
/// followed.
///
/// Behind `fs.read` and not behind nothing, because resolving a name *reads* the directories above
/// it: a program that can canonicalize a path it was never granted can learn which of its
/// components exist, which is the enumeration [`exists`] is refused for.
///
/// The walk is [`nvs_config::capability::resolved`] and not a second one. It answers for a path that
/// does not exist yet by pinning its deepest existing ancestor, which is what a `Core\IO::within`
/// over a name about to be created needs — and, more importantly, it is the **same** resolution
/// [`require`] just compared against the grant, so a member cannot prove containment about a
/// different path than the one it was allowed to touch.
///
/// # Errors
///
/// [`require`]'s catchable `RuntimeError` when the configuration does not grant `fs.read` for
/// `path`, or [`io_failure`]'s `IOError` when nothing about the path could be resolved, because not
/// even an ancestor of it exists.
pub fn canonicalize(ctx: &Ctx, path: &Path, member: &str) -> Result<PathBuf, Fault> {
    require(ctx, Cap::FsRead, Scope::Path(path), member)?;
    nvs_config::capability::resolved(path, &nvs_config::resolve::Disk).ok_or_else(|| {
        io_failure(
            member,
            path,
            &std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "no ancestor of this path could be resolved",
            ),
        )
    })
}

/// The enumeration door: what the directory at `path` holds, once [`Cap::FsRead`] has been shown
/// to cover the directory itself.
///
/// `rule:core-classes/io-a-listing-shows-what-the-program-may-read`: the listing is sorted by the
/// bytes of each name, and it leaves out every entry the read door would refuse.
///
/// The directory itself goes through [`resolve`], so a directory the program may not read throws
/// here, where a scan starts. Each entry is then asked [`allows_at`]'s question and
/// [`reserved::holding`]'s, without a message, on its resolved path: the directory joined to the
/// name, or for a link the link's target, as the read door would resolve it. An entry either
/// denies is not in the result, so a server's default grant lists no `.env`, `.git` or `nvs.toml`
/// and a walk never opens a folder it could not read. Where `fs.read` is every path and this
/// process has no data folder, no entry is asked anything: the check costs nothing where unused.
///
/// The sort compares the encoded bytes of each name, which are its UTF-8 bytes wherever the name
/// is valid Unicode, so the order is the same on every platform: no locale and no case folding.
/// It runs here, once per folder, so every caller gets it.
///
/// The directory is listed by [`crate::beneath::list`] (`rule:security/writes-open-beneath-a-handle`),
/// so a folder replaced by a link after the check fails the listing. Each entry's kind is read
/// without following a link.
///
/// **What it spends:** O(n log n) name comparisons per folder, beside its one listing. On a scoped
/// grant, one grant comparison per entry and one resolution per link. **Memory:** the whole
/// listing, one name and one kind per entry, until the caller drops it. Each entry is asked of the
/// request's memory ceiling before it is made, so a folder with more entries than the request can
/// hold stops at the first one that does not fit.
///
/// **Time:** the size of a folder may be a visitor's choice, such as a folder of uploads. So the
/// deadline is read once per entry as the folder is read, and once more as each entry is asked for
/// its grant. The sort has no poll: a listing that fits in the default memory limit sorts in well
/// under a second.
///
/// # Errors
///
/// [`resolve`]'s catchable `RuntimeError` when the configuration does not grant `fs.read` for
/// `path`, or [`io_failure`]'s `IOError` when the directory could not be listed — it is not there,
/// it is not a directory, or the listing failed partway. A listing the memory ceiling stopped is
/// the memory `FATAL`, and one the deadline stopped is the deadline's.
pub fn read_dir(ctx: &Ctx, path: &Path, member: &str) -> Result<Vec<Entry>, Fault> {
    let at = resolve(ctx, path, &[Cap::FsRead], member)?;
    nvs_footprint::dir(path);
    let entries = crate::beneath::list(&at, &|| ctx.deadline_expired()).map_err(|err| {
        let why = err.get_ref();
        if why.is_some_and(|why| why.is::<crate::beneath::ListingRefused>()) {
            ctx.memory_breach()
                .unwrap_or_else(|| Fault::fatal(format!("{member}: {err}")))
        } else if why.is_some_and(|why| why.is::<crate::beneath::ListingStopped>()) {
            crate::poll_deadline(ctx, member)
                .err()
                .unwrap_or_else(|| Fault::fatal(format!("{member}: {err}")))
        } else {
            io_failure(member, path, &err)
        }
    })?;
    let mut entries = readable_entries(ctx, &at, entries, member)?;
    // The names in one folder are distinct, so an unstable sort gives one order.
    entries.sort_unstable_by(|a, b| a.name.as_encoded_bytes().cmp(b.name.as_encoded_bytes()));
    Ok(entries)
}

/// The entries of the resolved folder `at` that the read door would open, for [`read_dir`], which
/// says what is asked of each one.
///
/// # Errors
///
/// The deadline's `FATAL`. The deadline is read once per entry, because a link costs a resolution.
fn readable_entries(
    ctx: &Ctx,
    at: &Path,
    mut entries: Vec<Entry>,
    member: &str,
) -> Result<Vec<Entry>, Fault> {
    let everything = ctx.config().is_some_and(|config| {
        matches!(
            config.authority().holds(Cap::FsRead),
            nvs_config::capability::Grant::Everything
        )
    });
    if !everything || !reserved::is_empty() {
        let mut stopped = false;
        entries.retain(|entry| {
            stopped = stopped || ctx.deadline_expired();
            if stopped {
                return false;
            }
            let joined = at.join(&entry.name);
            let target = if entry.kind == Kind::Link {
                nvs_config::capability::resolved(&joined, &nvs_config::resolve::Disk)
            } else {
                Some(joined)
            };
            target.is_some_and(|target| {
                (everything || allows_at(ctx, Cap::FsRead, &target))
                    && reserved::holding(&target).is_none()
            })
        });
        if stopped {
            crate::poll_deadline(ctx, member)?;
        }
    }
    Ok(entries)
}

/// The unlink door: `path` stops existing, once [`Cap::FsWrite`] has been shown to cover it.
///
/// Removal is a write and not a capability of its own: an account that may replace a file's whole content can already destroy it, so a separate
/// grant would name a distinction the filesystem does not make.
///
/// # Errors
///
/// [`require`]'s catchable `RuntimeError` when the configuration does not grant `fs.write` for
/// `path`, or [`io_failure`]'s `IOError` when the unlink itself fails — the path is not there, or is
/// a directory, which [`remove_dir`] is the door for.
///
/// The name is checked by [`resolve_name`] and removed by [`crate::beneath::remove_file`]
/// (`rule:security/writes-open-beneath-a-handle`): a link at the name is the entry removed, and a
/// link planted above it after the check fails the removal.
pub fn remove_file(ctx: &Ctx, path: &Path, member: &str) -> Result<(), Fault> {
    let at = resolve_name(ctx, path, member)?;
    crate::beneath::remove_file(&at).map_err(|err| io_failure(member, path, &err))
}

/// The rmdir door: the **empty** directory at `path` stops existing, once [`Cap::FsWrite`] has
/// been shown to cover it.
///
/// Empty deliberately, and this is the door's own decision rather than the caller's: a recursive
/// removal is one grant check standing in for a whole tree of them, so a single wrong argument
/// deletes everything under it. A program that means to empty a directory first walks it, and every
/// entry it removes is a path the capability was asked about.
///
/// # Errors
///
/// [`require`]'s catchable `RuntimeError` when the configuration does not grant `fs.write` for
/// `path`, or [`io_failure`]'s `IOError` when the removal itself fails — the directory is not there,
/// is not a directory, or still has entries in it.
///
/// The name is checked and removed as [`remove_file`] checks and removes one, by
/// [`crate::beneath::remove_dir`].
pub fn remove_dir(ctx: &Ctx, path: &Path, member: &str) -> Result<(), Fault> {
    let at = resolve_name(ctx, path, member)?;
    crate::beneath::remove_dir(&at).map_err(|err| io_failure(member, path, &err))
}

/// The attribute door: the permission bits, the modified time, or both, of the file at `path`
/// set, once [`Cap::FsWrite`] has been shown to cover it. `Core\FileTransfer`'s directory block
/// is its caller (`rule:core-classes/file-transfer`).
///
/// Changing a file's attributes is a write, for [`remove_file`]'s reason. The file is opened
/// beneath its folder as [`open`] opens one, so a link at the name or above it fails the change,
/// and the attributes are set on that handle. On Unix the handle is opened for reading, since
/// `fchmod` and `futimens` need the owner and not write access. On Windows it is opened with
/// `FILE_WRITE_ATTRIBUTES` alone, so a read-only file can be made writable again. A folder is
/// not a file, and fails with `IsADirectory` on both.
///
/// `mode` is the Unix permission bits. On Windows only its owner-write bit is read: the file is
/// read-only when that bit is clear.
///
/// # Errors
///
/// [`require`]'s catchable `RuntimeError` when the configuration does not grant `fs.write` for
/// `path`, or [`io_failure`]'s `IOError` when the open or the change fails.
pub fn set_attributes(
    ctx: &Ctx,
    path: &Path,
    mode: Option<u32>,
    modified: Option<std::time::SystemTime>,
    member: &str,
) -> Result<(), Fault> {
    let at = resolve_file(ctx, path, &[Cap::FsWrite], member)?;
    let how = crate::beneath::Open {
        read: cfg!(unix),
        attributes: true,
        ..crate::beneath::Open::default()
    };
    let changed = crate::beneath::open_with(&at, how).and_then(|file| {
        // A Unix read-only open takes a folder too, and a folder is not a file.
        if file.metadata()?.is_dir() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::IsADirectory,
                "a folder is not a file",
            ));
        }
        if let Some(mode) = mode {
            file.set_permissions(permissions_of(&file, mode)?)?;
        }
        if let Some(at) = modified {
            file.set_modified(at)?;
        }
        Ok(())
    });
    changed.map_err(|err| io_failure(member, path, &err))
}

/// The permissions `mode` names, for [`set_attributes`].
#[cfg(unix)]
fn permissions_of(_file: &File, mode: u32) -> std::io::Result<std::fs::Permissions> {
    use std::os::unix::fs::PermissionsExt;
    Ok(std::fs::Permissions::from_mode(mode & 0o7777))
}

/// The permissions `mode` names, for [`set_attributes`]: read-only when the owner-write bit is
/// clear.
#[cfg(not(unix))]
fn permissions_of(file: &File, mode: u32) -> std::io::Result<std::fs::Permissions> {
    let mut permissions = file.metadata()?.permissions();
    permissions.set_readonly(mode & 0o200 == 0);
    Ok(permissions)
}

/// The Unix permission bits of `metadata`, `None` on a platform that has none.
#[must_use]
pub fn mode_of(metadata: &Metadata) -> Option<u32> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        Some(metadata.permissions().mode() & 0o7777)
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        None
    }
}

/// The temporary-directory door: a new, empty, private directory under the root Novis owns, once
/// [`Cap::FsWrite`] has been shown to cover **the path it is about to create**.
///
/// The check is the ordinary one and the argument is the ordinary argument, which is the whole
/// decision here: a member that creates a directory the program never named could plausibly have
/// been exempt from the grant, or have widened it to cover what it created, and both would make a
/// capability something a running program can enlarge. So the name is chosen first and asked about
/// second, exactly as [`write()`] asks about a path that does not exist yet. A written `fs.write`
/// must cover the temporary root. With none written, a CLI run may write anywhere, and server work's
/// default covers the new directory because it is asked with this context's list plus that one.
///
/// **Nothing here relies on the name being unpredictable.** The defence is that creating a directory
/// is atomic: a name an attacker has already taken, including as a symlink, fails with
/// `AlreadyExists` and is retried rather than adopted. Each directory is made by
/// [`nvs_config::data::create_private_dir`]: on Unix it is `0o700` from the moment it exists, so
/// there is no window in which anyone else can read it, and on Windows it inherits the root's DACL,
/// which is private to this account wherever Novis created the root.
///
/// **The root is Novis's own** (`rule:core-classes/temporary-directory-sweep`): `[io] temp_root` when an operator configured one,
/// else `tmp/` in the data folder ([`nvs_config::data`]), created private on first use.
/// That the runtime is the only writer there is the whole safety argument for `rule:core-classes/temporary-directory-orphan-sweep`'s orphan sweep,
/// which deletes entries a dead process left behind — sweeping a shared `/tmp`, with anyone's names
/// and anyone's symlinks in it, is the classic TOCTOU surface and is what the owned root forbids.
///
/// A root that **already exists** is used as it stands and its ownership is not re-examined here.
/// That costs nothing an entry relies on — each one is still created atomically and privately, so a
/// root somebody else made cannot expose what a program puts inside one — but `rule:core-classes/temporary-directory-orphan-sweep`'s sweep is the
/// part that leans on exclusivity, and examining the root is that slice's to own.
///
/// **Every directory this hands back is recorded on the context** ([`Ctx::track_temporary_dir`]),
/// which is what makes `rule:core-classes/temporary-directory-sweep`'s end-of-script sweep possible at all — the program is never asked to
/// remember, and the runtime cannot delete what it did not write down. The record is taken after the
/// directory exists and before the caller sees the path, so there is no ordering in which a program
/// holds a directory the sweep does not know about. That is also why this takes `&mut Ctx` where
/// every other door in this module takes `&Ctx`: it is the one that leaves something behind.
///
/// # Errors
///
/// [`require`]'s catchable `RuntimeError` when the configuration does not grant `fs.write` for the
/// path being created, or an `IOError` when there is no root at all ([`temp_root`] is `None`), the
/// root could not be created, or every attempt to create a directory under it failed.
///
pub fn temp_dir(ctx: &mut Ctx, member: &str) -> Result<PathBuf, Fault> {
    // The snapshot, never the request's overlay — [`temp_root`]'s doc owns why that is the only
    // tree this may be asked of.
    let Some(root) = temp_root(ctx.config().map(|request| &request.snapshot().config)) else {
        return Err(Fault::thrown_as(
            ThrownClass::Io,
            format!(
                "{member} failed: there is no folder for temporary files. Set `[io] temp_root`, \
                 or pass `--data <folder>` to name a data folder Novis can use."
            ),
        ));
    };
    // Canonical, so the directory it hands back is the spelling a later door's resolved path
    // starts with, which is how server work's default write finds it.
    let root = nvs_config::capability::resolved(&root, &nvs_config::resolve::Disk).unwrap_or(root);
    let path = create_entry(
        &root,
        // Asked of the entry rather than of the root, because that is the path the member hands
        // back, and before the root is created, so a program the grant refuses leaves
        // nothing behind. The entry counts as one of this run's directories, so server work's
        // default write covers creating it and nothing else under the root.
        |path| {
            relative_refusal(path, member)?;
            let granted = ctx.with_candidate_temporary_dir(path, |ctx, made| {
                granted_with(ctx, Cap::FsWrite, Scope::Path(path), made)
            });
            if granted {
                Ok(())
            } else {
                Err(Fault::thrown(denial(
                    Cap::FsWrite,
                    Scope::Path(path),
                    member,
                )))
            }
        },
        |path, err| io_failure(member, path, err),
    )?;
    ctx.track_temporary_dir(path.clone());
    Ok(path)
}

/// A private directory under `root`, named the way [`crate::sweep::orphans`] reads an entry, for a
/// caller with no [`Ctx`]: the `.nvst` runner and `nvs lsp-test`, which write their cases where
/// [`temp_root`] says.
///
/// The same create [`temp_dir`] runs, without the grant check and without the end-of-script record.
/// The runner is the operator's own tool rather than a program, so no grant applies, and the caller
/// deletes the directory itself when it finishes. A run that is killed first leaves it behind under
/// the owned root, where its dead pid is what `nvs tmp clean` sweeps.
///
/// # Errors
///
/// The `std::io::Error` of the create that failed, naming its path, when the root could not be
/// created or every attempt to create a directory under it failed.
///
pub fn private_dir(root: &Path) -> std::io::Result<PathBuf> {
    create_entry(
        root,
        |_| Ok(()),
        |path, err| std::io::Error::new(err.kind(), format!("{}: {err}", path.display())),
    )
}

/// The create loop [`temp_dir`] and [`private_dir`] share: `check` is asked of each candidate
/// before anything is written, the root is created on the first attempt, and a name already taken
/// is retried with a new one.
fn create_entry<E>(
    root: &Path,
    mut check: impl FnMut(&Path) -> Result<(), E>,
    fail: impl Fn(&Path, &std::io::Error) -> E,
) -> Result<PathBuf, E> {
    /// Enough attempts that exhausting them means something other than a collision — a full disk, a
    /// root that is not writable, a temporary directory someone has filled with our names.
    const ATTEMPTS: u32 = 16;

    for attempt in 0..ATTEMPTS {
        // The pid at ten digits, the widest a `u32` is, so every process's directory name has
        // the same length and a counted run allocates the same bytes for its paths
        // (`rule:testing/bench-counters`).
        let path = root.join(format!("nvs-{:010}-{:016x}", std::process::id(), nonce()));
        check(&path)?;
        if attempt == 0 {
            // After the check and never before it: creating the root is itself a write.
            nvs_config::data::create_private_root(root).map_err(|err| fail(root, &err))?;
        }
        match nvs_config::data::create_private_dir(&path) {
            Ok(()) => return Ok(path),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(fail(&path, &err)),
        }
    }
    Err(fail(
        root,
        &std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!("no unused name after {ATTEMPTS} attempts"),
        ),
    ))
}

/// A value unlikely to repeat within a process or between two of them, for [`temp_dir`]'s candidate
/// name. Not a secret and not required to be one — see that function's own paragraph on why.
fn nonce() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let ticks = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| u64::from(since.subsec_nanos()));
    let counted = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // An odd multiplier so consecutive counter values do not produce consecutive names, which is
    // what would let one process's directories be guessed from another's.
    ticks.wrapping_add(counted.wrapping_mul(0x9e37_79b9_7f4a_7c15))
}

/// `rule:core-classes/temporary-directory-sweep`'s owned root: `[io] temp_root` where a tree set it, else `tmp/` in this process's
/// data folder ([`nvs_config::data::current`]).
///
/// `None` when there is neither: no key, and no data folder to use — the binary's own path could
/// not be read, or the CLI's startup `prepare` found the folder unusable. Nothing is written then,
/// and [`temp_dir`] throws only for a program that asks for a directory.
///
/// **Pass the snapshot's tree, never a request's overlay.** `io.temp_root` is `System`-class and
/// `Boot` (`nvs_config::directive`), so there is no spelling by which a request could have written
/// one, and a root a request could move is a sweep pointed wherever that request liked. `None` — a
/// context with no configuration at all, or a door outside a context — gets the default rather than
/// a refusal, since this decides *where* and the grant still decides *whether*.
///
/// **Public because `rule:core-classes/temporary-directory-orphan-sweep`'s doors need the same answer this one does.** The `nvs serve` boot and
/// `nvs tmp clean` walk the root that [`temp_dir`] created under, and a second reading of `[io]
/// temp_root` in the CLI is how the walk and the writer come to disagree; [`crate::sweep::orphans`]
/// takes the path this hands back. It reads a tree rather than a [`Ctx`] for the same reason: those
/// two doors have a configuration and no context.
///
/// An empty string is treated as unset. It is what a `temp_root = ""` in a file means to every other
/// path key here, and joining a name onto it would otherwise create the directory in the process's
/// working directory, which is the one place a temporary must never land.
///
#[must_use]
pub fn temp_root(config: Option<&nvs_config::Config>) -> Option<PathBuf> {
    let written = config
        .and_then(|config| config.io.as_ref())
        .and_then(|io| io.temp_root.as_deref())
        .filter(|root| !root.is_empty());
    match written {
        Some(root) => Some(PathBuf::from(root)),
        None => nvs_config::data::current().map(nvs_config::data::Folder::tmp),
    }
}

/// The process door: `program` started as a child with `argv`, once [`Cap::ProcessExec`] has been
/// shown to cover it and `rule:core-classes/process-refuses-a-shell-target`'s shell targets have been refused.
///
/// The started child rather than its output, for [`open_read`]'s reason: one door has to serve
/// `Core\Process::run`'s captured wait and `::spawn`'s streamed handle alike, and the capability
/// question belongs to the *child* — a process already started is a process already checked, so
/// nothing downstream of this call has to ask again.
///
/// `argv` is what the program receives after its own name, which the operating system supplies:
/// there is no command line anywhere in this function, and so nothing for a quoting rule to be
/// wrong about. `rule:core-classes/process-run` is why that is the only shape offered.
///
/// **All three standard streams are pipes, and that is this door's decision rather than the
/// caller's.** A child that inherited them would read the server's own stdin and write to the
/// server's own stdout — a request reaching a descriptor no capability named, and one that no
/// `Core\Process` member would have to ask for.
///
/// **The child inherits no other handle of this process's, and it ends when this process ends,
/// however it ends.** `crates/nvs-runtime/src/child_start.rs` owns how a child is started, and
/// says what each platform does. A child that will not be ended if this process is killed starts
/// anyway, and a `Warn` record in the log says so.
///
/// **A shell target is refused here, on every platform**, `rule:core-classes/process-refuses-a-shell-target`: a `.bat`, `.cmd` or `.ps1`
/// runs by handing a command line to `cmd.exe` or `powershell.exe`, which re-parses the arguments
/// this door never built, so an argv Novis passed correctly becomes a shell string again by the time
/// the target sees it. The check runs on Unix too, where the risk is not real — a `#!` line is read
/// by the same `execve` that already has the split argv — because a refusal that exists on one
/// platform only is a behaviour no test on the other can pin.
///
/// **A bare name such as `git` is looked up on `PATH`, and only once the grant allows some
/// program** (`rule:security/process-exec-capability`). A CLI run allows every program by default,
/// so its bare name is looked up straight away. Server work with no `process.exec` line is refused
/// before the lookup, so it never learns which programs exist. With a line, the program found is
/// asked about by its absolute path like any other, so the file the operating system starts is the
/// file the check approved. A bare-name entry in the grant was looked up on the same `PATH` when
/// the configuration loaded. Every other path that does not start at a root is refused by
/// [`require`].
///
/// A bare name is held to [`PATH_BYTES`] before the lookup, because the lookup copies it for each
/// folder of `PATH`. [`resolve`] judges the length of every other path.
///
/// The capability is asked **first**, before the target's kind, so the rule every other door here
/// states holds without an exception: the grant is consulted before anything else is looked at.
/// Both refusals are the same catchable class, since neither is a condition a program can recover
/// from by trying something adjacent.
///
/// # Errors
///
/// [`require`]'s catchable `RuntimeError` when the configuration does not grant `process.exec` for
/// `program`, a `RuntimeError` naming the extension for a refused shell target, an `IOError`
/// when a bare name is in no folder of `PATH`, or [`io_failure`]'s `IOError` when the spawn itself
/// fails — nothing is at `program`, or it is not executable.
///
pub fn exec(ctx: &mut Ctx, program: &Path, argv: &[&str], member: &str) -> Result<Child, Fault> {
    exec_with(ctx, program, argv, &Launch::default(), member)
}

/// The variables a child [`exec_with`] starts with no `env` takes from this process, and the only
/// ones: `rule:core-classes/process-options`' base set.
///
/// They are what an ordinary program needs to find other programs, its user's folder, a temporary
/// folder and its language. Everything else in this process's environment, such as a database
/// password or a cloud key, stays here. Windows also needs `SYSTEMROOT`, without which a child
/// cannot open a socket. A variable this process does not have is not set.
#[cfg(windows)]
const BASE_ENV: &[&str] = &["PATH", "USERPROFILE", "TEMP", "TMP", "SYSTEMROOT", "LANG"];
/// See the Windows list.
#[cfg(not(windows))]
const BASE_ENV: &[&str] = &["PATH", "HOME", "TEMP", "TMP", "LANG"];

/// Gives a child this process's `LLVM_PROFILE_FILE` when this is the `covws` build, and does
/// nothing in any other build.
///
/// A binary built with coverage counters writes them where `LLVM_PROFILE_FILE` says, and into
/// `default_*.profraw` in its working folder when the variable is unset. A child that starts with
/// a cleared environment, such as a test binary that starts itself or an `nvs` that runs another,
/// would write that file into the source tree. Only `tools/covwrap` sets `nvs_coverage`, so a
/// release build passes nothing beyond what the program asked for.
pub(crate) fn keep_coverage_counters(command: &mut Command) {
    #[cfg(nvs_coverage)]
    if let Some(file) = std::env::var_os("LLVM_PROFILE_FILE") {
        command.env("LLVM_PROFILE_FILE", file);
    }
    #[cfg(not(nvs_coverage))]
    let _ = command;
}

/// Where a child [`exec_with`] starts runs, and what environment it sees —
/// `rule:core-classes/process-options`' two fields that reach the operating system. The default
/// is the parent's folder and [`BASE_ENV`] from the parent's environment.
#[derive(Debug, Default)]
pub struct Launch<'a> {
    /// The folder the child starts in. It must start at a root, for [`relative_refusal`]'s
    /// reason: a folder resolved against the server's own working directory names a different
    /// place depending on how the server was started.
    pub dir: Option<&'a Path>,
    /// The child's whole environment, name and value. `Some(&[])` starts a child with no
    /// variables at all, and `None` with [`BASE_ENV`] alone.
    pub env: Option<&'a [(String, String)]>,
}

/// [`exec`] with a [`Launch`]: the same capability question and the same refused targets, asked
/// first, and then the folder and the environment checked before anything is started.
///
/// A folder grants nothing and needs no capability of its own. The child is the program
/// [`Cap::ProcessExec`] approved, and it can change its own folder as soon as it runs.
///
/// **The program is started by the resolved path the grant was asked about**, so a link on the
/// written path that changes after the check changes nothing
/// (`rule:security/writes-open-beneath-a-handle`). On Unix the child still reads the written path as
/// its first argument, because a program with several links chooses what it does by that name.
/// Windows has no separate place for it, so the child reads the resolved path there.
///
/// # Errors
///
/// [`exec`]'s, plus a catchable `RuntimeError` for a relative folder, and for a variable whose
/// name is empty or has a `=` or a NUL in it, or whose value has a NUL in it. The operating
/// system cannot pass any of those on as written. A variable of the program loader is refused too
/// where the grant does not cover every program ([`loader_refusal`]). The memory `FATAL` where the
/// request cannot afford the copies the start makes ([`start_size`]).
pub fn exec_with(
    ctx: &mut Ctx,
    program: &Path,
    argv: &[impl AsRef<str>],
    launch: &Launch<'_>,
    member: &str,
) -> Result<Child, Fault> {
    let found;
    let program = match nvs_config::capability::bare_program(program) {
        Some(name) => {
            if !granted(ctx, Cap::ProcessExec, Scope::Unscoped) {
                return Err(Fault::thrown(denial(
                    Cap::ProcessExec,
                    Scope::Path(program),
                    member,
                )));
            }
            if let Some(message) = long_refusal(program, member) {
                return Err(Fault::thrown(message));
            }
            found = nvs_config::capability::on_path(name).ok_or_else(|| {
                Fault::thrown_as(
                    ThrownClass::Io,
                    format!(
                        "{member} cannot run `{}`: no folder of `PATH` has a program with \
                         this name\nhelp: write the full path of the program",
                        crate::quoted(name)
                    ),
                )
            })?;
            found.as_path()
        }
        None => program,
    };
    let at = resolve(ctx, program, &[Cap::ProcessExec], member)?;
    launch_refusal(program, launch, member)?;
    launch_refusal(&at, launch, member)?;
    loader_refusal(ctx, launch, member)?;
    separator_refusal(program, member)?;
    #[cfg(windows)]
    let at = with_added_suffix(ctx, at, member)?;
    start(ctx, program, &at, argv, launch, member)
}

/// The file Windows starts for the checked path `at`: `std` adds `.exe` to a path without it when a
/// file with that name is there. Where that file is a link, the grant is asked about its target.
///
/// The added name needs no question of its own where it is no link, because it is in the folder of
/// `at` and has its name. **Cost:** one `stat` for a program whose path does not end in `.exe`.
///
/// # Errors
///
/// [`resolve`]'s, for a link that leads out of the grant.
#[cfg(windows)]
fn with_added_suffix(ctx: &Ctx, at: PathBuf, member: &str) -> Result<PathBuf, Fault> {
    if at
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
    {
        return Ok(at);
    }
    let mut suffixed = at.clone().into_os_string();
    suffixed.push(".exe");
    let suffixed = PathBuf::from(suffixed);
    match std::fs::symlink_metadata(&suffixed) {
        Ok(found) if found.is_symlink() => resolve(ctx, &suffixed, &[Cap::ProcessExec], member),
        Ok(_) => Ok(suffixed),
        Err(_) => Ok(at),
    }
}

/// [`exec_with`]'s checks, and nothing started: the call `Core\Process` makes for a command a
/// test answered (`rule:testing/an-outbound-call-is-answered-from-a-table`).
///
/// The grant is asked first, as [`exec_with`] asks it, so a test cannot reach a program its own
/// code could not start. A bare name is not looked up on `PATH`, because the answered command
/// does not need to be installed. It is judged by whether the grant allows any program at all,
/// which is the question [`exec_with`] asks of a bare name before its lookup. The refused shell
/// targets, the folder and the environment are judged exactly as a real start judges them.
///
/// # Errors
///
/// [`exec_with`]'s, except the `IOError`s of the lookup and of the start.
pub fn exec_judged(
    ctx: &mut Ctx,
    program: &Path,
    launch: &Launch<'_>,
    member: &str,
) -> Result<(), Fault> {
    if nvs_config::capability::bare_program(program).is_some() {
        if !granted(ctx, Cap::ProcessExec, Scope::Unscoped) {
            return Err(Fault::thrown(denial(
                Cap::ProcessExec,
                Scope::Path(program),
                member,
            )));
        }
        if let Some(message) = long_refusal(program, member) {
            return Err(Fault::thrown(message));
        }
    } else {
        require(ctx, Cap::ProcessExec, Scope::Path(program), member)?;
    }
    launch_refusal(program, launch, member)?;
    loader_refusal(ctx, launch, member)
}

/// The refusal of a variable of the system's program loader under a grant that names programs.
///
/// `LD_PRELOAD` and its like load a library the caller names into whatever program starts, so they
/// would turn a grant for one program into a grant for any code. Each such name starts with `LD_`
/// or `DYLD_`. A grant that covers every program covers them too, and it is asked as one: whether
/// the grant covers the root of the file system. Every platform refuses the same names, so a
/// program does not first fail on the server.
fn loader_refusal(ctx: &Ctx, launch: &Launch<'_>, member: &str) -> Result<(), Fault> {
    let Some((name, _)) = launch.env.and_then(|env| {
        env.iter()
            .find(|(name, _)| name.starts_with("LD_") || name.starts_with("DYLD_"))
    }) else {
        return Ok(());
    };
    let root = nvs_config::capability::resolved(Path::new("/"), &nvs_config::resolve::Disk);
    if root.is_some_and(|root| allows_at(ctx, Cap::ProcessExec, &root)) {
        return Ok(());
    }
    Err(Fault::thrown(format!(
        "{member} cannot pass the environment variable `{}`: it can load other code into the \
         program, and `process.exec` allows only some programs\nhelp: leave the variable out, or \
         write `exec = true` under `[capabilities.process]` in `nvs.toml` to allow every program",
        crate::quoted(name)
    )))
}

/// The refusals [`exec_with`] and [`exec_judged`] share once the grant has allowed `program`: a
/// shell target, a relative folder, and an environment variable the operating system cannot pass.
fn launch_refusal(program: &Path, launch: &Launch<'_>, member: &str) -> Result<(), Fault> {
    if let Some(extension) = shell_target(program) {
        return Err(Fault::thrown(format!(
            "{member} will not run {}: a `.{extension}` target is started by handing a command line \
             to a second parser, which re-quotes an argv this API passed across whole — start that \
             interpreter yourself if it is what you mean",
            program.display()
        )));
    }
    if let Some(dir) = launch.dir {
        relative_refusal(dir, member)?;
    }
    if let Some(env) = launch.env {
        for (name, value) in env {
            if name.is_empty() || name.contains(['=', '\0']) || value.contains('\0') {
                return Err(Fault::thrown(format!(
                    "{member} cannot pass the environment variable {:?}: a name must not be \
                     empty or contain `=` or a NUL, and a value must not contain a NUL",
                    crate::quoted(name)
                )));
            }
        }
    }
    Ok(())
}

/// The most memory [`start`] uses for a moment to pass `argv` and the environment of `launch` on.
///
/// `std` copies each text into the command, and then into the form the system takes. On Windows that
/// is one text of 16-bit units. It grows by doubling, and each `"` in an argument needs a `\` more.
/// On Unix it is one more copy of each text. The environment is copied once more on both.
fn start_size(argv: &[impl AsRef<str>], launch: &Launch<'_>) -> usize {
    /// How often each byte is in memory at most.
    const COPIES: usize = if cfg!(windows) { 16 } else { 4 };
    /// The pointers, lengths and tree nodes of one argument or variable.
    const ENTRY: usize = 512;
    let argv = argv.iter().map(|one| one.as_ref().len());
    let env = launch.env.unwrap_or_default().iter();
    argv.chain(env.map(|(name, value)| name.len() + value.len()))
        .fold(ENTRY, |size, bytes| {
            size.saturating_add(bytes.saturating_mul(COPIES))
                .saturating_add(ENTRY)
        })
}

/// Starts the program at `at`, the resolved path [`exec_with`] has judged, with its three streams
/// piped. `program` is the path as the caller wrote it: the child's first argument on Unix, and the
/// path an error names.
fn start(
    ctx: &mut Ctx,
    program: &Path,
    at: &Path,
    argv: &[impl AsRef<str>],
    launch: &Launch<'_>,
    member: &str,
) -> Result<Child, Fault> {
    crate::affordable(Some(start_size(argv, launch)), member)?;
    let mut command = Command::new(at);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::arg0(&mut command, program);
    if let Some(dir) = launch.dir {
        command.current_dir(dir);
    }
    command.env_clear();
    match launch.env {
        Some(env) => {
            command.envs(env.iter().map(|(name, value)| (name, value)));
        }
        None => {
            command.envs(
                BASE_ENV
                    .iter()
                    .filter_map(|&name| std::env::var_os(name).map(|value| (name, value))),
            );
        }
    }
    // A sanitized test binary starts itself as a child, and the cleared environment would run that
    // child under the sanitizers' default options. The default ODR level aborts on SQLite's folded
    // `aiOff` pair, and a child with no `LSAN_OPTIONS` reads no leak suppressions, so the child
    // keeps both sets of options the parent runs under. Only the `sanitizer` build does.
    #[cfg(feature = "sanitizer")]
    for name in ["ASAN_OPTIONS", "LSAN_OPTIONS"] {
        if let Some(options) = std::env::var_os(name) {
            command.env(name, options);
        }
    }
    keep_coverage_counters(&mut command);
    command
        .args(argv.iter().map(|one| one.as_ref()))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let (child, warning) =
        crate::child_start::spawn(&mut command).map_err(|err| io_failure(member, program, &err))?;
    if let Some(warning) = warning {
        crate::floor::report(ctx, &crate::floor::note(nvs_render::Level::Warn, &warning));
    }
    Ok(child)
}

/// The lower-cased extension of a target [`exec`] refuses, or `None` for one it will start.
///
/// By extension and not by content, `rule:core-classes/process-refuses-a-shell-target`: what makes a `.bat` unsafe to start is which
/// program the operating system hands the command line to, and that is decided by the name alone —
/// so this answers the same way for a file that is not there, which is what lets the refusal be
/// about the kind of target rather than about the filesystem.
///
/// The name is read the way Windows reads it before it opens the file: everything from the first
/// `:` is an alternate stream and goes, and then every trailing dot and space goes. `say.bat.`,
/// `say.bat ` and `say.bat::$DATA` all start `say.bat`, so all three are refused, on every platform
/// for the rule's reason.
fn shell_target(program: &Path) -> Option<&'static str> {
    let name = program.file_name()?.to_str()?;
    let name = name.split(':').next().unwrap_or(name);
    let name = name.trim_end_matches(['.', ' ']);
    let extension = Path::new(name).extension()?;
    ["bat", "cmd", "ps1"]
        .into_iter()
        .find(|shell| extension.eq_ignore_ascii_case(shell))
}

/// What a door reports when the operating system refuses something the capability allowed: an
/// `IOError`, catchable, naming the member, the path and what the OS said.
///
/// Public because [`open_read`] hands back a handle rather than a result, so the caller that reads
/// from it owes the same message for the same kind of failure; one function is how the two agree
/// rather than drifting into two spellings of "could not read".
///
/// A file that is not there adds a `help:` line saying which folder a relative path written in the
/// code starts at, because such a path joined to the folder of its own file is the usual reason a
/// path names a place the author did not expect. Every other kind of failure is the one line.
#[must_use]
pub fn io_failure(member: &str, path: &Path, err: &std::io::Error) -> Fault {
    let help = if err.kind() == std::io::ErrorKind::NotFound {
        "\nhelp: a relative path written in the source starts at the folder of the file that \
         contains it"
    } else {
        ""
    };
    Fault::thrown_as(
        ThrownClass::Io,
        format!("{member} failed on {}: {err}{help}", path.display()),
    )
}

/// The process environment's door for one variable: its raw value, or `None` where nothing set
/// it, once [`Cap::Env`] is granted to `ctx`.
///
/// `env` is unscoped, so a grant opens every variable and its absence opens none. The application
/// holds it by default; a package holds it only through its grant line, which the checker asks
/// while compiling; an isolate whose `grants:` left it out holds it at neither layer and is
/// refused here.
///
/// A name the platform cannot hold (empty, or carrying `=` or a NUL) is `None`, which is
/// `std::env::var_os`'s own answer: such a variable cannot have been set either. The value is
/// bytes, as an environment variable is on every platform. What to do with one that is not text
/// is the member's choice.
///
/// **Read-only.** Nothing in this runtime writes the environment after start, which is what makes
/// an unsynchronised read from a core thread sound. **What it spends:** one grant check and one ask
/// of the memory limit per read, because a program may pass a name of any length.
///
/// Under `#[Test(env:)]` the test's variables are read first, and the process environment only
/// for a name they do not set ([`Ctx::test_env`], `rule:testing/test-attribute`). The grant is
/// asked either way, as it is in production.
///
/// # Errors
///
/// [`require`]'s `RuntimeError` where `env` is not granted, and the memory limit's `FATAL`.
pub fn env_var(ctx: &Ctx, name: &str, member: &str) -> Result<Option<OsString>, Fault> {
    require(ctx, Cap::Env, Scope::Unscoped, member)?;
    if let Some(vars) = ctx.test_env()
        && let Some((_, value)) = vars.iter().find(|(set, _)| set == name)
    {
        return Ok(Some(OsString::from(value)));
    }
    /// How often `std` has each byte of the name in memory at most. On Windows it is a list of
    /// 16-bit units that grows by doubling, and the old block is there beside the new one.
    const COPIES: usize = if cfg!(windows) { 6 } else { 2 };
    crate::affordable(name.len().checked_mul(COPIES), member)?;
    Ok(std::env::var_os(name))
}

/// [`env_var`]'s door for every variable at once, in the platform's own order: a snapshot of one
/// moment, collected so the caller holds no iterator over a table it does not own.
///
/// A test's `env:` variables come first, in the order written, and replace a process variable
/// of the same name, as [`env_var`] reads them.
///
/// # Errors
///
/// [`require`]'s `RuntimeError` where `env` is not granted.
pub fn env_vars(ctx: &Ctx, member: &str) -> Result<Vec<(OsString, OsString)>, Fault> {
    require(ctx, Cap::Env, Scope::Unscoped, member)?;
    let Some(vars) = ctx.test_env() else {
        return Ok(std::env::vars_os().collect());
    };
    let mut all: Vec<(OsString, OsString)> = vars
        .iter()
        .map(|(name, value)| (OsString::from(name), OsString::from(value)))
        .collect();
    all.extend(std::env::vars_os().filter(|(name, _)| {
        name.to_str()
            .is_none_or(|name| !vars.iter().any(|(set, _)| set == name))
    }));
    Ok(all)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use std::net::{IpAddr, Ipv4Addr};

    use super::{
        Access, Cap, Ctx, Fault, PINNED_ADDRESSES, Path, SCOPE_BYTES, Scope, ThrownClass, copy,
        create, denial, exec, granted, install_resolver, open, open_read, pin_host,
        pin_host_addresses, rename, require, shell_target, temp_dir, working_dir, write,
    };

    /// The member a case refuses on behalf of. `run` and not `spawn` for no reason beyond being the
    /// one the fixture calls; the door does not know which it is serving.
    const MEMBER: &str = "Core\\Process::run";

    /// A snapshot built from the text an operator would have written, rather than from the typed
    /// tree — the boot path deserializes, so a case that constructed the struct directly would pin
    /// a grant no configuration file can express.
    fn snapshot_of(written: &str) -> Arc<nvs_config::Snapshot> {
        let table: toml::Table = written.parse().expect("the case writes valid TOML");
        Arc::new(nvs_config::Snapshot {
            config: table
                .clone()
                .try_into()
                .expect("the case writes a block this tree has"),
            table,
            ..nvs_config::Snapshot::default()
        })
    }

    thread_local! {
        /// What [`scripted`] answers next. Thread-locals rather than shared state, for the same
        /// reason the resolver seam itself is one: a case owns its thread, so two of them scripting
        /// different answers cannot reach each other's.
        static ANSWER: std::cell::RefCell<Vec<IpAddr>> =
            const { std::cell::RefCell::new(Vec::new()) };
        /// How many times a door has asked [`scripted`] for it.
        static LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// A resolver answering what [`scripted_to_answer`] wrote, and counting the asking — which is
    /// what lets a case assert that a lookup did *not* happen.
    fn scripted(
        _host: &str,
        _deadline: Option<std::time::Instant>,
    ) -> std::io::Result<Vec<IpAddr>> {
        LOOKUPS.with(|count| count.set(count.get() + 1));
        Ok(ANSWER.with_borrow(Clone::clone))
    }

    /// Installs [`scripted`] on this thread with `addresses` as its answer and nothing asked yet.
    fn scripted_to_answer(addresses: &[IpAddr]) {
        install_resolver(scripted);
        ANSWER.with_borrow_mut(|slot| *slot = addresses.to_vec());
        LOOKUPS.with(|count| count.set(0));
    }

    /// How many lookups [`scripted`] has been asked for since it was installed.
    fn lookups() -> usize {
        LOOKUPS.with(std::cell::Cell::get)
    }

    /// The `n`th address of TEST-NET-3, which `rule:security/net-address-policy`'s table does not deny and which no machine a case
    /// can reach answers on.
    fn public(n: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(203, 0, 113, n))
    }

    /// A context granting `net.connect` for `host` and excepting no address, written as an operator
    /// would write it per [`snapshot_of`].
    fn reaching(host: &str) -> Ctx {
        let mut ctx = Ctx::buffered();
        ctx.set_config(snapshot_of(&format!(
            "[capabilities.net]\nconnect = [\"{host}\"]\ninternal = []\n"
        )));
        ctx
    }

    /// A folder a visitor filled is listed only until the deadline, and so is the question that
    /// each of its entries is asked.
    #[cfg_attr(miri, ignore = "reads a directory, which Miri does not emulate")]
    #[test]
    fn a_listing_stops_at_an_expired_deadline() {
        const LIST: &str = "Core\\IO::list";
        let root = nvs_repo::scratch("listing-deadline");
        std::fs::write(root.join("a.txt"), b"").expect("a file");
        let mut ctx = Ctx::buffered();
        let folder = root.path().to_string_lossy().replace('\\', "/");
        ctx.set_config(snapshot_of(&format!(
            "[capabilities.fs]\nread = [\"{folder}\"]\nwrite = []\n"
        )));
        let listed = super::read_dir(&ctx, root.path(), LIST).expect("the folder is granted");
        assert_eq!(listed.len(), 1);
        ctx.expire_deadline();
        for ended in [
            super::read_dir(&ctx, root.path(), LIST),
            super::readable_entries(&ctx, root.path(), listed, LIST),
        ] {
            match ended {
                Err(Fault::Fatal(message)) => assert!(message.contains(LIST), "{message}"),
                other => panic!("the listing ended with {other:?}"),
            }
        }
    }

    /// `rule:http-server/a-core-is-never-blocked-on-a-syscall`, asserted as an **order**: the grant
    /// is asked on the core before the lookup leaves the thread, so a program outside `net.connect`
    /// cannot use this door as a resolver for a name it may not reach.
    ///
    /// The resolver seam is what makes that observable. A case cannot see which thread ran a lookup,
    /// but it can see whether one happened at all, and a refused host that asked for none is the
    /// whole claim. The IP address at the end is the other half: a set of one reaches no resolver, so
    /// nothing is handed off for an address that was already written down.
    #[test]
    fn the_grant_is_asked_before_the_lookup_leaves_the_core() {
        const HOST: &str = "names.test";
        const OUTBOUND: &str = "Core\\Http::allowUrl";
        scripted_to_answer(&[public(7)]);

        let outside = Ctx::buffered();
        let refused = pin_host(&outside, HOST, OUTBOUND, None)
            .expect_err("a context with no configuration grants nothing");
        assert!(
            format!("{refused:?}").contains("net.connect"),
            "the host is refused as a capability: {refused:?}"
        );
        assert_eq!(
            lookups(),
            0,
            "and refused before the lookup, or this door is a resolver for an ungranted program"
        );

        assert_eq!(
            pin_host(&reaching(HOST), HOST, OUTBOUND, None)
                .expect("a public address the denied-range table does not deny"),
            public(7)
        );
        assert_eq!(
            lookups(),
            1,
            "the lookup ran once, through the resolver this thread installed"
        );

        assert_eq!(
            pin_host(&reaching("203.0.113.7"), "203.0.113.7", OUTBOUND, None)
                .expect("an IP address is its own approval"),
            public(7)
        );
        assert_eq!(lookups(), 1, "and an IP address asked no resolver at all");
    }

    /// `rule:http-server/one-deadline-covers-the-whole-call`: a lookup ends at the earlier of the
    /// caller's own limit and the request's wall deadline, and one that ran into it is a
    /// `TimeoutError`. A lookup that failed on its own is still a name with no address.
    #[test]
    fn a_lookup_ends_at_the_earlier_of_the_callers_limit_and_the_wall_deadline() {
        const HOST: &str = "names.test";
        const OUTBOUND: &str = "Core\\Net::connect";
        thread_local! {
            static GIVEN: std::cell::Cell<Option<std::time::Instant>> =
                const { std::cell::Cell::new(None) };
        }
        fn slow(_host: &str, deadline: Option<std::time::Instant>) -> std::io::Result<Vec<IpAddr>> {
            GIVEN.with(|given| given.set(deadline));
            Err(std::io::ErrorKind::TimedOut.into())
        }
        install_resolver(slow);
        let class_at = |ctx: &Ctx, own: Option<std::time::Instant>| {
            let refused = pin_host(ctx, HOST, OUTBOUND, own).expect_err("no address was given");
            let Fault::Thrown(class, _) = refused else {
                panic!("a failed lookup is catchable: {refused:?}");
            };
            class
        };

        let now = std::time::Instant::now();
        let (near, far) = (
            now + std::time::Duration::from_secs(1_000),
            now + std::time::Duration::from_secs(9_000),
        );
        let mut ctx = reaching(HOST);
        assert_eq!(class_at(&ctx, None), crate::ThrownClass::Runtime);
        assert_eq!(GIVEN.with(std::cell::Cell::get), None, "nothing limits it");
        assert_eq!(
            class_at(&ctx, Some(near)),
            crate::ThrownClass::Runtime,
            "the name server gave up first, so the caller's time did not run out"
        );
        assert_eq!(GIVEN.with(std::cell::Cell::get), Some(near));
        assert_eq!(class_at(&ctx, Some(now)), crate::ThrownClass::Timeout);

        ctx.set_config(snapshot_of(&format!(
            "[limits]\nwall_time = \"5000s\"\n[capabilities.net]\nconnect = [\"{HOST}\"]\n"
        )));
        let wall = ctx.off_core_deadline().expect("the wall_time arrived");
        class_at(&ctx, Some(near));
        assert_eq!(GIVEN.with(std::cell::Cell::get), Some(near));
        class_at(&ctx, Some(far));
        assert_eq!(GIVEN.with(std::cell::Cell::get), Some(wall));
        class_at(&ctx, None);
        assert_eq!(GIVEN.with(std::cell::Cell::get), Some(wall));
    }

    /// `rule:http-server/a-core-is-never-blocked-on-a-syscall`: a lookup that the resolver did not
    /// start says so, and does not say that the name has no address.
    #[test]
    fn a_lookup_that_was_not_started_says_why() {
        install_resolver(|_, _| Err(std::io::ErrorKind::ResourceBusy.into()));
        let refused = super::resolve_addresses("names.test", "Core\\Net::connect", None)
            .expect_err("no address was given");
        let Fault::Thrown(class, message) = refused else {
            panic!("a lookup that was not started is catchable: {refused:?}");
        };
        assert_eq!(class, crate::ThrownClass::Runtime);
        assert!(
            format!("{message:?}").contains("too many earlier name lookups"),
            "{message:?}"
        );
    }

    /// `rule:http-server/an-outbound-call-tries-every-approved-address`: a name answering one
    /// address `rule:security/net-address-policy` denies refuses the **whole host**, naming that address, whichever position it
    /// arrived in — a door that dropped it and used the rest would approve exactly the answer a
    /// rebinding attack produces.
    #[test]
    fn a_host_resolving_to_one_denied_address_is_refused_whole() {
        const HOST: &str = "split.test";
        const OUTBOUND: &str = "Core\\Http::allowUrl";
        let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let private = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 4));

        for (answer, named) in [
            (vec![public(1), loopback], "127.0.0.1"),
            (vec![loopback, public(1)], "127.0.0.1"),
            (vec![public(1), public(2), private], "10.0.0.4"),
        ] {
            scripted_to_answer(&answer);
            let refused = pin_host_addresses(&reaching(HOST), HOST, OUTBOUND, None)
                .expect_err("one denied address refuses the host");
            let sentence = format!("{refused:?}");
            assert!(
                sentence.contains(named),
                "the refusal names the address that failed, not the host: {sentence}"
            );
            assert!(
                sentence.contains("net.internal"),
                "and the key an operator would have to write: {sentence}"
            );
        }

        scripted_to_answer(&[public(1), public(2)]);
        assert_eq!(
            pin_host_addresses(&reaching(HOST), HOST, OUTBOUND, None)
                .expect("nothing but public addresses"),
            vec![public(1), public(2)],
            "a set the table approves is approved whole"
        );
    }

    /// `rule:http-server/an-outbound-call-tries-every-approved-address`'s set: the resolver's order
    /// kept, no address twice, and at most `PINNED_ADDRESSES` of it — a cap because falling back
    /// across the set is a connect budget, and an uncapped one is whatever a resolver answered.
    #[test]
    fn every_approved_address_is_kept_in_the_resolvers_order_up_to_eight() {
        const HOST: &str = "many.test";
        const OUTBOUND: &str = "Core\\Http::allowUrl";

        let answered: Vec<IpAddr> = (1_u8..=12).map(public).collect();
        scripted_to_answer(&answered);
        assert_eq!(
            pin_host_addresses(&reaching(HOST), HOST, OUTBOUND, None)
                .expect("every address is public"),
            answered[..PINNED_ADDRESSES].to_vec(),
            "the head of the resolver's answer, in its order"
        );
        assert_eq!(
            pin_host(&reaching(HOST), HOST, OUTBOUND, None).expect("every address is public"),
            public(1),
            "and the single-address door is the head of that set"
        );

        scripted_to_answer(&[public(1), public(2), public(1)]);
        assert_eq!(
            pin_host_addresses(&reaching(HOST), HOST, OUTBOUND, None)
                .expect("every address is public"),
            vec![public(1), public(2)],
            "the same machine under two records is one address and one connect attempt"
        );
    }

    /// `rule:security/denial-is-a-runtime-error`, asked of the process door: an unconfigured context starts nothing, and the
    /// message names the capability in the spelling `nvs.toml` grants it under.
    #[test]
    fn a_child_starts_only_where_process_exec_is_granted() {
        let mut ctx = Ctx::buffered();
        let denied = exec(
            &mut ctx,
            Path::new("/usr/bin/convert"),
            &["-version"],
            MEMBER,
        )
        .expect_err("a context with no configuration grants nothing");
        let Fault::Thrown(class, message) = denied else {
            panic!(
                "a denial is a throw and never a fatal — `rule:security/denial-is-a-runtime-error`"
            );
        };
        assert_eq!(class, ThrownClass::Runtime);
        assert!(
            message.contains("process.exec")
                && message.contains(MEMBER)
                && message.contains("convert"),
            "the denial names the capability, who wanted it and what for: {message}"
        );
    }

    /// The refusal's second line, which is the only part of it an operator can act on: the line to
    /// add, the table it goes under, and the file. Four capabilities by hand for the exact
    /// sentence, then every one of them, so that a capability added to a family with no
    /// `[capabilities.<family>]` block of its own fails here rather than pointing a reader at a
    /// table that does not exist.
    /// The environment door asks `env` at run time: a context with no line written reads a
    /// variable, and a child spawned with a `grants:` list that leaves `env` out is refused,
    /// for one variable and for all of them.
    #[test]
    fn an_isolate_that_dropped_env_reads_no_variable() {
        // `PATH` is set on every runner, and nothing here depends on its value.
        let mut parent = Ctx::buffered();
        parent.set_config(snapshot_of(""));
        assert!(
            super::env_var(&parent, "PATH", "Core\\Env::get")
                .expect("the application holds `env` with nothing written")
                .is_some()
        );

        let mut child = Ctx::buffered();
        child.set_config(snapshot_of(""));
        let narrowing = crate::host::Narrowing {
            grants: Some(vec!["fs.read".to_string()]),
            ..crate::host::Narrowing::default()
        };
        parent.narrow(&mut child, &narrowing);
        for denied in [
            super::env_var(&child, "PATH", "Core\\Env::get").map(|_| ()),
            super::env_vars(&child, "Core\\Env::all").map(|_| ()),
        ] {
            let Err(Fault::Thrown(class, message)) = denied else {
                panic!("an isolate without `env` reads no variable");
            };
            assert_eq!(class, ThrownClass::Runtime);
            assert!(message.contains("`env`"), "{message}");
        }
    }

    #[test]
    fn an_ungranted_call_names_the_config_file_and_the_capability_table() {
        let ctx = Ctx::buffered();
        for (cap, line, table) in [
            (Cap::FsRead, "read = true", "[capabilities.fs]"),
            (Cap::ScriptSpawn, "spawn = true", "[capabilities.script]"),
            (Cap::DbOpen, "open = true", "[capabilities.db]"),
            (Cap::CacheShared, "shared = true", "[capabilities.cache]"),
            (Cap::Env, "env = true", "[capabilities]"),
        ] {
            let denied = require(&ctx, cap, Scope::Unscoped, MEMBER)
                .expect_err("a context with no configuration grants nothing");
            let Fault::Thrown(class, message) = denied else {
                panic!(
                    "a denial is a throw and never a fatal — `rule:security/denial-is-a-runtime-error`"
                );
            };
            assert_eq!(class, ThrownClass::Runtime);
            let want = format!("help: add `{line}` under `{table}` in nvs.toml");
            assert_eq!(
                message.lines().nth(1),
                Some(want.as_str()),
                "the line under the refusal says where the grant goes: {message}"
            );
        }

        for cap in Cap::ALL.iter().copied() {
            let denied = require(&ctx, cap, Scope::Unscoped, MEMBER)
                .expect_err("a context with no configuration grants nothing");
            let Fault::Thrown(_, message) = denied else {
                panic!("every door's denial is the same throw")
            };
            let help = message
                .lines()
                .nth(1)
                .expect("every denial carries the help line, whatever the capability");
            let named = help
                .split_once("` under `")
                .and_then(|(_, rest)| rest.strip_suffix("` in nvs.toml"))
                .unwrap_or_else(|| panic!("one wording for every capability: {help}"));
            assert_eq!(
                named,
                cap.header("capabilities"),
                "the table is the one the capability's name implies: {}",
                cap.name()
            );
        }
    }

    /// A file that is not there is an `IOError` whose second line says where a relative path
    /// written in the code starts. Any other failure is one line.
    #[test]
    fn a_missing_file_names_the_folder_a_written_relative_path_starts_at() {
        let path = Path::new("/srv/app/data/note.txt");
        let missing = std::io::Error::from(std::io::ErrorKind::NotFound);
        let Fault::Thrown(class, message) = super::io_failure("Core\\IO::read", path, &missing)
        else {
            panic!("the failure is a catchable throw");
        };
        assert_eq!(class, ThrownClass::Io);
        assert!(
            message.starts_with("Core\\IO::read failed on "),
            "{message}"
        );
        assert_eq!(
            message.lines().nth(1),
            Some(
                "help: a relative path written in the source starts at the folder of the file \
                 that contains it"
            ),
            "{message}"
        );
        let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        let Fault::Thrown(_, message) = super::io_failure("Core\\IO::read", path, &denied) else {
            panic!("the failure is a catchable throw");
        };
        assert_eq!(message.lines().count(), 1, "{message}");
    }

    /// `rule:programs/relative-paths-resolve-from-their-file`'s run-time half: a relative path throws
    /// at every path door before a grant is read, and the message names the path and both ways to
    /// make it absolute. A path that starts at a root reaches the grant check instead.
    // covers: lang:programs/file-paths-a-relative-path-starts-at-the-folder-of-its-file
    #[test]
    fn a_relative_path_throws_before_any_grant_is_asked() {
        let ctx = Ctx::buffered();
        for cap in [Cap::FsRead, Cap::FsWrite, Cap::ProcessExec, Cap::NetLocal] {
            let refused = require(&ctx, cap, Scope::Path(Path::new("data/note.txt")), MEMBER)
                .expect_err("a relative path is never resolved against the working directory");
            let Fault::Thrown(class, message) = refused else {
                panic!("the refusal is a catchable throw");
            };
            assert_eq!(class, ThrownClass::Runtime);
            assert!(message.contains("`data/note.txt` is relative"), "{message}");
            assert!(message.contains("Core\\Path::join"), "{message}");
            assert!(
                message.contains("Core\\Path::fromWorkingDirectory"),
                "{message}"
            );
            assert!(
                !message.contains(cap.name()),
                "the grant was not asked about: {message}"
            );
        }
        let denied = require(
            &ctx,
            Cap::FsRead,
            Scope::Path(Path::new("/data/note.txt")),
            MEMBER,
        )
        .expect_err("a context with no configuration grants nothing");
        let Fault::Thrown(_, message) = denied else {
            panic!("the denial is a catchable throw");
        };
        assert!(message.contains("fs.read"), "{message}");
    }

    /// A context answering no request reads the working directory, and the answer is an absolute
    /// path to a directory that exists.
    // covers: Core\Path::fromWorkingDirectory
    #[test]
    fn the_working_directory_is_read_outside_a_request() {
        let ctx = Ctx::buffered();
        let found = working_dir(&ctx, "Core\\Path::fromWorkingDirectory")
            .expect("no request is being answered");
        assert!(found.is_absolute(), "{}", found.display());
        assert!(found.is_dir(), "{}", found.display());
    }

    /// `is_denial` knows each sentence this module writes for a denial, and no other message: a
    /// recorded request names its cause `capability` from it.
    #[test]
    fn a_refusal_cause_is_read_off_every_denial() {
        for scope in [
            Scope::Unscoped,
            Scope::Path(Path::new("/srv/app/x.txt")),
            Scope::Host("example.com"),
        ] {
            let sentence = denial(Cap::FsRead, scope, "Core\\IO::read");
            assert!(super::is_denial(&sentence), "{sentence}");
        }
        let Err(Fault::Thrown(_, message)) = pin_host(
            &reaching("127.0.0.1"),
            "127.0.0.1",
            "Core\\Http::allowUrl",
            None,
        ) else {
            panic!("a loopback address is refused by the address table");
        };
        assert!(super::is_denial(message.as_str()), "{}", message.as_str());
        assert!(!super::is_denial("the file was not found"));
        assert!(!super::is_denial(
            "x needs the capability `fs.read`, but more"
        ));
    }

    /// A path past the scope bound is cut in the subject and has no help line, and a long path
    /// within the bound is written whole in both lines.
    #[test]
    fn a_scope_past_the_bound_is_cut_and_has_no_help_line() {
        let long = format!("/srv/{}/x.txt", "d".repeat(SCOPE_BYTES));
        let cut = denial(Cap::FsRead, Scope::Path(Path::new(&long)), "Core\\IO::read");
        assert!(cut.len() < crate::QUOTED_BYTES + 120, "{cut}");
        assert!(cut.contains('…') && !cut.contains("help:"), "{cut}");
        let within = format!("/srv/{}/x.txt", "d".repeat(200));
        let whole = denial(
            Cap::FsRead,
            Scope::Path(Path::new(&within)),
            "Core\\IO::read",
        );
        assert!(whole.contains(&format!("for {within}, which")), "{whole}");
        assert!(whole.contains("\nhelp: add `read = "), "{whole}");
    }

    /// The line above it does not move. Every scope's wording, character for character, because the
    /// conformance corpus compares this sentence against a literal a program built — so a refusal
    /// that gained a line is what this change is, and a refusal that gained a word is a break.
    #[test]
    fn the_denials_own_subject_and_wording_are_unchanged() {
        let ctx = Ctx::buffered();
        let endpoint: std::net::SocketAddr = "127.0.0.1:8080"
            .parse()
            .expect("an endpoint written as an address, not a name to resolve");
        for (cap, scope, want) in [
            (
                Cap::ProcessExec,
                Scope::Unscoped,
                "Core\\Process::run needs the capability `process.exec`, which is not granted",
            ),
            (
                Cap::FsRead,
                Scope::Path(Path::new("/data/note.txt")),
                "Core\\Process::run needs the capability `fs.read` for /data/note.txt, which is not granted",
            ),
            (
                Cap::NetConnect,
                Scope::Host("example.com"),
                "Core\\Process::run needs the capability `net.connect` for example.com, which is not granted",
            ),
            (
                Cap::DbConnect,
                Scope::Name("main"),
                "Core\\Process::run needs the capability `db.connect` for main, which is not granted",
            ),
            (
                Cap::NetListen,
                Scope::Endpoint(endpoint),
                "Core\\Process::run needs the capability `net.listen` for 127.0.0.1:8080, which is not granted",
            ),
        ] {
            let denied = require(&ctx, cap, scope, MEMBER)
                .expect_err("a context with no configuration grants nothing");
            let Fault::Thrown(_, message) = denied else {
                panic!("every door's denial is the same throw")
            };
            assert_eq!(
                message.lines().next(),
                Some(want),
                "the subject is untouched: {message}"
            );
            assert_eq!(
                message.lines().count(),
                2,
                "a refusal is its sentence and one line under it: {message}"
            );
        }
    }

    /// `rule:core-classes/process-refuses-a-shell-target`, on a context that grants everything: the refusal is about the kind of target,
    /// so a grant cannot buy it and no platform is exempt from it.
    #[test]
    fn a_shell_target_is_refused_however_wide_the_grant_is() {
        let mut ctx = Ctx::buffered();
        ctx.set_config(snapshot_of("[capabilities.process]\nexec = true\n"));
        // The positive control: without it every refusal below could be the capability denial in
        // disguise, which is the same class and would satisfy a weaker assertion.
        require(
            &ctx,
            Cap::ProcessExec,
            Scope::Path(Path::new("/srv/examples/process/say.bat")),
            MEMBER,
        )
        .expect("`exec = true` covers every program, this one included");

        for (target, named) in [
            ("/srv/examples/process/say.bat", "bat"),
            ("/deploy/RELEASE.CMD", "cmd"),
            ("/srv/build.ps1", "ps1"),
        ] {
            let refused = exec(&mut ctx, Path::new(target), &[], MEMBER)
                .expect_err("a second command-line parser is not a target this API has");
            let Fault::Thrown(class, message) = refused else {
                panic!(
                    "the shell-target refusal is catchable, like every other one this module writes"
                );
            };
            assert_eq!(class, ThrownClass::Runtime);
            assert!(
                message.contains(&format!(".{named}")) && message.contains(MEMBER),
                "the refusal names the extension and the member: {message}"
            );
            assert!(
                !message.contains("process.exec"),
                "and is not the capability denial, which this context does not produce: {message}"
            );
        }
    }

    /// The same rule on the spellings Windows cuts before it opens a file: a trailing dot, a
    /// trailing space and an alternate stream all start the batch file, so each one is refused.
    #[test]
    fn a_shell_target_is_refused_however_its_name_is_spelled() {
        for (target, named) in [
            ("/srv/say.bat.", "bat"),
            ("/srv/say.bat...", "bat"),
            ("/srv/say.bat ", "bat"),
            ("/srv/say.CMD . .", "cmd"),
            ("/srv/say.bat::$DATA", "bat"),
            ("/srv/say.ps1:stream", "ps1"),
            ("/srv/say.bat. :x", "bat"),
        ] {
            assert_eq!(
                shell_target(Path::new(target)),
                Some(named),
                "`{target}` starts a `.{named}` file on Windows"
            );
        }
    }

    /// `rule:errors/path-component-refusals`' device names at the file doors: refused under a grant
    /// that covers everything, with an extension, a trailing dot or a trailing space, on every
    /// platform, and before the filesystem is asked anything.
    #[cfg_attr(
        miri,
        ignore = "opens a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn a_device_name_is_refused_by_every_file_door_however_wide_the_grant_is() {
        let mut ctx = Ctx::buffered();
        ctx.set_config(snapshot_of(
            "[capabilities.fs]\nread = true\nwrite = true\n",
        ));
        for target in [
            "/srv/data/CON",
            "/srv/data/nul.txt",
            "/srv/data/COM1.",
            "/srv/data/com1.log.",
            "/srv/data/CONIN$",
            "/srv/data/conout$.txt",
            "/srv/data/CON .log",
            "/srv/NUL/inside.txt",
            "/srv/data/LPT²",
        ] {
            let path = Path::new(target);
            let refusals = [
                open_read(&ctx, path, MEMBER).map(drop),
                write(&ctx, path, b"x", MEMBER),
                create(&ctx, path, true, MEMBER).map(drop),
                rename(&ctx, Path::new("/srv/data/a.txt"), path, MEMBER),
            ];
            for refused in refusals {
                let Err(Fault::Thrown(class, message)) = refused else {
                    panic!("`{target}` names a device, so the door refuses it");
                };
                assert_eq!(class, ThrownClass::Runtime, "for `{target}`");
                assert!(
                    message.contains("Windows device name") && message.contains(MEMBER),
                    "the refusal names the reason and the member: {message}"
                );
            }
        }
        // A name that only contains a device name is a name: the door reaches the filesystem,
        // which has no such file.
        let Err(Fault::Thrown(class, message)) =
            open_read(&ctx, Path::new("/srv/data/console.txt"), MEMBER)
        else {
            panic!("there is no `/srv/data/console.txt` to open");
        };
        assert_eq!(class, ThrownClass::Io, "{message}");
    }

    /// `rule:errors/path-component-refusals`' Windows aliases at every door that takes a path: a
    /// network path, a device path, a stream, a trailing dot or space and a short name are refused
    /// under a grant that covers everything, on every platform and before the filesystem is asked.
    #[cfg_attr(miri, ignore = "opens files, which Miri does not emulate")]
    #[test]
    fn a_windows_alias_is_refused_by_every_path_door_however_wide_the_grant_is() {
        let root = scratch("alias-doors");
        let mut ctx = Ctx::buffered();
        ctx.set_config(snapshot_of(
            "[capabilities.fs]\nread = true\nwrite = true\n",
        ));
        let source = root.join("source.txt");
        std::fs::write(&source, b"x").expect("the scratch folder is writable");
        for target in [
            "//host.invalid/share/x",
            "//?/C:/data/x",
            "//./pipe/x",
            "/srv/data/a.txt:stream",
            "/srv/data/a.txt::$DATA",
            "/srv/data/a.txt.",
            "/srv/data/a.txt ",
            "/srv/PROGRA~1/a.txt",
        ] {
            let path = Path::new(target);
            let refusals = [
                ("open_read", open_read(&ctx, path, MEMBER).map(drop)),
                ("open", open(&ctx, path, Access::Write, MEMBER).map(drop)),
                ("create", create(&ctx, path, true, MEMBER).map(drop)),
                (
                    "file_to_send",
                    super::file_to_send(&ctx, path, MEMBER).map(drop),
                ),
                (
                    "resolve_for",
                    super::resolve_for(&ctx, Cap::FsWrite, path, MEMBER).map(drop),
                ),
                ("write", write(&ctx, path, b"x", MEMBER)),
                ("copy from", copy(&ctx, path, &root.join("b"), MEMBER)),
                ("copy to", copy(&ctx, &source, path, MEMBER)),
                ("rename from", rename(&ctx, path, &root.join("b"), MEMBER)),
                ("rename to", rename(&ctx, &source, path, MEMBER)),
                (
                    "rename_new to",
                    super::rename_new(&ctx, &source, path, MEMBER),
                ),
                ("create_dir", super::create_dir(&ctx, path, MEMBER)),
                ("metadata", super::metadata(&ctx, path, MEMBER).map(drop)),
                (
                    "metadata_if_present",
                    super::metadata_if_present(&ctx, path, MEMBER).map(drop),
                ),
                (
                    "resolve_existing",
                    super::resolve_existing(&ctx, path, MEMBER).map(drop),
                ),
                ("exists", super::exists(&ctx, path, MEMBER).map(drop)),
                ("readable", super::readable(&ctx, path, MEMBER).map(drop)),
                ("writable", super::writable(&ctx, path, MEMBER).map(drop)),
                (
                    "canonicalize",
                    super::canonicalize(&ctx, path, MEMBER).map(drop),
                ),
                ("read_dir", super::read_dir(&ctx, path, MEMBER).map(drop)),
                ("remove_file", super::remove_file(&ctx, path, MEMBER)),
                ("remove_dir", super::remove_dir(&ctx, path, MEMBER)),
                (
                    "set_attributes",
                    super::set_attributes(&ctx, path, None, None, MEMBER),
                ),
            ];
            for (door, refused) in refusals {
                let Err(Fault::Thrown(class, message)) = refused else {
                    panic!("`{door}` took `{target}`");
                };
                assert_eq!(class, ThrownClass::Runtime, "`{door}`: {message}");
                assert!(
                    message.contains("may not be written this way"),
                    "`{door}` refused `{target}` for another reason: {message}"
                );
            }
        }
        assert!(source.exists(), "no refused door moved the file");
    }

    /// A path in another case is the granted folder only where the file system says so. Where case
    /// is ignored it opens the same file, and where it is kept it names another folder, which the
    /// grant does not cover. A `..` behind it leaves the grant in neither.
    #[cfg_attr(miri, ignore = "opens files, which Miri does not emulate")]
    #[test]
    fn a_path_in_another_case_reaches_only_the_granted_folder() {
        let dir = scratch("other-case");
        let canonical = resolved(&dir);
        // A door takes no `\\?\` path, which is how Windows writes a canonical one.
        let text = canonical.display().to_string();
        let root = std::path::PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text));
        let inside = root.join("granted");
        std::fs::create_dir_all(&inside).expect("the granted folder");
        std::fs::write(inside.join("a.txt"), b"inside").expect("a file inside the grant");
        std::fs::write(root.join("secret.txt"), b"outside").expect("a file outside the grant");
        let shouted = root.join("GRANTED");
        let ignores_case = shouted.exists();
        if !ignores_case {
            std::fs::create_dir_all(&shouted).expect("the other folder");
            std::fs::write(shouted.join("a.txt"), b"outside").expect("a file in it");
        }

        let mut snapshot = snapshot_of(&format!(
            "[capabilities.fs]\nread = ['{at}']\nwrite = ['{at}']\n",
            at = inside.display()
        ));
        // A server resolves each granted folder when the configuration loads.
        Arc::get_mut(&mut snapshot)
            .and_then(|snapshot| snapshot.config.capabilities.as_mut())
            .expect("the snapshot is this case's alone, and it has grants")
            .canonicalize(&nvs_config::resolve::Disk);
        let mut ctx = Ctx::buffered();
        ctx.set_config(snapshot);
        let read = |path: &Path| {
            open_read(&ctx, path, MEMBER).map(|mut file| {
                let mut text = String::new();
                std::io::Read::read_to_string(&mut file, &mut text).expect("the file is text");
                text
            })
        };
        assert_eq!(
            read(&inside.join("a.txt")).expect("the grant covers it"),
            "inside"
        );
        match read(&shouted.join("a.txt")) {
            Ok(text) => assert!(ignores_case && text == "inside", "it read `{text}`"),
            Err(Fault::Thrown(_, message)) => {
                assert!(
                    !ignores_case && message.contains("fs.read"),
                    "the refusal is the grant's: {message}"
                );
                assert!(write(&ctx, &shouted.join("b.txt"), b"x", MEMBER).is_err());
                assert!(
                    !shouted.join("b.txt").exists(),
                    "a refused write made a file"
                );
            }
            Err(other) => panic!("a denial is a throw: {other:?}"),
        }
        for climb in ["../secret.txt", "../granted/../SECRET.txt"] {
            assert!(
                read(&shouted.join(climb)).is_err(),
                "`GRANTED/{climb}` left the grant"
            );
        }
    }

    /// A path that ends with a separator names a folder, so no file door opens or creates a file
    /// by the name in front of it. The resolved path has lost the separator, and only the path as
    /// written still shows it.
    #[test]
    fn a_path_ending_with_a_separator_is_refused_by_every_file_door() {
        let root = scratch("trailing-separator");
        let mut ctx = Ctx::buffered();
        ctx.set_config(snapshot_of(
            "[capabilities.fs]\nread = true\nwrite = true\n",
        ));
        let source = root.join("source.txt");
        std::fs::write(&source, b"x").expect("the scratch folder is writable");
        let folder = format!("{}/", root.join("folder").display());
        let path = Path::new(&folder);
        let refusals = [
            open_read(&ctx, path, MEMBER).map(drop),
            open(&ctx, path, Access::Write, MEMBER).map(drop),
            write(&ctx, path, b"x", MEMBER),
            create(&ctx, path, true, MEMBER).map(drop),
            copy(&ctx, &source, path, MEMBER),
        ];
        for refused in refusals {
            let Err(Fault::Thrown(class, message)) = refused else {
                panic!("`{folder}` ends with a separator, so the door refuses it");
            };
            assert_eq!(class, ThrownClass::Io, "{message}");
            assert!(message.contains("ends with a separator"), "{message}");
        }
        assert!(!root.join("folder").exists(), "no file was created");
    }

    /// The other half of the same rule, which the cases above cannot show: every other target kind
    /// reaches the spawn, including the shebang script Unix runs through `execve` itself.
    #[test]
    fn nothing_but_those_three_extensions_is_a_shell_target() {
        for allowed in [
            "/usr/bin/convert",
            "bin/nvs.exe",
            "tools/deploy.sh",
            "batch",
            "archive.bat.gz",
            "say.bat.gz.",
            "notes:say.bat",
        ] {
            assert!(
                shell_target(Path::new(allowed)).is_none(),
                "`{allowed}` is started by the operating system, not by a command-line parser"
            );
        }
    }

    /// `rule:security/process-exec-capability`: a CLI run starts `git` by name, found on `PATH`.
    /// Server work with no line refuses the name before it looks it up, and starts it once the
    /// line names it. A `.cmd` name stays refused however wide the grant is, and a relative path
    /// with a folder in it is still refused on both kinds of run.
    #[cfg_attr(miri, ignore = "starts a process, which Miri cannot do")]
    #[test]
    fn a_bare_name_is_found_on_path_on_a_cli_run_and_needs_a_line_in_server_work() {
        let mut cli = Ctx::buffered();
        cli.set_config(snapshot_of(""));
        let mut child = exec(&mut cli, Path::new("git"), &["--version"], MEMBER)
            .expect("a CLI run starts any program, and `git` is on PATH");
        let mut out = String::new();
        std::io::Read::read_to_string(child.stdout.as_mut().expect("piped"), &mut out)
            .expect("the child writes its version");
        assert!(child.wait().expect("the child ends").success());
        assert!(out.starts_with("git version"), "{out}");

        let mut server = Ctx::buffered();
        server.set_config(snapshot_of(""));
        server.set_run_kind(crate::ctx::RunKind::Job);
        let Fault::Thrown(class, message) = exec(&mut server, Path::new("git"), &[], MEMBER)
            .expect_err("server work runs no program without a line")
        else {
            panic!("a denial is a throw");
        };
        assert_eq!(class, ThrownClass::Runtime);
        assert!(message.contains("exec = [\"git\"]"), "{message}");

        let mut granted_server = Ctx::buffered();
        let mut table: toml::Table = "[capabilities.process]\nexec = [\"git\"]\n"
            .parse()
            .expect("valid TOML");
        let mut config: nvs_config::tree::Config =
            table.clone().try_into().expect("a block this tree has");
        nvs_config::capability::anchor(&mut config, &mut table, &Default::default());
        let mut snapshot = nvs_config::Snapshot {
            config,
            table,
            ..nvs_config::Snapshot::default()
        };
        if let Some(caps) = snapshot.config.capabilities.as_mut() {
            caps.canonicalize(&nvs_config::resolve::Disk);
        }
        granted_server.set_config(Arc::new(snapshot));
        granted_server.set_run_kind(crate::ctx::RunKind::Job);
        let mut child = exec(
            &mut granted_server,
            Path::new("git"),
            &["--version"],
            MEMBER,
        )
        .expect("`exec = [\"git\"]` was looked up when the configuration loaded");
        assert!(child.wait().expect("the child ends").success());

        let Err(Fault::Thrown(_, message)) = exec(&mut cli, Path::new("/srv/say.cmd"), &[], MEMBER)
        else {
            panic!("a `.cmd` target is refused on a CLI run");
        };
        assert!(message.contains(".cmd"), "{message}");
        let Err(Fault::Thrown(_, message)) = exec(&mut cli, Path::new("bin/git"), &[], MEMBER)
        else {
            panic!("a relative path with a folder is refused on a CLI run");
        };
        assert!(message.contains("relative"), "{message}");
    }

    /// `rule:concurrency/a-child-belongs-to-the-calling-task`'s children "share the request", and this is the half every capability-gated
    /// member depends on: [`Ctx::child`] carries the request's configuration, so a grant the
    /// request holds is a grant inside a task of it. Without that field crossing, [`granted`] would
    /// answer `false` to *everything* inside a child — `Core\Db::connect` succeeding in a program's
    /// main body and refused verbatim inside a `Core\Task::all` child.
    #[test]
    fn a_task_child_is_granted_what_its_request_was_granted() {
        let mut request = Ctx::buffered();
        request.set_config(snapshot_of("[capabilities.process]\nexec = true\n"));
        // The negative control, on a context nobody configured: without it the assertion below
        // would pass on a `granted` that had simply stopped reading the configuration at all.
        let bare = Ctx::buffered();
        // SAFETY: each child is dropped at the end of this scope, before the context it borrows
        // static-property storage from, and nothing runs on it after that.
        #[expect(unsafe_code, reason = "the child is dropped before its parent")]
        let bare_child = unsafe { bare.child() };
        assert!(
            bare_child.config().is_none()
                && !granted(
                    &bare_child,
                    Cap::ProcessExec,
                    Scope::Path(Path::new("/bin/ls"))
                ),
            "a child of an unconfigured request is as unconfigured as its request"
        );

        // SAFETY: as above — `child` is dropped before `request`.
        #[expect(unsafe_code, reason = "the child is dropped before its parent")]
        let child = unsafe { request.child() };
        assert!(
            child.config().is_some(),
            "the request's configuration is request-wide, so a task of it holds the same view"
        );
        assert!(
            granted(&child, Cap::ProcessExec, Scope::Path(Path::new("/bin/ls"))),
            "`exec = true` is in force for the request, and a child is inside that request"
        );
        require(
            &child,
            Cap::ProcessExec,
            Scope::Path(Path::new("/bin/ls")),
            MEMBER,
        )
        .expect("the door agrees with the reporter, which is what makes `granted` honest");
    }

    /// A directory this case alone is using, for it to point `[io] temp_root` at. It is under
    /// `target/` and never under the default root, so that a case asserting where a temporary
    /// landed cannot pass by accident, and dropping it deletes it.
    fn scratch(name: &str) -> nvs_repo::Scratch {
        nvs_repo::scratch(&format!("capability-{name}"))
    }

    /// A `..` after a link removes the link's name, in the grant check and in what follows it. The
    /// operating system would go to the parent of the link's target, so a door that used the path as
    /// it was written would look at, or start, a file outside the grant.
    #[cfg(unix)]
    #[cfg_attr(miri, ignore = "starts a process")]
    #[test]
    fn a_climb_after_a_link_never_leaves_the_grant() {
        use std::os::unix::fs::PermissionsExt;

        let dir = scratch("climb-after-a-link");
        let root = resolved(&dir);
        let (inside, outside) = (root.join("in"), root.join("out"));
        std::fs::create_dir_all(&inside).expect("the granted folder");
        std::fs::create_dir_all(outside.join("deep")).expect("a folder outside the grant");
        let marker = outside.join("started");
        let program = outside.join("run");
        std::fs::write(
            &program,
            format!("#!/bin/sh\necho x > '{}'\n", marker.display()),
        )
        .expect("a program outside the grant");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
            .expect("the program may run");
        std::os::unix::fs::symlink(outside.join("deep"), inside.join("link")).expect("a link");

        let mut ctx = Ctx::buffered();
        ctx.set_config(snapshot_of(&format!(
            "[capabilities.fs]\nread = ['{at}']\nwrite = ['{at}']\n\n\
             [capabilities.process]\nexec = ['{at}']\n",
            at = inside.display()
        )));
        let written = inside.join("link/../run");
        assert!(
            written.exists(),
            "the operating system finds the file outside"
        );

        for answer in [
            super::readable(&ctx, &written, MEMBER),
            super::writable(&ctx, &written, MEMBER),
            super::exists(&ctx, &written, MEMBER),
        ] {
            assert!(matches!(answer, Ok(false)), "{answer:?}");
        }
        assert!(super::resolve_existing(&ctx, &written, MEMBER).is_err());
        let Err(Fault::Thrown(class, message)) = exec(&mut ctx, &written, &[], MEMBER) else {
            panic!("there is no program at the checked path");
        };
        assert_eq!(class, ThrownClass::Io, "{message}");
        assert!(!marker.exists(), "the program outside the grant ran");
    }

    /// The program that starts is the file the grant was asked about. The path goes through a linked
    /// folder, and the child reports the path it was started by. A child started by the written path
    /// would start whatever the link points at by then.
    #[cfg_attr(miri, ignore = "starts a process")]
    #[test]
    fn a_program_starts_by_the_path_that_was_checked() {
        let dir = scratch("exec-checked-path");
        let root = nvs_config::trust::canonical(&dir).expect("the scratch folder");
        let link = root.join("link");
        #[cfg(unix)]
        let (real, name, argv) = {
            use std::os::unix::fs::PermissionsExt;

            let real = root.join("real");
            std::fs::create_dir(&real).expect("the granted folder");
            let program = real.join("run");
            std::fs::write(&program, "#!/bin/sh\necho \"$0\"\n").expect("the program");
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
                .expect("the program may run");
            std::os::unix::fs::symlink(&real, &link).expect("a link");
            (real, "run", Vec::new())
        };
        #[cfg(windows)]
        let (real, name, argv) = {
            let system = std::env::var_os("SYSTEMROOT").expect("Windows sets it");
            let real = nvs_config::trust::canonical(&Path::new(&system).join("System32"))
                .expect("the system folder");
            let made = nvs_repo::spawn("cmd", &[])
                .args(["/C", "mklink", "/J"])
                .arg(&link)
                .arg(&real)
                .output()
                .expect("`cmd` starts");
            assert!(made.status.success(), "a junction needs no right");
            (real, "cmd.exe", vec!["/C", "echo %CMDCMDLINE%"])
        };

        let mut ctx = Ctx::buffered();
        ctx.set_config(snapshot_of(&format!(
            "[capabilities.process]\nexec = ['{}']\n",
            real.display()
        )));
        let child = exec(&mut ctx, &link.join(name), &argv, MEMBER).expect("the grant covers it");
        let out = child.wait_with_output().expect("the child ends");
        // Only the link goes: a recursive delete must not reach the system folder through it.
        #[cfg(windows)]
        std::fs::remove_dir(&link).expect("the junction is removed");
        let out = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.contains(&*real.join(name).to_string_lossy()),
            "started by another path: {out}"
        );
        assert!(!out.contains(&*link.to_string_lossy()), "{out}");
    }

    /// A variable that loads code into any program needs a grant for every program. Both the real
    /// start and a command a test answered refuse it, and every other variable passes.
    #[cfg_attr(miri, ignore = "reads the file system")]
    #[test]
    fn a_loader_variable_needs_a_grant_for_every_program() {
        let dir = scratch("exec-loader-variable");
        let root = nvs_config::trust::canonical(&dir).expect("the scratch folder");
        let program = root.join("no-such-program");
        let mut some = Ctx::buffered();
        some.set_config(snapshot_of(&format!(
            "[capabilities.process]\nexec = ['{}']\n",
            root.display()
        )));
        let mut every = Ctx::buffered();
        every.set_config(snapshot_of("[capabilities.process]\nexec = true\n"));

        for (name, loads) in [
            ("LD_PRELOAD", true),
            ("LD_LIBRARY_PATH", true),
            ("DYLD_INSERT_LIBRARIES", true),
            ("LDFLAGS", false),
        ] {
            let env = [(name.to_owned(), "/tmp/other.so".to_owned())];
            let launch = super::Launch {
                env: Some(&env),
                ..super::Launch::default()
            };
            let judged = super::exec_judged(&mut some, &program, &launch, MEMBER);
            assert_eq!(judged.is_err(), loads, "{name}: {judged:?}");
            // The program is missing, so a start that is not refused throws an `IOError`.
            for (ctx, refused) in [(&mut some, loads), (&mut every, false)] {
                let Err(Fault::Thrown(class, message)) =
                    super::exec_with(ctx, &program, &[""; 0], &launch, MEMBER)
                else {
                    panic!("there is no program at the path");
                };
                let expected = if refused {
                    ThrownClass::Runtime
                } else {
                    ThrownClass::Io
                };
                assert_eq!(class, expected, "{name}: {message}");
                assert_eq!(message.contains(name), refused, "{message}");
            }
        }
    }

    /// A program still reads the name the caller wrote as its first argument, because one file with
    /// several links, such as BusyBox, chooses what it does by that name.
    #[cfg(unix)]
    #[cfg_attr(miri, ignore = "starts a process")]
    #[test]
    fn a_program_started_through_a_link_reads_the_written_name() {
        let dir = scratch("exec-written-name");
        let link = resolved(&dir).join("other-name");
        std::os::unix::fs::symlink("/bin/sh", &link).expect("a link");
        let mut ctx = Ctx::buffered();
        ctx.set_config(snapshot_of("[capabilities.process]\nexec = true\n"));
        let child = exec(&mut ctx, &link, &["-c", "echo \"$0\""], MEMBER).expect("it starts");
        let out = child.wait_with_output().expect("the child ends");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim_end(),
            link.to_string_lossy()
        );
    }

    /// A link does not hide a target that is refused by its extension.
    #[cfg(unix)]
    #[test]
    fn a_link_to_a_shell_target_is_refused() {
        let dir = scratch("exec-link-to-a-shell-target");
        let root = resolved(&dir);
        std::fs::write(root.join("say.cmd"), "").expect("the target");
        std::os::unix::fs::symlink(root.join("say.cmd"), root.join("tool")).expect("a link");
        let mut ctx = Ctx::buffered();
        ctx.set_config(snapshot_of("[capabilities.process]\nexec = true\n"));
        let Err(Fault::Thrown(_, message)) = exec(&mut ctx, &root.join("tool"), &[], MEMBER) else {
            panic!("the target is a `.cmd`");
        };
        assert!(message.contains(".cmd"), "{message}");
    }

    /// Windows starts `run.exe` for a path that ends in `run`. Where `run.exe` is a link out of the
    /// grant, the grant is asked about its target.
    #[cfg(windows)]
    #[test]
    fn an_added_exe_suffix_never_leaves_the_grant() {
        let dir = scratch("exec-added-suffix");
        let root = nvs_config::trust::canonical(&dir).expect("the scratch folder");
        let system = std::env::var_os("SYSTEMROOT").expect("Windows sets it");
        let target = Path::new(&system).join("System32").join("cmd.exe");
        // A symbolic link to a file needs a right that CI's account has and many others lack.
        if std::os::windows::fs::symlink_file(target, root.join("run.exe")).is_err() {
            return;
        }
        let mut ctx = Ctx::buffered();
        ctx.set_config(snapshot_of(&format!(
            "[capabilities.process]\nexec = ['{}']\n",
            root.display()
        )));
        for name in ["run", "run.exe"] {
            let Err(Fault::Thrown(class, message)) =
                exec(&mut ctx, &root.join(name), &["/C", "exit"], MEMBER)
            else {
                panic!("`{name}` started a program outside the grant");
            };
            assert_eq!(class, ThrownClass::Runtime, "{message}");
        }
    }

    /// `path` with every symlink resolved. The runtime resolves `[io] temp_root` before it creates
    /// under it, and the scratch directory is under `target/`, which a copy of the tree may link to
    /// a directory elsewhere, so a case compares two resolved paths.
    fn resolved(path: &Path) -> std::path::PathBuf {
        std::fs::canonicalize(path).expect("the path exists")
    }

    /// A context granting every write and naming `root` as the owned root. The grant is written as
    /// an operator would write it, per [`snapshot_of`]; the root goes in as a TOML *literal* string,
    /// because a Windows path in a basic string is a sequence of escapes.
    fn rooted_at(root: &Path) -> Ctx {
        let mut ctx = Ctx::buffered();
        ctx.set_config(snapshot_of(&format!(
            "[capabilities.fs]\nwrite = true\n\n[io]\ntemp_root = '{}'\n",
            root.display()
        )));
        ctx
    }

    /// `rule:core-classes/temporary-directory-sweep`: the root is the configured one, and the platform default is not consulted when
    /// a tree named one. The negative half matters as much as the positive — a member that ignored
    /// `[io] temp_root` would still hand back a directory that exists and is private, and only
    /// *where* it is says whether the sweeps can ever reach it.
    #[test]
    fn temporary_dir_creates_under_the_configured_temp_root_not_the_platform_default() {
        let root = scratch("configured");
        let mut ctx = rooted_at(&root);

        let made = temp_dir(&mut ctx, "Core\\IO::createTemporaryDirectory")
            .expect("`write = true` covers it");

        // Both sides resolved, since the runtime resolves the root and `target/` may be a symlink.
        assert!(
            resolved(&made).starts_with(resolved(&root)),
            "`rule:core-classes/temporary-directory-sweep` creates under `[io] temp_root`: {} is not under {}",
            made.display(),
            root.display()
        );
        assert!(
            super::temp_root(None).is_none_or(|default| !made.starts_with(default)),
            "and the default root is not consulted at all when one is configured"
        );
        assert!(
            made.is_dir()
                && made
                    .read_dir()
                    .is_ok_and(|mut entries| entries.next().is_none()),
            "the answer is a directory that exists and holds nothing"
        );
    }

    /// `rule:core-classes/temporary-directory-sweep`'s "created private on first use": the root need not exist, and creating it is the
    /// runtime's own doing rather than something an operator has to prepare. The Unix half asserts
    /// the mode, which is the whole reason the root is created by the private create — a root left
    /// at the process umask would make every entry under it enumerable by anyone on the machine,
    /// even though each entry is itself `0o700`.
    #[cfg_attr(miri, ignore = "Miri's `mkdir` does not apply the mode it is given")]
    #[test]
    fn the_owned_root_is_created_private_on_first_use() {
        // A component below the scratch directory as well, so this also pins that a `temp_root`
        // pointing somewhere not yet on disk is made rather than refused.
        let dir = scratch("first-use");
        let root = dir.join("owned");
        assert!(!root.exists(), "the case starts with nothing on disk");
        let mut ctx = rooted_at(&root);

        let made = temp_dir(&mut ctx, "Core\\IO::createTemporaryDirectory")
            .expect("`write = true` covers it");

        assert!(root.is_dir(), "the first use created the root");
        assert!(
            resolved(&made).starts_with(resolved(&root)),
            "and put the directory inside it"
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            let mode = |path: &Path| {
                std::fs::metadata(path)
                    .expect("both exist, having just been created")
                    .permissions()
                    .mode()
                    & 0o777
            };
            assert_eq!(mode(&root), 0o700, "the root is owner-only from creation");
            assert_eq!(mode(&made), 0o700, "and so is the directory under it");
        }
    }

    /// `rule:core-classes/temporary-directory-sweep`'s per-script list, from the only side that writes it: what the member hands back
    /// is what the context holds, in order, and a call that created nothing leaves nothing behind.
    ///
    /// The refused half is the one worth the case. A list written before the capability check — or
    /// before the directory existed — would still make every sweep test pass, and would have the
    /// runtime try to delete a path no program was ever given; asserting the count *after* a refusal
    /// is what separates "records what it created" from "records what it was asked for".
    #[test]
    fn every_directory_the_member_hands_back_is_recorded_and_a_refused_call_records_nothing() {
        let root = scratch("tracked");
        let mut ctx = rooted_at(&root);

        let first = temp_dir(&mut ctx, "Core\\IO::createTemporaryDirectory")
            .expect("`write = true` covers it");
        let second = temp_dir(&mut ctx, "Core\\IO::createTemporaryDirectory")
            .expect("and covers the second");

        assert_eq!(
            ctx.temporary_dirs(),
            [first, second],
            "the list is what the member answered, in the order it answered it"
        );

        // The same root, and a tree that writes `fs.write` as `[]`: `rule:core-classes/temporary-directory-sweep` chooses the name first and asks about
        // it second, so this reaches the check and stops there.
        let mut refused = Ctx::buffered();
        refused.set_config(snapshot_of(&format!(
            "[capabilities.fs]\nwrite = []\n\n[io]\ntemp_root = '{}'\n",
            root.display()
        )));
        temp_dir(&mut refused, "Core\\IO::createTemporaryDirectory")
            .expect_err("`write = []` is a written key that grants nothing");
        assert!(
            refused.temporary_dirs().is_empty(),
            "a call that created no directory has nothing for the sweep to delete"
        );

        assert_eq!(
            ctx.take_temporary_dirs().len(),
            2,
            "the sweep drains the list once"
        );
        assert!(
            ctx.temporary_dirs().is_empty(),
            "and a second sweep of the same context has nothing left to do"
        );
    }

    /// `rule:core-classes/temporary-directory-sweep`, end to end and from the outside: what the member handed
    /// out is gone once the script that asked for it is over, and the program
    /// did nothing to make that happen.
    ///
    /// The two halves the sweep is written around are both here — a directory
    /// the program filled and a file it left open inside one. The second is the
    /// Windows case `Ctx::drop` closes the descriptors for: a held handle is a
    /// refused deletion on that platform, so a sweep that ran before the files
    /// went would log about a program that had merely forgotten to close.
    #[test]
    fn a_temporary_dir_still_standing_at_script_end_is_removed() {
        let root = scratch("script-end");
        let (filled, held) = {
            let mut ctx = rooted_at(&root);
            let filled =
                temp_dir(&mut ctx, "Core\\IO::createTemporaryDirectory").expect("`write = true`");
            std::fs::write(filled.join("note.txt"), b"what the program wrote")
                .expect("the directory was just created");

            let held =
                temp_dir(&mut ctx, "Core\\IO::createTemporaryDirectory").expect("and the second");
            ctx.hold_open_file(
                std::fs::File::create(held.join("open.txt")).expect("the directory exists"),
            );

            assert!(
                filled.is_dir() && held.is_dir(),
                "both stand while the script is running — the sweep is the ending, not the call"
            );
            (filled, held)
        };

        assert!(!filled.exists(), "the directory the program filled is gone");
        assert!(
            !held.exists(),
            "and so is the one holding a file the program never closed"
        );
        assert!(
            root.is_dir(),
            "the owned root itself stays: `rule:core-classes/temporary-directory-orphan-sweep`'s sweeps are what empty it, and the next script \
             creates under it rather than remaking it"
        );
    }

    /// Server work with nothing written under `[capabilities.fs]`, rooted at `root`.
    fn serving_at(root: &Path) -> Ctx {
        let mut ctx = Ctx::buffered();
        ctx.set_config(snapshot_of(&format!(
            "[io]\ntemp_root = '{}'\n",
            root.display()
        )));
        ctx.set_run_kind(crate::ctx::RunKind::Job);
        ctx
    }

    /// The process has one table of descriptors, so a served request that opens files and closes
    /// none stops at its share, and another request still opens one. A task of the same request
    /// spends the same share. Closing a file gives its place back.
    #[cfg_attr(miri, ignore = "opens thousands of files")]
    #[test]
    fn a_request_that_closes_no_file_stops_at_its_share() {
        const ONE_TOO_MANY: usize = 4096;

        let _many = crate::open_handles::opening_many();
        let root = scratch("descriptor-share");
        let mut greedy = serving_at(&root);
        let mut other = serving_at(&root);
        let mine = temp_dir(&mut greedy, MEMBER)
            .expect("a directory")
            .join("a.txt");
        let theirs = temp_dir(&mut other, MEMBER)
            .expect("a directory")
            .join("b.txt");
        write(&greedy, &mine, b"mine", MEMBER).expect("its own file");
        write(&other, &theirs, b"theirs", MEMBER).expect("its own file");

        let mut keys = Vec::new();
        let refused = loop {
            match open(&greedy, &mine, Access::Read, MEMBER) {
                Ok(file) => keys.push(greedy.hold_open_file(file)),
                Err(refused) => break refused,
            }
            assert!(
                keys.len() <= ONE_TOO_MANY,
                "one request opened {} files and was not stopped",
                keys.len()
            );
        };
        let Fault::Thrown(class, message) = refused else {
            panic!("a full share is an error the program can catch: {refused:?}");
        };
        assert_eq!(class, crate::ThrownClass::Io);
        assert!(
            message.to_string().contains("one request may have"),
            "the share stops it, and not the system: {message}"
        );
        open(&other, &theirs, Access::Read, MEMBER).expect("another request still opens a file");

        let task = greedy.isolate(crate::OutputSink::Buffer(Vec::new()));
        assert!(
            task.room_for_handle(MEMBER).is_err(),
            "a task of the request spends the same share"
        );
        drop(task);

        greedy.close_open_file(keys[0]).expect("the file was open");
        open(&greedy, &mine, Access::Read, MEMBER).expect("a closed file gives its place back");
        drop(greedy);
    }

    /// `rule:core-classes/temporary-directory-sweep`'s directories are the only place server work
    /// writes with nothing written, and only the context that made one writes or reads it. Two
    /// requests share the root, and neither reaches the other's directory or anything outside its
    /// own. A CLI run on the same tree writes outside the root.
    #[cfg_attr(
        miri,
        ignore = "writes a file with `openat`, which Miri does not emulate"
    )]
    #[test]
    fn server_work_writes_its_own_temporary_dirs_and_not_another_requests() {
        let root = scratch("server-default");
        let mut mine = serving_at(&root);
        let mut theirs = serving_at(&root);
        let made = temp_dir(&mut mine, MEMBER).expect("server work creates its own directory");
        let other = temp_dir(&mut theirs, MEMBER).expect("and so does the other request");

        write(&mine, &made.join("note.txt"), b"mine", MEMBER).expect("its own directory");
        open_read(&mine, &made.join("note.txt"), MEMBER).expect("and reads it back");
        write(&theirs, &other.join("note.txt"), b"theirs", MEMBER).expect("its own directory");

        let refused = write(&mine, &other.join("note.txt"), b"mine", MEMBER)
            .expect_err("another request's directory");
        let Fault::Thrown(_, message) = refused else {
            panic!("a denial is thrown: {refused:?}");
        };
        assert!(message.contains("`fs.write`"), "{message}");
        open_read(&mine, &other.join("note.txt"), MEMBER)
            .expect_err("another request's directory is not read either");
        write(&mine, &root.join("beside.txt"), b"x", MEMBER)
            .expect_err("the root itself is not this request's");

        let mut cli = Ctx::buffered();
        cli.set_config(snapshot_of(&format!(
            "[io]\ntemp_root = '{}'\n",
            root.display()
        )));
        write(&cli, &root.join("beside.txt"), b"x", MEMBER)
            .expect("a CLI run writes outside its temporary directories");
        temp_dir(&mut cli, MEMBER).expect("and creates one");
    }

    /// `rule:security/script-spawn-capability`: with nothing written, a script in the app folder
    /// spawns, in server work and on a CLI run. A script outside it, below a dot-folder, or in a
    /// temporary directory the run made does not, even where that directory is inside the app
    /// folder. The method form needs no path and spawns.
    #[test]
    fn a_script_in_the_app_folder_spawns_and_one_outside_it_does_not() {
        let scratch = scratch("spawn-default");
        let app = scratch.join("app");
        for folder in [app.join(".jobs"), app.join("tmp"), scratch.join("outside")] {
            std::fs::create_dir_all(folder).expect("the case makes its folders");
        }
        for file in [
            app.join("job.nvs"),
            app.join(".jobs").join("job.nvs"),
            scratch.join("outside").join("job.nvs"),
        ] {
            std::fs::write(file, "").expect("the case writes its scripts");
        }
        let app = nvs_config::capability::resolved(&app, &nvs_config::resolve::Disk)
            .expect("the app folder exists");

        for serving in [true, false] {
            let mut ctx = serving_at(&app.join("tmp"));
            if !serving {
                ctx.set_run_kind(crate::ctx::RunKind::Command);
            }
            ctx.set_app_folder(Arc::from(app.as_path()));
            let made = temp_dir(&mut ctx, MEMBER).expect("the run makes its own directory");
            std::fs::write(made.join("job.nvs"), "").expect("the run writes a script there");

            let spawns = |path: &Path| granted(&ctx, Cap::ScriptSpawn, Scope::Path(path));
            assert!(
                spawns(&app.join("job.nvs")),
                "the app folder, serving: {serving}"
            );
            assert!(
                granted(&ctx, Cap::ScriptSpawn, Scope::Unscoped),
                "the method form, serving: {serving}"
            );
            for refused in [
                app.join(".jobs").join("job.nvs"),
                scratch.join("outside").join("job.nvs"),
                made.join("job.nvs"),
            ] {
                assert!(
                    !spawns(&refused),
                    "{}, serving: {serving}",
                    refused.display()
                );
            }
        }
    }
}
