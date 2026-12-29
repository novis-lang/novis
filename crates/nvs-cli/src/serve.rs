//! `nvs serve`: one worker per core, every socket `[server] listen` names, and
//! every request running one entry file as
//! `rule:security/isolate-shares-nothing`'s isolate.
//!
//! [`nvs_server::serve::serve_on_this_core`] is the loop and
//! `rule:concurrency/one-future-per-connection`
//! is what drives a connection on it; what this module owns is what only the
//! binary can supply — the socket the loop accepts on, the clock it holds a
//! connection to, the handler that says which isolate a request is, and
//! [`Scheduled`], which says the same for a `[[schedule]]` entry that fires
//! beside it ([`nvs_server::schedule`], `rule:config/a-scheduled-run-is-a-root-isolate`). Every one is the same
//! split: this crate has the front end, so turning a path into a program is
//! here, and the loop and the ticker are there.
//!
//! # Decision: the configuration's mounts are the table, a bare file is a table of one, and a written table needs no file
//!
//! `rule:http-server/a-path-is-never-derived-from-a-url`
//! is the server's governing rule — a request *selects* an entry point from
//! a set enumerated before it arrived and may never construct one — and the
//! mount table (`rule:http-server/a-request-resolves-in-five-steps`) is that
//! set. A tree that writes `[[server.mount]]` gets **the whole of it**:
//! [`nvs_config::mount::expand`] walked the globs of
//! `rule:http-server/a-mount-table-expands-at-boot` against the disk, and this
//! command binds a socket over the table that produced. A tree that writes none, started with a `<file>`, is served through [`one_mount`]:
//! that file at `/` with its own directory as the mount root — not `expand`'s
//! implicit mount, which names a default entry this command was not told to
//! serve.
//!
//! **`<file>` is optional over a tree that writes `[[server.mount]]`, and a
//! start with none serves that table whole.** A deployment of many modules
//! therefore names none of them to start, and does not stop starting when the
//! one it named is removed. A start that names no file over a tree that writes
//! no mount is refused, and so is a table of nothing — a `scan` that matched no
//! file: `expand`'s implicit mount is never reached from here, so nothing runs
//! that neither the command line nor the configuration named
//! (`rule:http-server/the-served-file-is-optional`).
//!
//! **The argument does not override the table; it has to be in it, and that is
//! its only role.** A `<file>` that is not one of the mounted entries is refused
//! before the socket exists, because a command told to serve a file and then
//! serving a different application is the one outcome neither reading wants.
//! It selects no configuration. The process boots from
//! [`nvs_config::Snapshot::host`], the global tree with no `[[app]]` block
//! folded, which the door and every process-wide key read, and each served
//! entry runs under the snapshot the blocks matching its own file fold to
//! (`rule:config/every-matching-app-block-applies-least-specific-first`). A
//! start with a file and a start without one serve the same configuration
//! (`rule:http-server/the-served-file-is-optional`).
//!
//! **Every mounted entry is compiled before the socket is bound.** A mount that
//! does not compile is kept, logged and served as a `500` until an edit
//! compiles, which is what a running server does after a broken edit
//! (`rule:config/a-broken-edit-fails-the-requests-that-resolve-it`), so one
//! broken module of many does not stop the others. The start fails only where
//! no mount compiles, so a supervised server with nothing to serve does not
//! restart in a loop, and where a compiled unit fails the origin check. Every
//! request then goes through
//! [`nvs_server::Table::select`]'s five steps. `[server] static` and `dispatch`
//! are read off the tree as written, which is
//! [`nvs_server::Table::from_config`]'s fail-closed reading of them, and a step 3
//! selection is answered by [`nvs_server::statics`]: one static policy, the same
//! one a proxied origin serves under.
//!
//! # Decision: every entry is bound, and the flag is the last word
//!
//! `[server] listen` is a flat array
//! (`rule:http-server/the-server-block-is-boot-class`) and
//! `rule:http-server/the-accept-fan-out-is-one-worker-per-core` binds **every**
//! entry of it, in the order written, before anything accepts: [`addresses`]
//! resolves the set and [`bind_all`] binds it, so a deployment answering on two
//! ports is two listening sockets rather than one and a note about the other.
//! [`handles_for`] then gives every worker its own handle on every one of them
//! and [`serve_on_worker`] is what a core does with them — one accept loop per
//! socket, on that core's own scheduler. `--listen` and `--port` override the
//! file, on that rule's own sentence; they conflict with each other, because two
//! spellings of one address is a question guessing an answer to would be worse
//! than refusing.
//!
//! A Unix-domain entry is bound where `rule:http-server/a-unix-socket-listener`
//! admits one, with `[server] socket_mode` on it, and on Windows — which has no
//! listener for one — the whole set is refused **once**, in [`addresses`],
//! before a socket exists. A refusal taken where a listener is bound would
//! report one deployment mistake once per core and leave the process
//! half-listening while it did. Past the bind the family is inside the value
//! ([`Socket`], `nvs_host::NvsConnection`) and no accept loop asks about it.
//!
//! **What it spends**, per `rule:programs/memory-priority`:
//! one compiled unit per mounted entry, held for the life of the process and
//! shared by every request that runs it (`rule:security/isolate-shares-nothing`'s "shares immutable compiled code",
//! which is [`crate::script`]'s cache and nothing else), plus whatever the accept
//! loop holds per connection in flight. Nothing accumulates per request answered.
//! One thread for the process, not one per core, and one watched
//! entry per
//! *running* core: [`nvs_host::Watchdog`], which every worker registers itself
//! with once it holds a reactor and deregisters from when it ends. A stall
//! report costs a core nothing at all — it is read off the deadline each accept
//! loop already publishes. `rule:errors/on-limit`'s CPU ceiling costs it one
//! publication per request in flight, made when the request's isolate starts and
//! withdrawn when it ends ([`nvs_host::Isolate::watched_by`]), and one reading
//! of its own clock at each task switch that leaves or enters a request, which
//! `nvs_host::watchdog`'s *Charging a request for the time it runs* prices.
//! Nothing is written at a safepoint, and nothing accumulates per request
//! answered.
//!
//! # Decision: the snapshot this command publishes is what a served request reads
//!
//! What makes a ceiling live is the configuration reaching the request, not the
//! publication above. This command holds the tree in an
//! [`nvs_config::Current`] and hands `nvs_server`'s accept loop the holder, and
//! that loop writes a clone of what it holds onto the connection's own context
//! at the start of every request — `rule:config/the-config-is-an-immutable-snapshot`'s
//! one clone, taken when a request starts rather than when its peer dialled,
//! because one connection carries any number of requests and a tree read once
//! per socket would answer under whatever stood when that peer arrived.
//! `Ctx::set_config` refreshes the limits off the snapshot it is handed, so
//! `Ctx::cpu_limit` is the `[limits]` ceiling the tree wrote and
//! `nvs_runtime::capability` answers with the grants a mounted entry asks for.
//!
//! **The holder is what makes a reload a reload.** A reload publishes into this
//! one ([`crate::reload`]), so a saved configuration file is serving from the
//! next request rather than from the next start; a request already running
//! keeps the snapshot it took, and the boot's
//! own `Boot`-class reads above are never asked again. The `Core` each worker
//! is handed carries the boot snapshot beside the holder, which arms the
//! schedule roster on the core that ticks and each core's part of the queue
//! workers. Each of those
//! then follows the holder: the ticker re-arms its roster, and the queue's
//! [`crate::worker::Crew`] starts and stops workers.
//!

use std::cell::Cell;
use std::net::{SocketAddr, ToSocketAddrs as _};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;

use jiff::ZonedDateTime;
use nvs_config::mount::Mounted;
use nvs_config::server::{
    Listen, capacity_for, connection_bounds_for, listen_on, waits_for, watchdog_margin_for,
    workers_for,
};
use nvs_diagnostics::{Diagnostics, SourceMap};
use nvs_host::{Isolate, NvsListener, Output};
use nvs_runtime::script::Program;
use nvs_runtime::spool::LogSource;
use nvs_runtime::{Ctx, Inbound, OutputSink, TaskRoot, Value};
use nvs_server::{
    Admission, Arrived, Ceiling, Cors, Incoming, Origin, Reply, Request, Resolved, Secure, Serving,
    Trusted, What,
};

use crate::script::Compiler;
use crate::server_log::say;
use crate::service::{Notify, State};

#[cfg(feature = "exporter")]
mod exporters;
pub(crate) mod mounts;

/// Run a Novis application until stopped: HTTP requests on every core, the
/// `[[schedule]]` entries on the first core, and the `[queue]` workers
/// spread over every core.
///
/// One process is the whole deployment — one unit to install and one thing
/// to supervise — and stopping it drains all three: no request, no fire and
/// no claimed job is abandoned, and nothing new is taken. A tree that writes
/// no `[[schedule]]` spawns no ticker and one that writes no `[queue]`
/// starts no worker, so each costs a read at boot and no task at all.
///
/// The development server and the proxied origin are the same command.
/// Every file it serves is compiled before the socket is bound, and every
/// request runs one of them in an isolate that shares nothing with any
/// other request.
///
/// `nvs serve app.nvs` serves that one file. `nvs serve` with no file
/// serves every file that the `[[server.mount]]` blocks in the
/// configuration mount.
///
/// A quiet server gives memory back. After 30 seconds with no request,
/// each worker returns its free memory to the system. After 10 minutes, it
/// closes its idle connections and unloads each program no request used.
/// In production, a program is unloaded after one hour.
// `rule:concurrency/one-process-serves-requests-schedules-and-jobs` is why
// the first paragraph names three subsystems: what an operator reads off
// `--help` is the mental model they form of the process, and one naming the
// accept loop alone is what sends them looking for a second thing to
// install. `rule:http-server/two-deployments-and-nothing-a-proxy-owns` and
// `rule:security/isolate-shares-nothing`. The mount table
// (`rule:http-server/a-request-resolves-in-five-steps`) is the set of entry
// points, and this module's doc owns why the argument is optional and why one
// path on the command line is `rule:http-server/a-path-is-never-derived-from-a-url`
// rather than an exception to it.
#[derive(clap::Args)]
pub(crate) struct Args {
    #[command(flatten)]
    pub(crate) in_place: crate::in_place::Switch,
    /// The file every request runs. It is optional when the configuration
    /// has `[[server.mount]]` blocks: the server then serves every file
    /// that those blocks mount.
    file: Option<PathBuf>,
    /// The address to listen on, as `host:port` — the last word over
    /// `[server] listen`.
    // `rule:http-server/the-server-block-is-boot-class`.
    #[arg(long, value_name = "ADDR")]
    listen: Option<String>,
    /// The port to listen on, keeping the host `[server] listen` chose.
    ///
    /// Conflicts with `--listen` rather than being merged into it: two
    /// spellings of one address are two requests, and guessing which was
    /// meant is worse than saying so.
    #[arg(long, conflicts_with = "listen", value_name = "PORT")]
    port: Option<u16>,
    /// Answer the test lines of the reload endpoint, such as the one
    /// that moves the idle clock.
    // Hidden: only the tests and `bun nv serve-mem` pass it
    // (`crate::reload_endpoint::answer_probes`).
    #[arg(long, hide = true)]
    probe: bool,
}

impl Args {
    /// Runs `nvs serve` from a command line, under the service control
    /// manager when one started this process.
    pub(crate) fn run(self, config: &[PathBuf], init: crate::config::Init) -> ExitCode {
        if self.probe {
            crate::reload_endpoint::answer_probes();
        }
        crate::serve_command(self.file, self.listen, self.port, config.to_vec(), init)
    }

    /// Runs `nvs serve` as `nvs service run` does: inline, on this terminal.
    pub(crate) fn hosted(self, config: &[PathBuf], init: crate::config::Init) -> ExitCode {
        if self.probe {
            crate::reload_endpoint::answer_probes();
        }
        run(
            self.file.as_deref(),
            self.listen.as_deref(),
            self.port,
            config,
            init,
            None,
        )
    }
}

/// `nvs serve [<file>]` — resolve the tree, build the mount table, compile every
/// entry in it, bind the socket and run the accept loop until this process is
/// stopped.
///
/// The order is the whole of `rule:http-server/a-path-is-never-derived-from-a-url`:
/// the configuration is refused before
/// anything is compiled, every mounted entry is compiled before anything is
/// bound, and the socket exists only once there is something for it to answer
/// with.
///
/// `debugger` is `nvs dap`'s session. Under one, the tree starts in
/// `development` whatever it writes, and every entry is compiled under the
/// debug switch with each request attached to the session
/// (`rule:ide/the-debug-adapter-does-not-wait-for-an-editor`).
pub(crate) fn run(
    path: Option<&Path>,
    listen: Option<&str>,
    port: Option<u16>,
    config: &[PathBuf],
    init: crate::config::Init,
    debugger: Option<&nvs_host::debug::Debugger>,
) -> ExitCode {
    // The sockets a systemd socket unit passed, taken first: reading them
    // removes their variables, which must happen before any thread exists.
    let passed = passed_by_systemd();
    // Before any request, because a request's share of the descriptors is counted from it once.
    nvs_runtime::descriptors::raise();
    // Made now, before any request or job names a path: a list made on first use is in the
    // live heap of every rest after that use, and not of the ones before it.
    nvs_runtime::capability::resolve_reserved_folders();
    if debugger.is_some() {
        crate::config::serve_in_development();
    }
    // `rule:config/the-config-is-an-immutable-snapshot`'s snapshot, resolved exactly as `nvs run` resolves it and
    // for the same reason: a tree that does not resolve is a refusal to start.
    // The `[server]` keys read below are `Boot`-class (`rule:http-server/the-server-block-is-boot-class`),
    // so this is the only time they are read. It is the host's snapshot, with
    // no `[[app]]` block folded: each served entry's own is folded from
    // `blocks` once the table below names the entries
    // (`rule:http-server/the-served-file-is-optional`).
    let mut sources = SourceMap::new();
    let ((snapshot, blocks, origins), root) =
        match crate::config::boot_set(config, &mut sources, init) {
            Ok(all) => all,
            Err(diagnostic) => return report(diagnostic, &sources),
        };
    // `rule:config/the-resolved-root-is-announced-and-stored`: which file was read is one line
    // here, and a reload reads `root.stored()` rather than choosing again.
    for line in root.lines() {
        say(LogSource::Start, &line);
    }
    say(
        LogSource::Start,
        &crate::config::log_destination(&snapshot.config),
    );
    if !snapshot.warnings.is_empty() {
        let mut diags = Diagnostics::new();
        for warning in &snapshot.warnings {
            diags.report(warning.clone());
            nvs_runtime::spool::server_log(
                LogSource::Start,
                nvs_render::Level::Warn.name(),
                &warning.message,
                serde_json::Map::new(),
            );
        }
        crate::render_diagnostics(&mut diags, &sources);
    }
    // `rule:testing/debug-mode-directive`: a server runs no probe but a development server's
    // `coverage`, so a tree naming another stops the boot here and stops a reload in
    // `crate::reload`.
    if let Err(diagnostic) = nvs_config::debug::refuse_serving(&snapshot.config, &origins) {
        return report(diagnostic, &sources);
    }
    // Every `[[extension]]` file, read and verified against its pin before
    // anything listens: one that does not load stops the boot, naming its line.
    match crate::extensions::loaded(
        &snapshot.config,
        &origins,
        &sources,
        crate::extensions::Requests::Served,
    ) {
        Ok(set) => crate::extensions::install(set),
        Err(diagnostic) => return report(diagnostic, &sources),
    }
    // The outbound TLS client, built before a worker exists: it is the
    // process's one answer to whose certificates a handler believes
    // (`rule:security/one-tls-client`), and every core shares it.
    // `crate::config::install_tls_client` owns why the call is here.
    if let Err(diagnostic) = crate::config::install_tls_client(&snapshot) {
        return report(diagnostic, &sources);
    }

    // `rule:core-classes/temporary-directory-orphan-sweep`'s orphan sweep, the moment the root is knowable and long
    // before a socket exists. [`sweep_orphans`] owns why it is here, why no
    // other subcommand does it, and why nothing it finds can refuse this start.
    sweep_orphans(&snapshot.config);

    // Both halves of `rule:http-server/the-server-block-is-boot-class` this loop
    // can keep today, the waits and the listeners. Neither can refuse here in
    // practice — `nvs_config::server::validate` is the boot pass and it ran
    // above — but a resolution reported twice is better than one swallowed,
    // and the origins map `boot_origins` kept is what points a refusal at the
    // line it came from.
    let waits = match waits_for(&snapshot.config, &origins) {
        Ok(waits) => waits,
        Err(diagnostic) => return report(diagnostic, &sources),
    };
    let configured = match listen_on(&snapshot.config, &origins) {
        Ok(entries) => entries,
        Err(diagnostic) => return report(diagnostic, &sources),
    };
    // `rule:concurrency/connection-bounds-are-finite`'s table for the boot's
    // snapshot: what a `[server.connection]` block wrote, over the finite set
    // `nvs_server::bounds::Connection` ships. A snapshot published later
    // brings its own, and each core's `nvs_server::Record` derives it for the
    // next connection, as it does the waits.
    let bounds = match connection_bounds_for(&snapshot.config, &origins) {
        Ok(written) => nvs_server::bounds::Connection::configured(written),
        Err(diagnostic) => return report(diagnostic, &sources),
    };
    // `rule:http-server/admission-is-arithmetic-not-a-number`'s inputs: the
    // written `max_in_flight`, the per-request cap and this machine's budget.
    // The host's numbers are checked here, before anything else is read; the
    // numbers admission uses are taken once the publish below names every
    // entry's cap.
    if let Err(diagnostic) = capacity_for(&snapshot.config, &origins) {
        return report(diagnostic, &sources);
    }
    // `rule:http-server/the-accept-fan-out-is-one-worker-per-core`'s core count, read at boot
    // beside the valve because the key is `Boot`-class. It is a bound
    // and not a request for one — a written count is neither raised to this machine's parallelism
    // nor clamped down to it — so the only thing it can refuse is the `0` that leaves nothing
    // accepting.
    let workers = match workers_for(&snapshot.config, &origins) {
        Ok(workers) => workers,
        Err(diagnostic) => return report(diagnostic, &sources),
    };
    // `[server] watchdog_margin`, read once here because the process builds its one watchdog
    // once, below; `None` is the built-in default.
    let margin = match watchdog_margin_for(&snapshot.config, &origins) {
        Ok(written) => written.unwrap_or(nvs_config::defaults::SERVER_WATCHDOG_MARGIN),
        Err(diagnostic) => return report(diagnostic, &sources),
    };
    // `rule:http-server/secure-headers-with-nothing-written`'s header set, resolved once beside the valve: with nothing
    // written under `[http.headers]` it is the whole of what every response this
    // server writes carries beside its body, and `nvs_server::secure` owns the
    // details that are decisions rather than transcription.
    // `rule:http-server/trusted-proxies-is-empty-and-empty-reads-nothing`: who may assert a client address or a scheme, resolved once
    // here beside the two above. An entry that names no network is dropped and
    // reported — `nvs_server::forwarded`'s module doc owns why dropping is the
    // fail-safe direction, and this is the boot that has somewhere to say so.
    let (trusted, unreadable) = Trusted::of(
        snapshot
            .config
            .server
            .as_ref()
            .and_then(|server| server.trusted_proxies.as_deref())
            .unwrap_or_default(),
    );
    for entry in unreadable {
        say(
            LogSource::Start,
            &format!(
                "note: [server] trusted_proxies entry {entry:?} names no address or network, and is ignored"
            ),
        );
    }
    // Read here because the resolved set is about to become the server's, and
    // the boot `Warn` below needs the address this process actually binds —
    // which the flags have not had their say over yet.
    let nobody_trusted = trusted.is_empty();
    let wanted = match addresses(&configured, listen, port) {
        Ok(wanted) => wanted,
        Err(refusal) => {
            say(LogSource::Start, &format!("error: {refusal}"));
            return ExitCode::FAILURE;
        }
    };
    // Read beside the set it applies to and before anything is bound, because
    // it is the whole of who may connect to a socket path
    // (`nvs_config::server::socket_mode_for`) and a value this boot could not
    // read is one it must not guess at. Resolved even where the set holds no
    // Unix entry, so a tree carrying the key is refused for a bad one on every
    // platform rather than on the ones that would have used it.
    let socket_mode = match nvs_config::server::socket_mode_for(&snapshot.config, &origins) {
        Ok(mode) => mode,
        Err(diagnostic) => return report(diagnostic, &sources),
    };
    // `rule:http-server/trusted-proxies-is-empty-and-empty-reads-nothing`'s boot `Warn`, whose question is
    // [`forgot_its_proxies`]'s. That is the shape of a proxied deployment that
    // forgot the directive — nothing off this machine can reach it except
    // through a proxy, and it is about to answer that proxy's address, or no
    // address at all over a socket, as every client's.
    //
    // A warning and not a refusal, because the same facts also describe a
    // correct single-machine deployment that has no proxy at all, and this
    // server cannot tell those apart. It is asked only of a tree that wrote a
    // `[server]` block, because a directive can only be forgotten out of a
    // block somebody wrote. `nvs serve app.nvs` with no configuration at all is
    // the *development* server of
    // `rule:http-server/two-deployments-and-nothing-a-proxy-owns` and matches every other fact on the way to
    // matching nothing, and a line every such run prints is a line every
    // operator learns to skip.
    let started_in = snapshot
        .config
        .mode
        .as_ref()
        .and_then(|mode| mode.default.as_deref())
        .unwrap_or(nvs_config::mode::PRODUCTION);
    let wrote_a_server_block = snapshot.config.server.is_some();
    if forgot_its_proxies(nobody_trusted, wrote_a_server_block, started_in, &wanted) {
        say(
            LogSource::Start,
            &format!(
                "warning: [server] trusted_proxies is empty and every address this server binds ({}) \
             is loopback or a Unix socket, so no forwarded header is read and \
             `Core\\Request::clientIp()` will answer the proxy's own address, or `null` over a \
             socket; write the proxy's address or network there",
                wanted.iter().map(written_as).collect::<Vec<_>>().join(", ")
            ),
        );
    }

    // The mount table. A tree that writes `[[server.mount]]` is served through
    // the whole of it — `expand` walks its globs against the disk — whether or
    // not a file was named. A named file over a tree that writes none is that
    // file, at `/`, with the directory it sits in as the mount root. The module
    // doc's § *Decision* owns which of these a run gets and why the argument
    // has the last word over neither.
    //
    // The expansion is read through `mounts::Stamping`, so the directories it
    // looked in are stamped before it looked: those stamps are where the
    // background expansion below starts comparing from.
    let stamping = mounts::Stamping::default();
    let written = match table_for(path, &snapshot, &origins, &stamping) {
        Ok(written) => written,
        Err(NoTable::Reported(diagnostic)) => return report(*diagnostic, &sources),
        Err(NoTable::Said(refusal)) => {
            say(LogSource::Start, &format!("error: {refusal}"));
            return ExitCode::FAILURE;
        }
    };
    // One publish: the host's snapshot, and every mounted entry's own folded
    // from the `[[app]]` blocks that match it, now, so a block that does not
    // fold for one entry refuses the start. An entry `dispatch = "path"`
    // reaches later is folded on the request that first runs it.
    let entries: Vec<PathBuf> = written.iter().map(|mount| mount.entry.clone()).collect();
    let published = match nvs_config::Published::new(
        Arc::clone(&snapshot),
        blocks,
        &entries,
        &crate::config::ServedFiles,
    ) {
        Ok(published) => published,
        Err(diagnostic) => return report(diagnostic, &sources),
    };
    // `rule:routing/an-origin-is-per-mount-and-checked-at-boot`'s fallback,
    // folded into the rows once and here, so that every reader below — the boot
    // check and the door alike — has one field to read and cannot disagree
    // about which of the two keys applied. Each row falls back to the `[app]
    // origin` of its own entry's snapshot. The rows as written are kept too,
    // for the fold a reload of `[[app]] origin` asks for (`mounts`'s module doc).
    let mut mounts = written.clone();
    fold_origins(&mut mounts, &published);
    for line in default_reads(&mounts, &published) {
        say(LogSource::Start, &line);
    }
    // `rule:http-server/admission-is-arithmetic-not-a-number`'s numbers, with
    // the largest cap any mounted entry's own snapshot gives a request, because
    // that is what one admitted request may grow to hold.
    let folded = published.snapshots();
    let entries: Vec<&nvs_config::Config> =
        folded.iter().map(|snapshot| &snapshot.config).collect();
    let capacity = match nvs_config::server::capacity_across(&snapshot.config, &entries, &origins) {
        Ok(capacity) => capacity,
        Err(diagnostic) => return report(diagnostic, &sources),
    };
    let ceiling = Ceiling::of(&capacity);
    // The same room is the process's memory limit, so a request that grows
    // past it after admission is stopped (`nvs_server::admit`'s module doc).
    ceiling.arm();
    // Held beside the accept loop's copy because a service manager's drain
    // reports this same count: the valve is where a request is admitted, so
    // asking it is reading the number rather than keeping a second one
    // (`crate::reload`).
    let admission = Arc::new(Admission::new(&ceiling));
    // `rule:config/the-config-is-an-immutable-snapshot`'s tree, in the holder a
    // reload publishes into. The accept loop takes its clone out of this at the
    // start of every request, so a tree a reload published is
    // serving from the next request rather than from the next start; a request
    // already running keeps the one it took. It crosses to the loop rather than
    // through [`Isolate`] because `nvs-host` names no configuration crate at
    // all, and this is the argument every connection — and so every request —
    // is already served under. `rule:http-server/cors-is-closed-until-origins-are-named`:
    // closed until `[http.cors] origins` names somebody, which is what a tree
    // that wrote no `[http.cors]` resolves to — `nvs_server::cors` owns what
    // closed means and where the refusal is taken.
    let current = Arc::new(nvs_config::Current::of(published));
    let serving = Serving::live(
        Arc::clone(&admission),
        Arc::new(Secure::of(snapshot.config.http.as_ref())),
        Arc::new(trusted),
        Arc::new(Cors::of(snapshot.config.http.as_ref())),
        Arc::clone(&current),
    )
    .bounded_by(bounds)
    // Each core accepts only while it holds at most its share of the load
    // (`nvs_server::share`), so a burst spreads over every core.
    .sharing(workers);
    // What the boot's last lines say is being served: the file as it was typed,
    // or the size of the table where none was.
    let answering_with = path.map_or_else(
        || match mounts.len() {
            1 => format!("{}", mounts[0].entry.display()),
            several => format!("{several} mounted entries"),
        },
        |path| path.display().to_string(),
    );

    // `rule:http-server/a-path-is-never-derived-from-a-url`, kept before the
    // socket exists: **every** path this server can execute
    // is compiled now, so its diagnostics are in the log before any request and
    // the loop below knows which mounts are served. It costs one compile per mounted entry at boot rather than one
    // per entry per request. The front end renders its own diagnostics
    // (`script`'s module doc), so the message here is the summary. An edit
    // after boot is `rule:config/an-edit-reaches-the-next-request-without-a-restart`'s
    // and the same module doc's: the background check started below compiles
    // it under this compiler's `[opcache]` block and swaps it in.
    //
    // An `Arc` rather than an `Rc` because one cache serves the fleet: the unit
    // it publishes is `Send` and `Sync` (`nvs_codegen::Unit`), so the compile
    // paid for here is the only one any core makes, and a per-core cache would
    // have made the count above one per core. Built once, before anything is
    // bound, and handed to every accept loop by clone.
    let compiler = debugger
        .map_or_else(
            || Compiler::new(&snapshot.config),
            |debugger| Compiler::debugging(&snapshot.config, debugger.clone()),
        )
        .counting(nvs_config::debug::counts_served(&snapshot.config))
        .into_shared();
    // A program whose manifest's reads are unchanged starts with no file parsed, checked or
    // lowered (`crate::whole`). Its manifest names each configuration file this boot read.
    compiler.reading_manifests(
        crate::whole::Config {
            origins: &origins,
            sources: &sources,
        }
        .files(),
    );
    // And published once for the process, here rather than on each core: a core
    // `nvs_host` starts for a `spawn script` placed `on: "worker"` is not one of
    // this fleet's and has no accept loop's stack to borrow a resolver from, so
    // it reads this handle as it starts
    // (`nvs_runtime::script`'s *Reaching a core that starts later*). One
    // publish rather than one per core, because a guard restored out of order
    // across threads would leave the slot holding whichever core finished last.
    let _published = nvs_runtime::script::publish(nvs_runtime::script::SharedResolver::new(
        Arc::clone(&compiler),
    ));
    // A mount that does not compile is kept, and its requests answer `500`
    // until an edit compiles, as after an edit to a running server. Its line
    // is what `nvs service status` lists. A mount whose origin the check
    // refuses still fails the start, and so does a table where nothing compiled.
    let mut failing = std::collections::BTreeSet::new();
    let mut compiled = 0_usize;
    let mut routes = Vec::with_capacity(mounts.len());
    // Each compiled entry's `program loaded` record, written once the log is
    // the server's.
    let mut loaded = Vec::with_capacity(mounts.len());
    for mounted in &mounts {
        match compiled_under(&compiler, mounted) {
            Ok(table) => {
                compiled += 1;
                routes.push(Some(table));
                let entry = Path::new(&*mounted.entry.to_string_lossy()).to_path_buf();
                loaded.extend(
                    compiler
                        .loaded(&entry)
                        .map(|found| (found, compiler.whole_at(&entry))),
                );
            }
            Err(Unserved::Uncompiled(message)) => {
                routes.push(None);
                say(
                    LogSource::Compile,
                    &format!(
                        "error: the mount at `{}` serves `{}`, {NOT_COMPILED_AT_START}, and its \
                     requests answer 500 until it compiles: {message}",
                        mounted.prefix,
                        mounted.entry.display()
                    ),
                );
                failing.insert(mounted.entry.clone());
            }
            Err(Unserved::Unreached(refusal)) => {
                say(LogSource::Start, &format!("error: {refusal}"));
                return ExitCode::FAILURE;
            }
        }
    }
    if compiled == 0 {
        say(
            LogSource::Compile,
            "error: no mount compiled, so there is nothing to serve",
        );
        return ExitCode::FAILURE;
    }
    // `rule:packaging/the-first-party-components-are-built-in`: every built-in component a
    // compiled mount calls is loaded now, before any socket is bound, so no request pays the
    // compile. Each line comes before the `listening on` lines. A file compiled after start still
    // loads its components on its first call.
    let called: std::collections::BTreeSet<String> = mounts
        .iter()
        .filter_map(|mounted| compiler.standing_unit(&mounted.entry))
        .flat_map(|unit| unit.extension_classes().to_vec())
        .collect();
    for loaded in
        crate::extensions::load_built_in(called.iter().map(String::as_str), &snapshot.config)
    {
        match loaded {
            Ok(name) => println!("loaded the built-in component `{name}`"),
            Err(reason) => say(
                LogSource::Start,
                &format!(
                    "warning: a built-in component did not load, and its first call throws: {reason}"
                ),
            ),
        }
    }
    // `rule:routing/a-link-reaches-another-module`: once every row has
    // compiled, each row that links to another module gets the table of where
    // each link goes. A tie a link needs fails the start, as an unreached
    // origin does. A link no row serves is logged, and throws when it runs.
    for unlinked in link_rows(&mut mounts, &routes) {
        if unlinked.tie {
            say(LogSource::Start, &format!("error: {}", unlinked.sentence));
            return ExitCode::FAILURE;
        }
        say(LogSource::Start, &format!("warning: {}", unlinked.sentence));
    }
    // The rows every core answers from, on the same thread as the check below
    // (`mounts`'s module doc). A tree that writes `[[server.mount]]` has them
    // expanded again as its directories change. A named file over a tree that
    // writes none is one row. Either way a reload that moves `[server] root`,
    // `[[server.mount]]` or `[[app]] origin` builds the rows again.
    let shared = Arc::new(mounts::Mounts::new(mounts.clone()));
    let mut rescan = mounts::Rescan::new(
        Arc::clone(&snapshot),
        sources,
        path.map(Path::to_path_buf),
        Arc::clone(&current),
        Arc::clone(&shared),
        written,
        stamping.stamps(),
        failing,
    );
    let rescan: crate::script::Also = Box::new(move |compiler: &Compiler| rescan.pass(compiler));
    let mounts = shared;
    // From here an edit reaches the server through this thread and no request:
    // a request resolves a path to the unit its pointer names, and this check
    // is what moves the pointer (`crate::script::watch`). Held for the run. A
    // server started in development mode also watches the files its programs
    // read, so a save starts the check at once; production keeps the timed pass
    // alone, as `settle` and `incremental` follow the start mode too.
    let _watching = if started_in == nvs_config::mode::DEVELOPMENT {
        crate::script::watch_with_events(&compiler, Some(rescan))
    } else {
        crate::script::watch(&compiler, Some(rescan))
    };

    // A server that records checks its spool now and writes what is wrong with it to the log, the
    // one place a service's operator reads. The first request would only print it to standard
    // error, which a service loses.
    let recording = nvs_config::Request::new(Arc::clone(&snapshot)).debug_store();
    if recording && let Err(unusable) = nvs_runtime::spool::prepare() {
        unrecorded(&snapshot, unusable);
    }

    // `rule:testing/nvs-debug-is-the-service-and-a-development-server-starts-it`: a development
    // server that records starts the debug service, and dropping the handle stops it. A server
    // with `[debug.remote]` starts it in every mode, for the remote listener, and writes the line
    // that pins its certificate to the log first
    // (`rule:testing/a-server-is-reached-by-listed-keys-only`). Started before any socket is
    // bound, so the child inherits no listener. A development child is told the address it may
    // replay to once they are, and a production one never is.
    let developing = started_in == nvs_config::mode::DEVELOPMENT;
    let remote = remote_debug(&snapshot);
    mail_limits(&snapshot);
    let mut debug = ((developing && recording) || remote)
        .then(|| crate::debug::Child::start(config))
        .flatten();

    // Every address the set named, bound before any worker exists. A bind
    // taken by the core that reached the entry would report one wrong address
    // once per core, and would leave the process listening on whichever
    // entries it got to first.
    let bound = match passed.and_then(|passed| bind_adopting(&wanted, socket_mode, passed)) {
        Ok(bound) => bound,
        Err(refusal) => {
            say(LogSource::Start, &format!("error: {refusal}"));
            return ExitCode::FAILURE;
        }
    };
    if let (true, Some(debug), Some(addr)) = (
        developing,
        debug.as_mut(),
        bound.iter().find_map(Socket::replay_target),
    ) {
        debug.target(addr);
    }
    // What stops this process, armed before anything is serving: from here a
    // `SIGTERM`, a Ctrl-C or a console closing is
    // `rule:concurrency/a-drain-closes-a-connection-cleanly`'s drain rather
    // than a kill, and every accept loop below reads the same bit. A start that
    // could not arm it is refused, because a server nothing can stop gracefully
    // is one an operator has to end mid-request (`crate::stop`).
    if let Err(error) = crate::stop::on_termination() {
        say(LogSource::Start, &format!("error: {error}"));
        return ExitCode::FAILURE;
    }
    // Whatever started this process, taken from the environment it was started
    // in and kept as the process's: the boot reports `READY=1` below, the
    // reload its pair, and the terminating signal's thread — which is handed
    // nothing — reports `STOPPING=1` through `Notify::process`
    // (`crate::service`). A process nothing supervises reports to nobody, which
    // is what an operator running this by hand has.
    let told = Notify::from_env();
    told.install();
    // `rule:config/an-entry-runs-on-a-server-event`: the one record of the
    // reloads and failures the ticker runs `reload` and `failed` entries on.
    // The reload writes into it, and so do the ticker's fires and the queue
    // workers.
    let events = Arc::new(nvs_server::Events::default());
    // The process a reload publishes through. The configuration check below
    // and a service manager's stop (`crate::dispatch`) reach the same process,
    // which takes it from where this installs it.
    let host = Arc::new(
        crate::reload::Process::new(
            Arc::clone(&current),
            root.stored(),
            Arc::clone(&compiler),
            Arc::clone(&admission),
            nvs_server::Draining::process(),
            told.clone(),
        )
        .draining_through(serving.generations())
        .serving_rows(Arc::clone(&mounts))
        .feeding(Arc::clone(&events))
        .holding_logs(),
    );
    // A swapped or refused program is one log record and one reload outcome,
    // whether the timed check or `nvs reload` found it.
    let reports = crate::reload::Reports::new(Arc::clone(&current), Arc::clone(&events));
    for (found, whole) in &loaded {
        reports.loaded(found, whole.as_ref());
    }
    drop(loaded);
    compiler.reporting(reports);
    crate::reload::install(Arc::clone(&host));
    // A saved configuration file reaches this process by itself —
    // `rule:config/the-config-is-an-immutable-snapshot`.
    crate::reload::check(&host);
    // `rule:observability/the-exporter-is-a-feature-and-core-metrics-is-not`'s
    // scrape endpoint, bound here rather than by the core that ends up serving
    // it, for [`bind_all`]'s own reason: an address the platform refuses is a
    // start that fails, not one core quietly missing a listener. A tree naming
    // no Prometheus exporter binds nothing at all, which is [`scrape_socket`]'s
    // `None` and the cheapest reading of `exporter = false`.
    let mut scrapes = match scrape_socket(&current.load().config) {
        Ok(socket) => socket,
        Err(refusal) => {
            say(LogSource::Start, &format!("error: {refusal}"));
            return ExitCode::FAILURE;
        }
    };
    if let Some(socket) = &scrapes {
        println!("scrapes answered on {}", socket.named());
    }
    // The other exporter, resolved here for the same reason and with the same
    // shape of refusal: an endpoint this build cannot dial, or one it cannot
    // read, is a start that fails rather than a collector that quietly never
    // fills. A tree naming no `otlp` exporter resolves nothing at all.
    let collector = match trace_collector(&current.load().config) {
        Ok(collector) => collector,
        Err(refusal) => {
            say(LogSource::Start, &format!("error: {refusal}"));
            return ExitCode::FAILURE;
        }
    };
    // And the same key on the other block. `[metrics]` is the one that has both
    // halves: a tree writing `prometheus` bound a socket above and a tree
    // writing `otlp` dials a collector here, which is a second endpoint and
    // never a second scheduler
    // (`rule:observability/an-exporter-brings-no-second-scheduler-and-no-second-client`).
    let registry_collector = match metrics_collector(&current.load().config) {
        Ok(collector) => collector,
        Err(refusal) => {
            say(LogSource::Start, &format!("error: {refusal}"));
            return ExitCode::FAILURE;
        }
    };
    // A build without the feature reaches here with nothing, exactly as the
    // scrape socket does: both resolutions refused the tree that would have
    // named a collector.
    #[cfg(not(feature = "exporter"))]
    let _ = (collector, registry_collector);
    #[cfg(feature = "exporter")]
    let mut traces = match collector
        .as_deref()
        .map(|written| nvs_server::Endpoint::of(written, nvs_server::Signal::Traces))
        .transpose()
    {
        Ok(endpoint) => endpoint,
        Err(refusal) => {
            say(LogSource::Start, &format!("error: {refusal}"));
            return ExitCode::FAILURE;
        }
    };
    #[cfg(feature = "exporter")]
    if let Some(endpoint) = &traces {
        println!("traces pushed to {endpoint}");
    }
    #[cfg(feature = "exporter")]
    let mut series = match registry_collector
        .as_deref()
        .map(|written| nvs_server::Endpoint::of(written, nvs_server::Signal::Metrics))
        .transpose()
    {
        Ok(endpoint) => endpoint,
        Err(refusal) => {
            say(LogSource::Start, &format!("error: {refusal}"));
            return ExitCode::FAILURE;
        }
    };
    #[cfg(feature = "exporter")]
    if let Some(endpoint) = &series {
        println!("series pushed to {endpoint}");
    }
    // The way `nvs reload` reaches this process, opened before `READY=1` so a
    // reload sent once the start returns finds it, and removed when this frame
    // ends, after the drain (`crate::reload_endpoint`).
    let _reachable = crate::reload_endpoint::open(&host);
    // What the ready lines name, read before the boot hands the sockets to the
    // cores. The lines are printed once every core is counted, below.
    let named: Vec<String> = bound.iter().map(Socket::named).collect();

    // The fan-out itself: one worker per core, each taking its own handle on
    // every socket bound above, so a connection is accepted by whichever core
    // reaches it first rather than by one core that hands it on.
    let mut rows = match handles_for(&bound, workers) {
        Ok(rows) => rows,
        Err(error) => {
            say(
                LogSource::Start,
                &format!("error: could not give every worker its own listener handle: {error}"),
            );
            return ExitCode::FAILURE;
        }
    };
    // `rule:core-classes/queue-storage-is-a-table`'s storage, asked once and before any core arms
    // a worker or accepts, so a queue behind its schema stops the boot with nothing serving.
    if let Err(refused) = queue_at_boot(&current.load().config) {
        return refused;
    }
    // The workers' sockets now: this thread accepts on nothing and keeps no
    // descriptor it does not use.
    drop(bound);
    // The memory tier before any core that shares it exists, which is what
    // `rule:concurrency/the-memory-tier-is-one-store-per-process` says about
    // when the map is created. Both fan-outs below are past this line, so
    // neither the pinned workers nor the single-threaded fallback is the one that
    // builds it.
    nvs_stdlib::arm_memory_tier();
    // Said once as the fleet starts, on the platforms that have something to
    // say: `nvs_host::cpuclock`'s docs own which those are, and why none of
    // them gets a wall-clock ceiling wearing the CPU one's name instead.
    if let Some(note) = nvs_host::cpuclock::no_ceiling_note() {
        say(LogSource::Start, note);
    }
    let cpus = nvs_host::cpus();
    // Each core writes its own debug spool files, so the cores split `[debug] spool_max`.
    nvs_runtime::spool::set_writers(if cpus.is_empty() { 1 } else { workers });
    // An `idle 1` line waits for every serving core to register before it moves the clock.
    nvs_host::worker::expect_serving_cores(if cpus.is_empty() { 1 } else { rows.len() });
    // The server's own lines printed so far waited for this, and go to the spool from here on.
    crate::server_log::opened(&nvs_config::Request::new(Arc::clone(&snapshot)));
    if cpus.is_empty() {
        // A host that enumerates no CPU offers no `CpuId` to pin to, and that
        // is the one shape this fan-out cannot take. Every listener is then
        // accepted on by this thread, which is a server — rather than a start
        // that failed over a number the platform would not answer.
        say(
            LogSource::Start,
            "note: this host enumerates no CPU, so `[server] workers` cannot be honoured and this \
             thread accepts on every listener alone",
        );
        let mut sched = nvs_host::Scheduler::new();
        // This thread is the one core, so it publishes what it holds for
        // admission to read, as every core `nvs_host::Worker::spawn` starts does.
        let _gauge = nvs_runtime::budget::CoreGauge::claim();
        let core = Core {
            listeners: rows.swap_remove(0),
            scrapes: scrapes.take(),
            #[cfg(feature = "exporter")]
            traces: traces.take(),
            #[cfg(feature = "exporter")]
            series: series.take(),
            compiler,
            mounts,
            snapshot,
            current,
            events,
            waits,
            serving,
            ticks: true,
            index: 0,
            admission: Arc::clone(&admission),
            cores: 1,
            // Unpinned, and a `CpuId` is only ever handed out by `cpus()`, so
            // there is no core to report a stall against and nothing to watch.
            watched: None,
        };
        // Nothing is watched here, so there is no stall detector to gate the
        // manager's ping on and it says only that the process is up — which is
        // all a host with no core to name a stall against can honestly say.
        // Withholding it instead would have the manager stop a server that is
        // serving (`crate::service::Heartbeat`).
        let _ping = crate::service::Heartbeat::start(&told, || true);
        // This thread is the one core and runs it from here on, so it is
        // ready now: the core meters itself before it accepts anything.
        listening(&named, &answering_with, &told);
        return if serve_on_worker(&mut sched, core) {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    // One watchdog for the process rather than one per core, as
    // `rule:http-server/a-wedged-core-is-detected-by-its-deadline` states it. Held
    // in this frame so that it outlives every worker and its thread is joined
    // where the fleet is joined, rather than by whichever core happened to end
    // last; its own thread starts with the first registration a core makes.
    let watchdog = Arc::new(nvs_host::Watchdog::reporting_after(margin));
    // One slice clock for the process, beside the watchdog and before any core
    // registers, so every core takes a seat in it: a request that holds its
    // core for a slice is asked to give it back (`nvs_host::slice`). Held in
    // this frame for the same reason as the watchdog, and its thread sleeps
    // while no core is running a task.
    let slices = nvs_host::SliceClock::start();
    watchdog.slice_with(&slices);
    // `rule:http-server/a-wedged-core-is-shed-never-killed`: a core this
    // watchdog reports takes no new work, and its share of `max_in_flight`
    // stays unused until it turns again (`nvs_server::admit`'s module doc).
    admission.subscribe(watchdog.shed());
    // What answers the `WatchdogSec=` line `nvs service unit` renders, gated on
    // that same detector so the ping is evidence the fleet is turning rather
    // than evidence this thread is. Held in this frame like the watchdog it
    // reads: dropping it past the join stops the pings where the last core
    // stopped, and a process that is already reporting `STOPPING=1` owes its
    // manager no further beat (`crate::service::Heartbeat`).
    let _ping = {
        let watchdog = Arc::clone(&watchdog);
        crate::service::Heartbeat::start(&told, move || watchdog.turning())
    };
    let mut running = Vec::with_capacity(rows.len());
    for (index, listeners) in rows.into_iter().enumerate() {
        // A count above this machine's parallelism is started rather than
        // clamped, so two workers can share a CPU: honouring the number the
        // operator wrote is what the key means, and the cores cycle.
        let cpu = cpus[index % cpus.len()];
        let core = Core {
            listeners,
            compiler: Arc::clone(&compiler),
            mounts: mounts.clone(),
            snapshot: Arc::clone(&snapshot),
            current: Arc::clone(&current),
            events: Arc::clone(&events),
            waits,
            serving: serving.clone(),
            // One listener and so one core answering scrapes, on the same
            // worker the ticker went to. Every core's series still reach it —
            // `nvs_server::metrics::every_core` is what a scrape gathers
            // through, and the listener's core is not the only one it reads.
            scrapes: if index == 0 { scrapes.take() } else { None },
            // One queue and so one pusher, on the same worker the ticker and
            // the scrape listener went to: what it drains is every core's
            // spans, because the queue is the process's and not this core's.
            #[cfg(feature = "exporter")]
            traces: if index == 0 { traces.take() } else { None },
            // And one registry push, for the scrape listener's reason rather
            // than the queue's: it gathers every core through
            // `nvs_server::metrics::every_core`, so a second core pushing would
            // be a second copy of the same numbers arriving twice.
            #[cfg(feature = "exporter")]
            series: if index == 0 { series.take() } else { None },
            // One roster and so one ticker, on the first worker: a schedule
            // armed per core would fire every entry once per core.
            ticks: index == 0,
            index,
            admission: Arc::clone(&admission),
            cores: workers,
            watched: Some((cpu, Arc::clone(&watchdog))),
        };
        match nvs_host::Worker::spawn(cpu, move |sched| serve_on_worker(sched, core)) {
            Ok(worker) => running.push(worker),
            Err(error) => {
                say(
                    LogSource::Start,
                    &format!(
                        "error: could not start a worker on CPU {}: {error}",
                        cpu.raw()
                    ),
                );
                return ExitCode::FAILURE;
            }
        }
    }
    // Ready once every core has taken its seat, which it takes after it made
    // its meter and before it spawned a task. So the first scrape of a ready
    // server counts every core's tasks. A core that ended before its seat ends
    // the wait, and its answer is read with the others below.
    while !serving.wait_seated(running.len(), SEAT_WAIT)
        && !running.iter().any(nvs_host::Worker::finished)
    {}
    listening(&named, &answering_with, &told);
    // Every worker's own answer, and this process's is all of them: a core that
    // stopped on its listener is a failed run however its neighbours ended.
    // Another thread waits for them, so this one, which compiled the program at
    // boot, gives back its heap's pages when the long idle frees that program
    // (`nvs_host::quiet::collect_until`).
    let ended = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let joining = {
        let ended = Arc::clone(&ended);
        std::thread::Builder::new()
            .name("nvs-join".to_owned())
            .spawn(move || {
                let mut served = true;
                for worker in running {
                    match worker.join() {
                        Ok(ended) => served &= ended,
                        Err(_) => {
                            say(LogSource::Start, "error: a worker thread ended in a panic");
                            served = false;
                        }
                    }
                }
                nvs_host::quiet::end_collect(&ended);
                served
            })
    };
    let served = match joining {
        Ok(joining) => {
            nvs_host::quiet::collect_until(&ended);
            joining.join().unwrap_or(false)
        }
        Err(error) => {
            say(
                LogSource::Start,
                &format!("error: could not start the thread that waits for the workers: {error}"),
            );
            false
        }
    };
    if served {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// What one worker is handed, and the whole of it: everything a core holds of
/// its own is built from this on the worker's own thread rather than moved onto
/// it, because the table, the handler and the scheduler's tasks are all `!Send`
/// by construction ([`nvs_host::Worker`]).
struct Core {
    /// This core's own handle on every socket the boot bound, one per
    /// `[server] listen` entry.
    listeners: Vec<Socket>,
    /// `[metrics] listen`, on exactly one worker: a scrape gathers every core's
    /// series through `nvs_server::metrics::every_core`, so a second listener
    /// would be a second address answering the same numbers.
    ///
    /// The socket itself and not a handle on it, because there is nothing to
    /// share it with. `None` on every other core, and on every core of a
    /// process whose `[metrics]` names no Prometheus exporter.
    scrapes: Option<Socket>,
    /// `[trace] endpoint`, on exactly one worker: the span queue is
    /// process-wide, so a second core's drain would be a second connection
    /// sending the same spans in an order neither could state.
    ///
    /// `None` on every other core, and on every core of a process whose
    /// `[trace]` names no collector. Behind the feature because the resolved
    /// endpoint is — the crate doc of `nvs_server` § *The `exporter` feature*
    /// is that split.
    #[cfg(feature = "exporter")]
    traces: Option<nvs_server::Endpoint>,
    /// `[metrics] endpoint`, on exactly one worker and for the reason
    /// [`Core::scrapes`] is: the registry a push carries is every core's,
    /// gathered through `nvs_server::metrics::every_core`, so a second core's
    /// push would be a second copy of the same numbers landing at the same
    /// collector.
    ///
    /// `None` on every other core, and on every core of a process whose
    /// `[metrics]` names no `otlp` exporter — including one that names
    /// `prometheus`, which binds [`Core::scrapes`] instead.
    #[cfg(feature = "exporter")]
    series: Option<nvs_server::Endpoint>,
    /// The fleet's one compiled-unit cache, so a source compiles once for the
    /// process rather than once per core.
    compiler: Arc<Compiler>,
    /// The mount table's rows, which every core turns into its own [`nvs_server::mount::Table`], and turns
    /// again each time they are replaced (`mounts::Local`).
    mounts: Arc<mounts::Mounts>,
    /// The tree this process booted on, read by every core and written by none.
    snapshot: Arc<nvs_config::Snapshot>,
    /// `rule:config/the-config-is-an-immutable-snapshot`'s holder, which is where
    /// the ticker on this core reads a fire's configuration out of: [`Scheduled`]
    /// takes its clone at each fire exactly as the accept loop takes one at each
    /// request. Beside the boot snapshot above rather than instead of it — what
    /// this core *builds* is `Boot`-class and is the tree this process started
    /// on, and what a fire *runs under* is whatever a reload has published since.
    current: Arc<nvs_config::Current>,
    /// The process's one record of reloads and failures, which the ticker on
    /// this core reads and the queue workers on it write.
    events: Arc<nvs_server::Events>,
    /// The `[server]` waits for the boot's snapshot. A connection accepted under a
    /// snapshot published later takes that snapshot's own waits
    /// (`nvs_server::serve_connection`), and the exporters keep these.
    waits: nvs_config::server::Waits,
    /// The valve, the header set and the proxy list — one of each for the
    /// process, shared by clone rather than one per core.
    serving: Serving,
    /// Whether this worker arms `rule:config/a-scheduled-run-is-a-root-isolate`'s
    /// roster and ticks it. True on exactly one of them: a schedule armed per
    /// core would fire every entry once per core.
    ///
    /// A flag rather than the roster itself, because an `Armed` holds an `Rc`
    /// and so is one of the things a worker builds rather than is handed.
    ticks: bool,
    /// This core's index among the cores that serve, which picks its part of `[queue] workers`.
    index: usize,
    /// The process's one valve, which says how many idle task stacks this core
    /// keeps ([`Admission::idle_stacks_per_core`]).
    admission: Arc<Admission>,
    /// How many cores serve, which is what the idle stacks are shared by.
    cores: usize,
    /// This core's place in `rule:http-server/a-wedged-core-is-detected-by-its-deadline`'s
    /// watched set: the CPU it is pinned to, and the process's one watchdog,
    /// which it registers with itself once it holds a reactor to read a
    /// deadline off. `None` on the host that enumerates no CPU, where nothing
    /// is pinned and so a stall has no core to be named against.
    watched: Option<(nvs_host::CpuId, Arc<nvs_host::Watchdog>)>,
}

/// Makes the calling thread's channel wait state: std keeps 48 bytes per thread, made at the
/// thread's first receive that blocks. A core's first compile that waits for its code generation
/// lanes makes it otherwise, and the resting live heap after that compile is then 48 bytes above
/// the one before it (`rule:programs/memory-comes-back-to-its-baseline`).
///
/// A receive with a sender alive and nothing sent blocks until its timeout, so it makes the
/// state. **Cost:** one wait of [`CHANNEL_WAIT`] at each serving core's start, on every core at
/// once, and 48 bytes per core, also on one that never compiles.
fn make_channel_wait_state() {
    let (_sender, receiver) = crossbeam_channel::unbounded::<()>();
    let _ = receiver.recv_timeout(CHANNEL_WAIT);
}

/// How long [`make_channel_wait_state`]'s receive waits. Long enough that the receive reaches
/// its wait before the deadline passes.
const CHANNEL_WAIT: std::time::Duration = std::time::Duration::from_millis(1);

/// How long the boot waits for a core's seat before it checks again whether a
/// core ended. A seat wakes the wait at once, so this bounds only the check.
const SEAT_WAIT: std::time::Duration = std::time::Duration::from_millis(50);

/// One core's whole server: its own mount table over the fleet's compiler, one
/// accept loop per listener, the reactor those loops park on, and the schedule
/// ticker if this is the worker the roster went to.
///
/// Answers whether this core ended cleanly, which is what the boot's exit code
/// is made of — a core that stopped on its own listener is a failed run
/// whatever its neighbours did.
fn serve_on_worker(sched: &mut nvs_host::Scheduler, core: Core) -> bool {
    let Core {
        listeners,
        scrapes,
        #[cfg(feature = "exporter")]
        traces,
        #[cfg(feature = "exporter")]
        series,
        compiler,
        mounts,
        snapshot,
        current,
        events,
        waits,
        serving,
        ticks,
        index,
        admission,
        cores,
        watched,
    } = core;
    // `rule:concurrency/a-task-stack-is-reserved-wide-and-pooled`: this core
    // keeps at most its share of the idle stacks. The number is read each time
    // a stack comes back, so a reload that moves it reaches the pool too.
    sched.bound_pool_by(move || admission.idle_stacks_per_core(cores));
    // This core's meter, made before it spawns a task or takes its seat, so a
    // scrape counts each of its tasks from its spawn, and the boot says it is
    // ready only once every core has one. The accept loop meters again where a
    // reload moved `[metrics]`, and adopts the meter made here.
    nvs_runtime::metrics::meter_this_core(&current.load().config);
    let stopped = Rc::new(Cell::new(false));
    // This core's own table over the mount set, which is the same set on every
    // core: what is per-core is the structure, because an `Rc` graph belongs to
    // the thread that reads it. It is rebuilt when the set is replaced. Each
    // row's slot is filled here from the boot compile, before anything accepts.
    let tables = Rc::new({
        let (generation, published) = current.published_at();
        mounts::Local::new(mounts, Arc::clone(&compiler), generation, &published)
    });
    // The read scratch every connection on this core reads into is made now, so
    // the first request on this core does not make it.
    nvs_server::io::make_core_scratch();

    // Every request goes through `rule:http-server/a-request-resolves-in-five-steps`, and what they chose is either
    // a file to send — `nvs_server::statics`, the same policy a configured
    // deployment serves under — or a file to run as `rule:security/isolate-shares-nothing`'s isolate, the same
    // type `spawn script` runs and deliberately not a second isolation path
    // (`rule:http-server/two-deployments-and-nothing-a-proxy-owns`'s crate doc). With one mount at `/` and `dispatch = "entry"`
    // that is step 5 every time and the resolve is a cache hit on the unit
    // compiled above, so what it costs per request is one `Program` over shared
    // code.
    // The one state the probe reports, and what ends this worker: the accept
    // loop below reads it on every pass, so a stop asked for on any thread of
    // this process stops every core.
    //
    // The *process's* bit, because this command is the process: a terminating
    // signal writes it (`crate::stop`), an application reads the same one
    // through `Core\Server::isDraining()`, which has no handle to have been
    // given (`nvs_runtime::drain`), and the health probe answers `503` off it.
    // The core makes room in its wake list now, for the scratch's reason above.
    let draining = nvs_server::Draining::process();
    draining.bit().reserve(nvs_host::scheduler::TASK_CAPACITY);
    // The reactor is what a parked coroutine is woken by, and every connection
    // parks. It is installed ahead of the handler rather than beside the accept
    // loops that park on it because this is the line a `DeadlineView` comes
    // from, and the registration made from one is what the handler publishes a
    // request through. Nothing has started by here: every task below is spawned
    // onto a scheduler that first turns at `run_until_idle`, so the order in
    // this function decides what is in scope and never what is running.
    let reactor = match nvs_host::Reactor::new() {
        Ok(reactor) => reactor,
        Err(error) => {
            say(
                LogSource::Start,
                &format!("error: could not start the reactor: {error}"),
            );
            return false;
        }
    };
    let installed = nvs_host::reactor::install(reactor);
    // The host a compiled call into an extension reaches on this core. It is
    // installed even while no extension is loaded, because a reload may load
    // the first one, and a program that calls none never reaches it.
    // `crate::extensions` owns where each request's instances are kept.
    let calling = nvs_runtime::extension::install(Rc::new(crate::extensions::Served));
    // `rule:http-server/a-wedged-core-is-detected-by-its-deadline`'s registration,
    // made here because this is the line that produces the `DeadlineView` and
    // this is the thread whose turning it describes. On that half the watchdog
    // reads the view and this core writes nothing further for it, on any path:
    // what it watches is the deadline table every accept loop below already
    // keeps.
    //
    // An `Rc` because it is also the module's other half — the publisher a
    // served request is charged against `rule:errors/on-limit`'s CPU ceiling
    // through — and the handler hands a clone of it to every isolate it builds.
    // The clock those publications are charged from is taken inside `register`,
    // on this thread, which is the thread every one of them runs on.
    //
    // The handle deregisters on drop, so the watched set is the cores that are
    // running rather than the cores that were started — a finished core's
    // frozen deadline would otherwise read as a wedged one forever.
    let watched = watched
        .zip(nvs_host::reactor::with_current(|reactor| {
            reactor.deadline_view()
        }))
        .map(|((cpu, watchdog), view)| Rc::new(watchdog.register(cpu, view)));
    let handler = Rc::new({
        let compiler = Arc::clone(&compiler);
        let tables = Rc::clone(&tables);
        let draining = draining.clone();
        let watched = watched.clone();
        // No rate is read out of the tree here: `[trace] sample` reloads
        // (`rule:config/reloadability-is-its-own-field`), so a fraction resolved
        // while this Rust closure was being built would be the one an operator can no
        // longer change. What a request draws against is read below, per request,
        // off the core's record the door hands in, exactly as [`Scheduled`] reads
        // a fire's tree per fire.
        move |request: Request<Incoming>, origin: Origin, record: &nvs_server::Record| {
            // A verb `Core\Http\Method` does not carry names no application on
            // this server rather than none at this path:
            // `Reply::not_implemented` owns why that is a `501` and not the
            // route table's `405`. Asked of `nvs_stdlib::request`, which is the
            // roster's one home — the door does not keep a list. It is answered
            // once the mount is chosen, which is by path alone, because a
            // program that calls `Core\Router::dispatch` answers it itself.
            let unknown_verb = !nvs_stdlib::request::is_known_verb(request.method().as_str());
            // A host no mount may be matched against is refused ahead of every
            // mount and of the probe
            // (`rule:http-server/host-matching-is-on-the-host-part-only`).
            if nvs_server::mount::host_is_refused(&request) {
                return Reply::bad_host();
            }
            // The host's snapshot of the core's record, read for everything
            // below that the handler reads from it: the table's switches, the
            // trace sample and the CSRF key. A reload reaches the next request,
            // because the door replaces the record before it calls this.
            let standing = record.host();
            let table = tables.table(record.generation(), record.published());
            // The socket peer decides the development rebinding guard, whatever
            // a forwarded header says the client is: a request from this
            // machine names this machine in its `Host`
            // (`nvs_server::Table::local_hosts_only`).
            // The disk this request's lookup and its static file share, so a
            // plain `GET` for a file looks it up, opens it and reads its first
            // chunk in one blocking job (`nvs_server::statics::Prefetch`).
            let disk = nvs_server::statics::Prefetch::new(request.method(), request.headers());
            let selected = match table.select(&request, origin.peer(), &disk) {
                // Step 0, ahead of every mount: the probe of
                // `rule:http-server/health-path-is-off-and-checks-nothing` says the process is
                // alive, which is a fact this loop holds and no program is asked
                // for. That is why it is answered here rather than by an entry —
                // an application that will not compile is exactly when the
                // question is being asked.
                Some(Resolved::Health) if unknown_verb => return Reply::not_implemented(),
                Some(Resolved::Health) => return Reply::health(&draining),
                // The development host guard, ahead of step 1: `421`, and the
                // access line names the host
                // (`rule:http-server/a-development-server-answers-the-hosts-it-knows`).
                Some(Resolved::Misdirected(host)) => return Reply::misdirected(host),
                Some(Resolved::Mounted(selected)) => selected,
                // Step 1's third arrow (`rule:http-server/a-request-resolves-in-five-steps`). There is no mount for it and so
                // nothing to run: not a program's `404` but the table's.
                None if unknown_verb => return Reply::not_implemented(),
                None => return Reply::not_found(),
            };
            // Step 2's remainder and the row it came off, both taken before
            // the branch below moves the rest of the selection. The remainder is
            // the path the application is written against; the row is borrowed,
            // so keeping it costs a word and is what `rule:routing/a-request-reads-its-mount` is answered
            // from further down.
            let mount = selected.mount;
            let stripped = selected.path;
            let file = match selected.what {
                What::Run(file) => file,
                What::Static(_) if unknown_verb => return Reply::not_implemented(),
                // Step 3 chose a file to *send*, and sending it is one policy
                // this command shares with every other deployment rather than a
                // development reading of one (`nvs_server::statics`). Nothing is
                // run for it: it is already an answer, and a method other than
                // `GET` or `HEAD` is that policy's `405`.
                What::Static(file) => {
                    return nvs_server::statics::serve(
                        &file,
                        request.method(),
                        request.headers(),
                        &disk,
                    );
                }
            };
            // The snapshot the program runs under: the one the `[[app]]` blocks
            // matching this file fold to, out of the publish of the record the
            // door answers under, so the door's answer and the program's
            // configuration come from one reload
            // (`rule:config/the-config-is-an-immutable-snapshot`). It is the file
            // that runs and not the row's `entry`, which under `dispatch = "path"`
            // is another file. A file whose blocks do not fold runs nothing: it
            // answers as a failing program does, because running it under the
            // host's snapshot instead would hand it grants its own blocks narrowed.
            //
            // The app folder is the mount's, not the file's: under
            // `dispatch = "path"` the file is anywhere below the mount's entry,
            // and the application is the same one.
            //
            // The row's own entry is read from this core's slot for the row,
            // with no lock (`mounts::Local::entry`). Any other file, and an
            // entry whose slot has nothing to run, takes the shared lookups.
            let entry = entry_for(&tables, &table, &compiler, mount, &file, record);
            let config = entry.config();
            // Both halves of what the selected unit is: the code to run, and
            // `rule:routing/matched-once-before-the-handler`'s table to match against before it does.
            // `crate::script::Compiled` owns why the cache holds the second
            // one at all.
            let routes: Option<&nvs_runtime::routes::Routes> =
                entry.unit.as_ref().ok().map(|unit| &**unit.routes());
            let program: Program = match &entry.unit {
                Ok(unit) => unit.program(),
                // Reachable because step 4 can name a file the boot compile
                // never saw: under `dispatch = "path"` a `.nvs` under the mount
                // root compiles on the request that first asks for it. It is a
                // failing program rather than a panic because a handler answers
                // with a reply and not with a `Result`: `rule:security/isolate-shares-nothing`'s failure is a
                // value, and the accept loop turns one into this request's
                // `500`. It matches against nothing: a table is a product of
                // the compile that did not happen.
                Err(message) => failing(message.clone()),
            };
            // `rule:routing/a-gate-answers-around-every-handler`'s refusal mode:
            // a unit that calls `Core\Router::dispatch` runs for a request this
            // door refuses, with the refusal on the carrier, no match and no
            // body, so that its gate answers. Every other unit gets the door's
            // empty answer, as before.
            let refusal_mode = routes.is_some_and(nvs_runtime::routes::Routes::dispatches);
            if unknown_verb && !refusal_mode {
                return Reply::not_implemented();
            }
            // The carrier, built here because this is the last point at which
            // the arrived request and step 2's remainder are both in hand, and
            // handed to the isolate rather than to this loop's own context —
            // `Isolate::answering` owns that direction, and [`carrier`] owns
            // what it reads. The names are `hyper`'s, so they are lower-cased —
            // a `HeaderName` is normalised on the way in and there is no
            // spelling left to preserve; `Core\Request::header` compares
            // case-insensitively regardless (RFC 9110 § 5.1).
            let mut inbound = carrier(
                request.method().as_str(),
                &stripped,
                request.uri().query().unwrap_or(""),
                || {
                    request
                        .headers()
                        .iter()
                        .map(|(name, value)| (name.as_str(), value.as_bytes()))
                },
                origin,
            );
            // `rule:observability/an-inbound-traceparent-is-continued`'s trace, off the header lines just pushed: continued
            // where the peer sent a `traceparent` this understands, and a new
            // root where it did not. `nvs_server::trace` owns why the door
            // reads it and why a bad header is never a refusal; every request
            // has an id either way, because `Ctx::new` drew one before this
            // carrier existed. The rate is `rule:observability/sampling-is-head-based`'s,
            // off the tree standing right now and not the one this core booted
            // on, and it decides only a trace this request roots.
            nvs_server::trace::take(
                &mut inbound,
                nvs_config::export::head_sample(&standing.config),
            );
            // `rule:routing/a-request-reads-its-mount`'s mount, which is the other half of what step 2 did:
            // the prefix taken off the path above, and the glob captures of the row
            // that took it. `nvs_server::mount::carry` owns why the door writes
            // them rather than the program deriving them — a program that could
            // derive its own prefix would be reading the deployment out of the
            // request target, which is the one thing a mounted application is
            // written not to do.
            nvs_server::mount::carry(mount, &mut inbound);
            // `rule:routing/matched-once-before-the-handler`'s match, here because this is the first point at
            // which the request and the unit that will answer it are both in
            // hand, and the last one before application code exists to have
            // run. `nvs_server::route` owns why the door takes it rather than
            // the program, and why nothing is written for a request the table
            // does not claim.
            // An unknown verb is matched against nothing: it is refused here.
            if unknown_verb {
                inbound.set_refusal(nvs_runtime::routes::Refusal::UnknownMethod);
            } else if let Some(routes) = routes {
                nvs_server::route::take(routes, &mut inbound);
                // An old path is answered here with its `308`, before the CSRF
                // check and before the body is read
                // (`rule:routing/a-moved-route-redirects`).
                if let Some(reply) = nvs_server::route::moved(routes, &inbound) {
                    return reply;
                }
            }
            // `rule:security/csrf-is-on-by-default`'s refusal, over the match
            // just taken and before the body is split: a request this server
            // will not run is one it allocates nothing for. Both of the door's
            // inputs are resolved from the tree standing right now rather than
            // the one this core booted on, so a rotated key is in force for the
            // next request; `nvs_server::route::csrf` owns which requests each
            // half of the check covers, and `nvs_stdlib::session` owns the
            // cookie name, because the default is the one that module writes.
            // The key and `upload_total` are read off the snapshot's resolved
            // cell, so each is decoded or parsed once per configuration.
            let key = standing.csrf_key();
            let upload_total = standing.upload_total();
            let cookie = nvs_stdlib::session::cookie_in(&standing.config, inbound.scheme());
            let verdict = nvs_server::route::csrf(&inbound, key, cookie);
            // An urlencoded write whose token rides in its body is checked by
            // the request's own task, which can pull the body; the door cannot.
            // Only that request copies the key.
            let program = match (verdict, key) {
                (nvs_server::route::Csrf::InBody, Some(key)) if inbound.refusal().is_none() => {
                    nvs_server::route::reading_the_form(
                        program,
                        key.to_vec(),
                        cookie.to_owned(),
                        refusal_mode,
                    )
                }
                _ => program,
            };
            if verdict == nvs_server::route::Csrf::Refused && inbound.refusal().is_none() {
                if !refusal_mode {
                    return Reply::forbidden();
                }
                inbound.set_refusal(nvs_runtime::routes::Refusal::Csrf);
            }
            // Split only here: everything above reads the request whole, and
            // the body is the one part of it that does not go where the rest
            // does.
            let (head, incoming) = request.into_parts();
            // And the body, which crosses as `nvs_runtime::RequestBody` and not
            // as bytes — `rule:http-server/request-body-and-upload-total-are-two-caps`, and that trait's own docs are the
            // argument. It is split rather than handed over: `hyper`'s
            // `Incoming` is polled with the *connection's* context and the
            // isolate is a peer task, so what the carrier gets is the pulling
            // half and what goes back with the reply is the half the connection
            // keeps (`nvs_server::body`). A declared length already over the
            // global `[limits] upload_total` is refused here, before a program
            // exists to be given it. A request already refused is given no body.
            let arrived = nvs_server::body::of(&head.headers, incoming, upload_total);
            // The carrier has its own copy of the head, so `hyper`'s is
            // freed here and the connection's read buffer is not held for the
            // rest of the request.
            drop(head);
            let supply = match arrived {
                _ if inbound.refusal().is_some() => None,
                Arrived::Absent => None,
                Arrived::TooLarge if refusal_mode => {
                    inbound.set_refusal(nvs_runtime::routes::Refusal::BodyTooLarge);
                    None
                }
                Arrived::TooLarge => return Reply::too_large(),
                Arrived::Streaming(supply, pull) => {
                    inbound.set_body(pull);
                    Some(supply)
                }
            };
            // `rule:routing/a-gate-answers-around-every-handler`'s limit: a
            // dispatching unit's request the door accepted is run again, in a
            // fresh isolate with no body, when a memory or CPU-time limit stops
            // its first run, so that its gate's `failed` answers. Nothing is
            // built until then: the closure shares the first carrier's head,
            // runs the unit and the folder the first run read, and finds the
            // mount again by its place in the table.
            let rerun = (refusal_mode && inbound.refusal().is_none()).then(|| {
                let shared = Rc::clone(inbound.head());
                let entry = Rc::clone(&entry);
                let at = mounts::row_of(table.mounts(), mount);
                let table = Rc::clone(&table);
                let trace = inbound.trace_context();
                let watched = watched.clone();
                nvs_server::Rerun::new(move || {
                    let program: Program = match &entry.unit {
                        Ok(unit) => unit.program(),
                        Err(message) => failing(message.clone()),
                    };
                    let mut inbound = rerun_carrier(shared, origin);
                    if let Some(trace) = trace {
                        inbound.set_trace_context(trace);
                    }
                    let mount = at.and_then(|at| table.mounts().get(at));
                    if let Some(mount) = mount {
                        nvs_server::mount::carry(mount, &mut inbound);
                    }
                    inbound.set_refusal(nvs_runtime::routes::Refusal::Limit);
                    let isolate = Isolate::new(program, Value::null(), Output::Capture)
                        .answering(inbound)
                        .in_folder(Arc::clone(&entry.folder));
                    let isolate = match mount {
                        Some(mount) => at_mount_origin(isolate, mount),
                        None => isolate,
                    };
                    match &watched {
                        Some(watched) => isolate.watched_by(Rc::clone(watched)),
                        None => isolate,
                    }
                })
            });
            // And the other half of the row step 1 chose: the origin this
            // mount resolved, which is what the program's absolute links are
            // built from. [`at_mount_origin`] owns why it goes onto the
            // isolate and not onto the carrier beside the prefix above.
            let isolate = at_mount_origin(
                Isolate::new(program, Value::null(), Output::Capture)
                    .answering(inbound)
                    .in_folder(Arc::clone(&entry.folder)),
                mount,
            );
            // `rule:http-server/a-wedged-core-is-detected-by-its-deadline`'s
            // other half, on the one type that can carry it to a context that
            // does not exist yet: what the request is charged through is its own
            // tree's safepoint handle and its own ceiling, and `Isolate::start`
            // is where both are first in hand. A core the boot could not name a
            // CPU for registers nothing and hands nothing over, which is the
            // same host on which nothing is pinned and a stall has no core to be
            // reported against.
            let isolate = match &watched {
                Some(watched) => isolate.watched_by(Rc::clone(watched)),
                None => isolate,
            };
            match rerun {
                Some(rerun) => Reply::Gated(isolate, supply, config, rerun),
                None => Reply::Run(isolate, supply, config),
            }
        }
    });

    // The loop runs *as a task*, which is not a formality: every connection it
    // accepts is a child of it (`rule:concurrency/a-child-belongs-to-the-calling-task`), and `serve_on_this_core` refuses
    // to run anywhere else. Its own context writes nothing — a connection's
    // bytes are its request's isolate's, captured and handed back as data
    // (`rule:tooling/echo-always-has-a-sink`) — so `OutputSink::Sink` is what it
    // holds rather than stdout.
    // `rule:config/a-scheduled-run-is-a-root-isolate`'s roster, armed on the one
    // worker that ticks it and armed here rather than at the boot, because an
    // `Armed` holds an `Rc` and cannot cross onto this thread. `nvs_server::arm`
    // is where the refusal for a `fleet` entry this host will not run lives, and
    // it is still named while an operator is reading the start. The ticker is
    // spawned on that worker even for a tree with no `[[schedule]]`, because a
    // reload may add the first entry (`rule:config/reloadability-is-its-own-field`).
    // An empty roster waits for the next reload or the drain with no deadline, so
    // it costs one parked task and no wake.
    //
    // `rule:config/a-fleet-entry-fires-at-most-once-under-a-lease`'s lease, and
    // this binary is the one place it can be opened: `nvs-server` names no
    // `nvs-stdlib`, so the store a fleet entry is held in is reachable from here
    // and nowhere else. A tree with no `scope = "fleet"` entry opens nothing —
    // the connection is per process, so it is paid for by the roster that
    // needs it and by nothing else — and a store that will not answer leaves
    // that rule's fallback holding: every fleet entry unarmed and named while an
    // operator is still reading the start. The ticker opens the lease again
    // when a reload moves `[cache.shared]`, and when a reload changes a roster
    // that needs one and has none.
    let lease = if ticks {
        fleet_lease_for(&snapshot.config)
    } else {
        None
    };
    // The `schedule` snapshot (`rule:testing/the-schedule-and-the-queues-are-snapshots`): each
    // arming writes it with the entries arm did not return and arm's note for each.
    let listed = Rc::new(std::cell::RefCell::new(
        crate::schedule_snapshot::Listed::default(),
    ));
    let listing = Rc::clone(&listed);
    let arm_roster = move |schedule: &[nvs_config::tree::Schedule],
                           lease: Option<&dyn nvs_server::Leases>| {
        let mut notes = Vec::new();
        let armed = nvs_server::arm(schedule, &ZonedDateTime::now(), lease, |note| {
            say(LogSource::Schedule, &format!("note: {note}"));
            notes.push(note.to_owned());
        });
        let names: Vec<String> = armed.iter().map(|entry| entry.name().to_owned()).collect();
        listing.borrow_mut().arm(schedule, &names, &notes);
        if !armed.is_empty() {
            announce!(
                "arming {} scheduled entr{}",
                armed.len(),
                if armed.len() == 1 { "y" } else { "ies" }
            );
        }
        armed
    };
    if ticks {
        let mut armed = arm_roster(&snapshot.config.schedule, lease.as_deref());
        // A second task on *this* scheduler and not a second scheduler: the
        // ticker sleeps out its interval on a core the accept loop is still
        // serving on, and each fire is a child task of it (`rule:concurrency/a-child-belongs-to-the-calling-task`).
        // `TaskRoot::Request` for the same reason the accept loop holds it — a
        // fault under a fire belongs to that run and must not retire the worker
        // the requests are being served by. Its own wake each `SCHEDULE_POLL` is
        // not work, so an idle core that ticks still rests (`spawn_polling`).
        let fires = Rc::new(Scheduled {
            current: Arc::clone(&current),
            listed,
        });
        let ticking = draining.clone();
        let drain_period = waits.drain;
        // The roster is armed from, and compared against, the snapshot it was
        // last armed from. A reload that changed neither `[[schedule]]` nor the
        // store a fleet entry's lease is taken in re-arms nothing.
        let mut armed_from = Arc::clone(&snapshot);
        let current = Arc::clone(&current);
        let events = Arc::clone(&events);
        sched.spawn_polling(Ctx::new(OutputSink::Sink), move |_ctx| {
            let mut held = lease.clone();
            let mut roster = || {
                let now = current.load();
                if Arc::ptr_eq(&now, &armed_from) {
                    return None;
                }
                let listed = now.config.schedule != armed_from.config.schedule;
                let moved = shared_store(&now.config) != shared_store(&armed_from.config);
                armed_from = now;
                let fleet = has_fleet_entry(&armed_from.config);
                if !listed && !(moved && fleet) {
                    return None;
                }
                // Opened on this core, as at the start. The ticker drops its
                // handle on the old store here, and a fire still running holds
                // its own until that fire ends.
                if !fleet {
                    held = None;
                } else if moved || held.is_none() {
                    held = fleet_lease_for(&armed_from.config);
                }
                Some(nvs_server::Roster {
                    armed: arm_roster(&armed_from.config.schedule, held.as_deref()),
                    leases: held.clone(),
                })
            };
            // `ZonedDateTime::now` and not a fixed instant: a missed interval is skipped
            // rather than replayed
            // (`rule:config/a-missed-fire-is-skipped-and-a-dst-edge-fires-once`), which is the ticker asking the clock
            // for every fire and never counting from the last one.
            let ticked = nvs_server::tick_on_this_core(
                &mut armed,
                &fires,
                lease.as_ref(),
                ZonedDateTime::now,
                Some(nvs_server::Rearm {
                    every: SCHEDULE_POLL,
                    roster: &mut roster,
                    // `rule:config/an-entry-runs-on-a-server-event`: each pass
                    // runs `reload` and `failed` entries from what this holds.
                    events: Some(events),
                    // The reload endpoint opened before this core started, so every reload
                    // since the process started is the ticker's to run for.
                    seen: Some(0),
                    // With an empty roster the ticker waits for a reload or this drain, and
                    // makes no pass in between.
                    drain: Some(ticking.bit()),
                }),
                || {
                    // The same drain the accept loop reads, so a stop ends the
                    // roster too rather than leaving this core turning for a
                    // ticker nobody can reach. No wait is longer than
                    // `SCHEDULE_POLL`, so that is the bound on a stop here.
                    if ticking.is_draining() {
                        ControlFlow::Break(())
                    } else {
                        ControlFlow::Continue(())
                    }
                },
                // `rule:config/an-entry-runs-on-a-server-event`: the drain runs
                // each `stop` entry and waits for it as long as it waits for a
                // request, and no longer.
                drain_period,
            );
            if let Err(error) = ticked {
                say(
                    LogSource::Schedule,
                    &format!("error: the schedule ticker stopped: {error}"),
                );
            }
        });
    }
    // `rule:concurrency/one-process-serves-requests-schedules-and-jobs`'s third
    // subsystem: this core's part of `[queue] workers`, round-robin over every
    // core. Each claimed job counts in this core's seat, the one its accept
    // loops count their connections in.
    let place = crate::worker::Place { index, cores };
    let crew = arm_queue_workers(
        sched,
        &current,
        place,
        &draining,
        Some(&events),
        serving.seat(),
    );
    if index == 0
        && let Some((bounds, _)) = queue_armed(&current.load().config)
    {
        // Said once for the process, by the first core.
        announce!(
            "arming {} queue worker{}",
            bounds.workers,
            if bounds.workers == 1 { "" } else { "s" }
        );
    }
    // Spawned even where no worker runs, as the ticker is, because a reload may write the first
    // `[queue]` block. `TaskRoot::Worker` for the workers' own reason: no request is beneath it.
    sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Worker, move |_ctx| {
        crew.keep(SCHEDULE_POLL, queue_armed);
    });
    // One task per listener, because a parked accept loop answers one socket
    // and every entry of `[server] listen` is bound. They share this core, its
    // handler and the units behind it; the other cores are running this same
    // set of loops on their own handles on these same descriptors, and the
    // kernel's accept queue is what decides which of them takes a connection.
    for handle in listeners {
        let named = handle.named();
        let mut listener = match handle.accepting() {
            Ok(listener) => listener,
            Err(error) => {
                say(
                    LogSource::Start,
                    &format!("error: this core could not take its handle on a socket: {error}"),
                );
                return false;
            }
        };
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, {
            let stopped = Rc::clone(&stopped);
            let draining = draining.clone();
            let handler = Rc::clone(&handler);
            let serving = serving.clone();
            move |_ctx| {
                // `ControlFlow::Continue` forever, because this command has no
                // count of connections to serve and no ending of its own: both
                // of `rule:http-server/two-deployments-and-nothing-a-proxy-owns`'s
                // deployments run until the process is asked to stop, and what
                // asks is the drain the loop reads for itself — a terminating
                // signal (`crate::stop`) or a service manager's stop. The seam
                // stays a seam for the caller that ends a loop on its own
                // terms, which this one is not.
                let served = kept_accepting(&named, || {
                    nvs_server::serve_on_this_core(
                        &mut *listener,
                        &handler,
                        waits,
                        &serving,
                        &draining,
                        // The same place the boot's own notes go: this command is the
                        // logger the server crate deliberately is not.
                        |note| say(LogSource::Start, &format!("note: {note}")),
                        || ControlFlow::Continue(()),
                    )
                });
                if let Err(error) = served {
                    say(
                        LogSource::Start,
                        &format!("error: the accept loop on {named} stopped: {error}"),
                    );
                    stopped.set(true);
                }
            }
        });
    }

    // The scrape loop and the two pushes, on the one core the boot handed them
    // to, each a task beside the accept loops above and not a thread of its own
    // (`rule:concurrency/one-scheduler`). None of them runs Novis code, and what
    // each reads is every core's series or spans, never this core's alone.
    // `exporters::Exporters` owns them, and rebuilds them when a reload changes
    // `[metrics]` or `[trace]`. It runs on the worker that ticks, which is the
    // one the boot gave them to, so a tree that booted with no exporter still
    // gets the one a reload adds.
    // A build without the feature reaches here with nothing: `scrape_socket`
    // refused the tree that would have bound a socket, so the `None` this arm is
    // left with is the only value it can hold.
    #[cfg(not(feature = "exporter"))]
    let _ = scrapes;
    #[cfg(feature = "exporter")]
    if ticks {
        let exporters = exporters::Exporters::new(waits, Rc::clone(&stopped));
        let booted = Arc::clone(&snapshot);
        let current = Arc::clone(&current);
        let draining = draining.clone();
        // The watcher's own wake each `POLL` is not work, so the core it runs on still rests
        // (`spawn_polling`). The exporters it starts are work.
        sched.spawn_polling(Ctx::new(OutputSink::Sink), move |_ctx| {
            exporters.watch(&current, booted, scrapes, traces, series, &draining);
        });
    }

    // The task that seals this core's debug spool file when it is due. It parks with no deadline
    // while the core writes no debug record.
    sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Worker, {
        let draining = draining.clone();
        move |_ctx| kept_until_drained("the sealing of the debug spool", &draining, seal_the_spool)
    });

    // This core frees the unit a swap replaced while it serves nothing.
    sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Worker, {
        let draining = draining.clone();
        let tables = Rc::clone(&tables);
        let compiler = Arc::clone(&compiler);
        let current = Arc::clone(&current);
        move |_ctx| {
            kept_until_drained("the freeing of replaced programs", &draining, |draining| {
                free_replaced_units(&tables, &compiler, &current, draining);
            });
        }
    });

    // This core offers itself as a placement destination, beside the accept
    // loops above and on the same scheduler. The guard is held to the end of
    // this function because withdrawing is not optional: an inbox left in the
    // set after its core has gone is one placements are written to and never
    // drained from. Everything else about it is the offer's own doc.
    let _registered = offer_this_core_for_placements(sched, draining.bit());

    // The room in the core's task tables, and in the child list of every task
    // above, is made now that they are all spawned, so the first request on
    // this core does not make it.
    sched.reserve_for_serving();
    make_channel_wait_state();

    // **`run_until_idle` is not this loop by itself, and a server is the first
    // caller for which that matters.** It returns as soon as one blocking poll
    // wakes nothing — which is what a connection's own socket reports once the
    // task that owned it has finished — and its docs say the report states that
    // case so the caller can decide. This is the caller: the accept loop is a
    // parked task for as long as it is serving, so a report with anything still
    // parked is a turn to take rather than an end. The one that ends this
    // process is `parked == 0`, which needs the accept loop itself to have
    // returned.
    let ran = nvs_runtime::script::scoped(compiler.as_ref(), || {
        loop {
            match nvs_host::run_until_idle(sched) {
                Ok(report) if report.parked > 0 => {}
                Ok(_) => return Ok(()),
                Err(error) => return Err(error),
            }
        }
    });
    drop(calling);
    drop(installed);
    // A request answered during the drain may have written a record after the sealing task ended.
    nvs_runtime::spool::seal_now();
    if let Err(error) = ran {
        say(
            LogSource::Schedule,
            &format!("error: the scheduler stopped: {error}"),
        );
        return false;
    }
    !stopped.get()
}

/// How long a loop that panicked waits before it starts again. It bounds what a panic in every
/// run costs: at most ten lines of the log in a second for each loop.
const STARTS_AGAIN: std::time::Duration = std::time::Duration::from_millis(100);

/// Runs the accept loop `serve` of the listener `named`, and starts it again after a panic
/// (`rule:http-server/containment-does-not-end-at-the-helper`).
///
/// A panic that reached the task's root would end the task. Its core would then accept nothing on
/// that listener until the process ends, and every connection the loop accepted would end with it,
/// because each is a child of this task. The panic is caught here instead, so those connections go
/// on. The next run builds the loop's state again. A drain that begins later does not wait for the
/// connections of a run that panicked.
///
/// A task that is torn down while the loop waits unwinds too, and [`nvs_runtime::run_task`] lets
/// that unwind through.
///
/// # Errors
///
/// The error `serve` itself returned, which ends the loop.
fn kept_accepting(named: &str, serve: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    kept_running(&format!("the accept loop on {named}"), serve)
}

/// [`kept_accepting`] for any loop of the server: `what` is how the log names it.
///
/// # Errors
///
/// The error `serve` itself returned, which ends the loop.
fn kept_running(what: &str, mut serve: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    loop {
        let panic = match nvs_runtime::run_task(TaskRoot::Worker, &mut serve) {
            Ok(served) => return served,
            Err(panic) => panic,
        };
        say(
            LogSource::Start,
            &format!("error: {what} had an internal error and starts again: {panic}"),
        );
        if matches!(
            nvs_host::sleep(STARTS_AGAIN),
            nvs_runtime::host::Woken::Cancelled
        ) {
            return Ok(());
        }
    }
}

/// [`kept_running`] for a loop that `stop` ends.
///
/// A run that began while `stop` was draining is the last one, so a loop that always panics does
/// not hold the process back from its end.
fn kept_until_drained(
    what: &str,
    stop: &nvs_server::Draining,
    mut run: impl FnMut(&nvs_server::Draining),
) {
    let mut last = false;
    // The closure returns no error, so neither does the call.
    let _ended = kept_running(what, || {
        if !last {
            last = stop.is_draining();
            run(stop);
        }
        Ok(())
    });
}

/// Seals this core's debug spool file at the deadline `nvs_runtime::spool::seal_due` names, until
/// the server drains (`rule:testing/the-debug-stream-reaches-the-service-through-the-disk`).
///
/// While no file is open it parks with no deadline, and the spool's `on_open` wake starts it again.
/// What it spends is one parked task per core.
fn seal_the_spool(draining: &nvs_server::Draining) {
    /// Takes this task's wake back out of the spool however the task ends.
    struct Named(Option<Option<Box<dyn Fn()>>>);
    impl Drop for Named {
        fn drop(&mut self) {
            if let Some(previous) = self.0.take() {
                nvs_runtime::spool::on_open(previous);
            }
        }
    }
    let Some(me) = nvs_host::Wake::current() else {
        return;
    };
    let _named = Named(Some(nvs_runtime::spool::on_open(Some(Box::new(
        move || {
            me.wake();
        },
    )))));
    let _woken_at_drain = nvs_host::wake_at_drain(draining.bit());
    while !draining.is_draining() {
        if let Some(at) = nvs_runtime::spool::seal_due() {
            if matches!(
                nvs_host::park_until_past(at, nvs_host::PastWallTime::ServerTask),
                nvs_runtime::host::Woken::Cancelled
            ) {
                break;
            }
            continue;
        }
        let resumed = nvs_host::suspend_current(nvs_host::Waiting::ParkedPast(
            nvs_host::PastWallTime::ServerTask,
        ));
        if resumed.cancelled() || !resumed.suspended() {
            break;
        }
    }
}

/// Reads this core's slots again each time the compiler swaps a unit, until the
/// server drains (`mounts::Local::refresh`).
///
/// A slot is otherwise read again only by the core's next request for its row.
/// So without this task, a core that serves nothing after an edit keeps the unit
/// it last ran. The task reads [`Compiler::swaps`]' count before it refreshes,
/// so a swap between the two refuses its registration and it refreshes again.
///
/// What it spends is one parked task per core, and one refresh per swap.
fn free_replaced_units(
    tables: &mounts::Local,
    compiler: &Compiler,
    current: &nvs_config::Current,
    draining: &nvs_server::Draining,
) {
    let bell = compiler.swaps();
    let _woken_at_drain = nvs_host::wake_at_drain(draining.bit());
    while !draining.is_draining() {
        let heard = bell.rings();
        {
            let (generation, published) = current.published_at();
            tables.refresh(generation, &published);
        }
        let Some(wake) = nvs_host::wake_this_task() else {
            return;
        };
        let Some(_rung) = bell.wake_at_ring(heard, move || drop(wake.wake())) else {
            continue;
        };
        let resumed = nvs_host::suspend_current(nvs_host::Waiting::ParkedPast(
            nvs_host::PastWallTime::ServerTask,
        ));
        if resumed.cancelled() || !resumed.suspended() {
            break;
        }
    }
}

/// This core, offered to the process as a placement destination for as long as
/// the answer is held.
///
/// The answer to *which core* a child spawned `on: "worker"` is started on
/// under `nvs serve` (`rule:concurrency/on-worker-runs-the-child-on-another-core`):
/// the threads a served deployment is already turning are pinned, and a second
/// thread per core for placement work would oversubscribe exactly the cores a
/// served request's latency depends on. So every serving core registers one
/// inbox and one receptionist task beside its own accept loops, the destination
/// set fills with cores that already exist, and a placement written on one of
/// them is started on a sibling rather than on a thread started for it.
///
/// `draining` ends the receptionist rather than this guard, and the caller here
/// hands it the process's own bit: a core whose receptionist parked for a
/// placement that is never coming would never reach `parked == 0`, so what ends
/// it is the drain that ends the accept loops beside it.
/// [`nvs_host::worker::register_this_core`] owns that half.
///
/// What it spends is one inbox and one long-lived task per serving core and no
/// thread at all, so a deployment that places nothing pays nothing for having
/// offered (`rule:programs/memory-priority`).
fn offer_this_core_for_placements(
    sched: &mut nvs_host::Scheduler,
    draining: &nvs_runtime::Drain,
) -> nvs_host::worker::Registered {
    nvs_host::worker::register_this_core(sched, draining)
}

/// What the boot arms of `rule:core-classes/queue-storage-is-a-table`'s `[queue]`: the bounds it
/// resolved and the `[db.<name>]` block whose tables those jobs live in, nothing where there is no
/// queue to arm, or the refusal an operator reads instead of a server.
///
/// **Asked once for the process, before any core starts.** `workers` is a count per *instance*
/// (`rule:concurrency/who-runs-a-job-is-configuration`), and each core arms its part of it
/// ([`crate::worker::part_of`]), so the storage question has one answer for every core.
///
/// [`nvs_config::queue::queue_for`] is the resolution the boot already accepted, so a refusal is
/// impossible by the time this runs and `.ok()` swallows none; `run_run` reads it exactly this way,
/// which is what makes moving queue work between the two binaries operational and never
/// behavioural. `workers = 0` is the enqueue-only deployment of
/// `rule:concurrency/who-runs-a-job-is-configuration` and arms nothing, which is also what a tree
/// writing no `[queue]` block at all costs.
///
/// **The storage is asked about here because this is the last place an answer can still refuse.**
/// [`queue_storage_is_current`] is that question, and it is asked of a queue the cores are about to
/// arm and of no other: an enqueue-only deployment and a tree writing no `[queue]` block reach
/// none of it, because the filter above has already answered them.
fn queue_at_boot(
    config: &nvs_config::Config,
) -> Result<Option<(nvs_config::queue::QueueBounds, nvs_config::tree::Database)>, ExitCode> {
    let Some((bounds, block)) = queue_armed(config) else {
        return Ok(None);
    };
    queue_storage_is_current(&bounds.connection, &block)?;
    Ok(Some((bounds, block)))
}

/// The `[queue]` bounds `config` arms workers for, with the `[db.<name>]` block they claim out of,
/// or `None` where it arms none.
///
/// The resolution alone, asking no database: [`queue_at_boot`] asks the storage at boot, the
/// reload asks it before it publishes ([`queue_storage_refusal`]), and the crew's task reads this
/// from each snapshot a reload publishes.
pub(crate) fn queue_armed(
    config: &nvs_config::Config,
) -> Option<(nvs_config::queue::QueueBounds, nvs_config::tree::Database)> {
    nvs_config::queue::queue_for(config, &std::collections::BTreeMap::new())
        .ok()
        .flatten()
        .filter(|bounds| bounds.workers > 0)
        .and_then(|bounds| {
            let block = config.db.get(&bounds.connection)?.clone();
            Some((bounds, block))
        })
}

/// The reload's half of [`queue_storage_is_current`]: `None` when the workers `next` arms may
/// start, and otherwise the refusal to report, with the running configuration kept whole.
///
/// Asked only when the workers would claim out of a connection or a block the running ones do not,
/// because workers already claiming there were checked when they started. A reload is refused
/// whole here, as a boot is, because a queue behind its schema is the one deployment that fails
/// silently.
pub(crate) fn queue_storage_refusal(
    next: &nvs_config::Config,
    running: &nvs_config::Config,
) -> Option<String> {
    let (bounds, block) = queue_armed(next)?;
    let started = queue_armed(running);
    if started
        .is_some_and(|(had, had_block)| had.connection == bounds.connection && had_block == block)
    {
        return None;
    }
    let name = &bounds.connection;
    let missing = match queue_shortfall(name, &block) {
        Ok(missing) if missing.is_empty() => return None,
        Ok(missing) => missing,
        Err(_) => {
            return Some(format!(
                "error: the queue workers cannot start on `[db.{name}]`, so the running \
                 configuration is unchanged\nnote: the lines above say why it could not be opened"
            ));
        }
    };
    let mut refusal = format!(
        "error: `[db.{name}]` is behind the queue's schema, so the running configuration is \
         unchanged"
    );
    for line in missing {
        refusal.push_str(&format!("\nnote: it holds no {line}"));
    }
    refusal.push_str(&format!(
        "\nnote: `nvs queue migrate --connection {name}` writes what is missing"
    ));
    Some(refusal)
}

/// Whether `[db.<name>]` holds everything [`nvs_stdlib::queue::schema`] asks of it, as the boot's
/// own refusal where it does not.
///
/// **A queue behind its schema is the one deployment that fails silently.** Every missing table and
/// column fails the first statement that names it, but a database without the dedupe key admits a
/// second pending job under one key and says nothing at all, which is
/// `rule:core-classes/queue-storage-is-a-table`'s guarantee gone from a server that looks healthy.
/// [`nvs_stdlib::queue::schema_shortfall`] is the judgement, and its lines are printed in the order
/// it answers with — that key first, for exactly this reason.
///
/// The introspection is [`crate::schema::introspected`]'s, over a connection opened for it and
/// dropped with this frame. **What it spends is one connection and one catalog read per boot**, on
/// the core that arms the workers and before it has an accept loop; no request path reaches any of
/// it, and a queue nobody arms never opens a socket at all.
///
/// **A block that cannot be opened is refused here too**, where a worker warns and tries again.
/// That is the right answer for a connection lost after a boot that once succeeded, and the wrong
/// one for the boot itself: a server that came up with a queue nothing drains is the deployment
/// this whole question exists to stop.
fn queue_storage_is_current(
    name: &str,
    block: &nvs_config::tree::Database,
) -> Result<(), ExitCode> {
    let missing = queue_shortfall(name, block)?;
    if missing.is_empty() {
        return Ok(());
    }
    say(
        LogSource::Queue,
        &format!(
            "error: `[db.{name}]` is behind the queue's schema, so this instance will not serve"
        ),
    );
    for line in missing {
        say(LogSource::Queue, &format!("note: it holds no {line}"));
    }
    say(
        LogSource::Queue,
        &format!("note: `nvs queue migrate --connection {name}` writes what is missing"),
    );
    Err(ExitCode::FAILURE)
}

/// What `[db.<name>]` lacks of the queue's schema, one line each, and empty when it lacks nothing.
///
/// # Errors
///
/// The block names no driver this binary opens, or the database could not be opened or read. The
/// reason is already printed.
fn queue_shortfall(
    name: &str,
    block: &nvs_config::tree::Database,
) -> Result<Vec<String>, ExitCode> {
    let Some(driver) = crate::queue::dialect_of(name, block.driver.as_deref()) else {
        return Err(ExitCode::FAILURE);
    };
    let mut conn = crate::schema::open(name, block, driver)?;
    let live = crate::schema::introspected(&mut conn, name)?;
    Ok(nvs_stdlib::queue::schema_shortfall(&live))
}

/// [`crate::worker::start`]'s tasks on this core's scheduler, and how many of them there are.
///
/// Called beside the ticker and **before the accept loop is spawned**, for the ticker's own reason:
/// a task queued here runs on the core the requests are served on, and both are queued before
/// anything is accepted so that neither waits out a connection to take its first turn.
///
/// Two things differ from the ticker three lines above. **The drain**, because a served instance has
/// no script whose exit could set [`crate::worker::Workers::stop`] — a worker reading the drain is
/// what lets this process end at all, since one that ignored it would be a task always parked and
/// so a server nothing but a kill could stop. **The root**, which is
/// [`crate::worker::start`]'s `TaskRoot::Worker` where the ticker holds `TaskRoot::Request`.
///
/// `[queue]` is resolved from the snapshot `current` holds now, and the workers keep `current`
/// itself, so each job runs under whatever a reload published last. The answer is this core's
/// [`crate::worker::Crew`], which runs its part of `[queue] workers` (worker `i` on core
/// `i % cores`) and counts each running job in `seat`. The caller spawns the crew's own task,
/// which starts and stops this core's workers as a reload changes `[queue] workers` or
/// `[queue] connection`.
///
/// No lease and no `nvs_server::Leases`, unlike `arm`: `rule:concurrency/claiming-is-one-statement`
/// puts the mutual exclusion in the database, so a fleet of instances each running their own
/// workers is the intended deployment rather than the hazard a `fleet` schedule entry would be.
/// The storage was asked once, at boot ([`queue_at_boot`]), so nothing here can refuse.
fn arm_queue_workers(
    sched: &mut nvs_host::Scheduler,
    current: &Arc<nvs_config::Current>,
    place: crate::worker::Place,
    draining: &nvs_server::Draining,
    events: Option<&Arc<nvs_server::Events>>,
    seat: Option<nvs_server::share::Seat>,
) -> crate::worker::Crew {
    let mut crew = crate::worker::Crew::new(
        draining.clone(),
        Arc::clone(current),
        events.cloned(),
        place,
        seat,
    );
    if let Some((bounds, block)) = queue_armed(&current.load().config) {
        crew.arm(sched, &bounds, &block);
    }
    crew
}

/// `nvs_server::Leases` over the shared tier —
/// `rule:config/a-fleet-entry-fires-at-most-once-under-a-lease`'s lease, which this binary is
/// the only crate that can supply and `nvs_server::schedule`'s module doc §
/// *Where a `fleet` entry's lease comes from* is the whole reason for.
///
/// It holds a token because a lease is held by **this process**: a renewal is
/// checked against what took the key, so a host that restarted never extends the
/// lease its predecessor was holding, and a second host never extends one it
/// merely found.
struct FleetLease {
    /// One connection, borrowed for the length of one command.
    ///
    /// A `RefCell` because the ticker asks through a `&self` and a command
    /// writes to a socket. The borrow can be held across a park — the exchange
    /// hands the core back — so a second asker finds it taken rather than
    /// waiting, and `try_borrow_mut` is what makes that a refusal instead of a
    /// panic. There is one other asker: the renewal a fire runs on its own task.
    store: std::cell::RefCell<nvs_stdlib::Lease>,
    /// What this process writes under a lease's key, and what its own renewals
    /// are checked against. The pid alone is not enough — two hosts have the
    /// same pids — so the instant this server started is in it.
    token: Vec<u8>,
}

impl nvs_server::Leases for FleetLease {
    fn take(&self, key: &str, ttl: std::time::Duration) -> bool {
        self.asked(key, "taken", |store, token| store.take(key, token, ttl))
    }

    fn renew(&self, key: &str, ttl: std::time::Duration) -> bool {
        self.asked(key, "renewed", |store, token| store.renew(key, token, ttl))
    }
}

impl FleetLease {
    /// One question to the store, with every way of not getting an answer
    /// collapsed into `false`.
    ///
    /// A partition may leave an interval unrun
    /// (`rule:config/a-fleet-entry-fires-at-most-once-under-a-lease`), so not reaching the
    /// store is "this host does not hold the lease" and never a guess in the
    /// other direction. Each way of not reaching it is still a line an operator
    /// sees, because a schedule whose failures are silent is what
    /// `rule:config/scheduled-work-is-a-config-block`'s boot refusals exist to
    /// prevent.
    fn asked(
        &self,
        key: &str,
        verb: &str,
        ask: impl FnOnce(&mut nvs_stdlib::Lease, &[u8]) -> Result<bool, String>,
    ) -> bool {
        let Ok(mut store) = self.store.try_borrow_mut() else {
            // The connection is mid-command on another task. Waiting for it
            // would be the ticker blocking on a fire, which is the one thing a
            // scheduler must not do (`rule:concurrency/one-scheduler`).
            say(
                LogSource::Lease,
                &format!(
                    "note: the lease for `{key}` was not {verb}: this host's one lease connection is \
                 already answering another fire"
                ),
            );
            return false;
        };
        match ask(&mut store, &self.token) {
            Ok(answer) => answer,
            Err(why) => {
                say(
                    LogSource::Lease,
                    &format!(
                        "warning: the lease for `{key}` was not {verb}: {}",
                        crate::reload_cmd::shown(&why.to_string())
                    ),
                );
                false
            }
        }
    }
}

/// Whether `config` lists a `scope = "fleet"` entry, which is what needs a
/// lease at all.
fn has_fleet_entry(config: &nvs_config::Config) -> bool {
    config
        .schedule
        .iter()
        .any(|entry| entry.scope.as_deref().map(str::trim) == Some("fleet"))
}

/// `[cache.shared]` as `config` writes it, which is the store a fleet lease is
/// taken in.
fn shared_store(config: &nvs_config::Config) -> Option<&nvs_config::tree::CacheShared> {
    config.cache.as_ref()?.shared.as_ref()
}

/// The lease the ticker is handed for `config`: [`fleet_lease`] where a fleet
/// entry needs one, and [`None`] otherwise.
///
/// An `Rc` rather than the value: the lease's renewal runs on each fire's own task,
/// so the store is reached from frames that outlive the tick that took the key.
fn fleet_lease_for(config: &nvs_config::Config) -> Option<Rc<dyn nvs_server::Leases>> {
    if !has_fleet_entry(config) {
        return None;
    }
    fleet_lease(config).map(|held| Rc::new(held) as Rc<dyn nvs_server::Leases>)
}

/// The lease `arm` and the ticker are handed, or [`None`] when there is no
/// shared store configured or the one there is will not answer.
///
/// `[cache.shared]`'s keys as the operator wrote them: `nvs_stdlib::Lease` owns
/// how the block is read, because it is the same block `Core\Cache::shared()`
/// reads and a second reading of it here would be a second dialect of one
/// block. The credential arrives already materialized — `nvs_config`'s snapshot
/// puts a `password_file`'s content back onto this tree — so there is no file
/// for this binary to open.
fn fleet_lease(config: &nvs_config::Config) -> Option<FleetLease> {
    let shared = config.cache.as_ref()?.shared.as_ref()?;
    shared.url.as_ref()?;
    match nvs_stdlib::Lease::open(shared) {
        Ok(store) => Some(FleetLease {
            store: std::cell::RefCell::new(store),
            token: format!("{}:{}", std::process::id(), ZonedDateTime::now()).into_bytes(),
        }),
        Err(why) => {
            say(
                LogSource::Lease,
                &format!(
                    "note: no `scope = \"fleet\"` entry is armed on this host, because its lease \
                 cannot be held: {why}"
                ),
            );
            None
        }
    }
}

/// The longest the schedule ticker waits before it looks at the published
/// snapshot again. A reload's new `[[schedule]]` arms within this, and a stop
/// ends the ticker within it. One `Arc` load per second on one core is the
/// whole cost, and it buys an entry a reload adds firing from its first minute.
const SCHEDULE_POLL: std::time::Duration = std::time::Duration::from_secs(1);

/// `rule:config/a-scheduled-run-is-a-root-isolate`'s fire, from the side only this binary can answer.
///
/// The ticker in `nvs-server` owns *when* a `[[schedule]]` entry runs and *where* —
/// a task of its own, with its own context, so that a run taking an hour is not
/// why the next minute's entry is late. What is left is what needs a compiler
/// and a logger: which isolate the entry's `script` is, and what its result
/// says. Both are this crate's, for the reason the module doc gives for the
/// handler.
///
/// The configuration is the one thing carried on it. A fire's context is built
/// by the ticker, in a crate that names no configuration at all, so this is the
/// only side that can put a tree on it — and `rule:config/a-scheduled-run-is-a-root-isolate`
/// wants the script's own: `[limits]` for the run's budget and `[capabilities]`
/// for its grants, each with the `[[app]]` blocks matching the script folded
/// over it, which is also what the resolve below is asked under.
///
/// The resolver is not carried. It is installed for the whole run
/// (`nvs_runtime::script::scoped` below), so a fire reaches the same compiler and
/// the same compiled-unit cache a request does, and a scheduled script that is
/// also a mounted entry is a cache hit rather than a second compile.
///
/// The roster this serves is re-armed by the ticker itself, not here: a reload
/// that changes `[[schedule]]` is seen within [`SCHEDULE_POLL`], and the new set
/// fires from then on (`nvs_server::Rearm`).
struct Scheduled {
    /// The tree a fire is run under, taken from the holder per fire and never
    /// held across one.
    current: Arc<nvs_config::Current>,
    /// The `schedule` snapshot, which each fire's outcome writes again.
    listed: Rc<std::cell::RefCell<crate::schedule_snapshot::Listed>>,
}

impl Scheduled {
    /// Says on the server's log that `entry` was not run, and why, and records it as a fire that
    /// did not start.
    fn not_started(&self, entry: &nvs_server::Armed, why: &str) {
        say(
            LogSource::Schedule,
            &format!(
                "warning: the scheduled entry `{}` was not run: {why}",
                entry.name()
            ),
        );
        self.listed.borrow_mut().fired(
            entry.name(),
            nvs_runtime::spool::FireOutcome::NotStarted,
            Some(why),
        );
    }
}

/// The args map every scheduled run reads from `Core\Script::arguments()`, a cron run
/// and an event run alike (`rule:config/an-entry-runs-on-a-server-event`):
/// `["name" => <entry name>, "on" => <"cron" or the event's word>]`.
///
/// A `reload` run also reads `"outcome" => "applied" | "refused"`,
/// `"restart" => [<key names>]`, `"programs" => <programs swapped>` and
/// `"failed" => <programs that do not compile>`. A `failed` run also reads
/// `"schedule" => [<entry names>]` and `"dead_letter" => <int>`.
///
/// One shape for every trigger, so a script run by a minute and one run by an
/// event read their entry the same way. What it spends: one small array per
/// fire, freed when the run ends.
fn run_args(name: &str, fired: &nvs_server::Fired) -> Value {
    let key = |key: &[u8]| nvs_runtime::NvsStr::new(key);
    let list = |names: &mut dyn Iterator<Item = &String>| {
        let mut list = nvs_runtime::NvsArray::new();
        for name in names {
            list.append(Value::text(name));
        }
        Value::array(list)
    };
    let mut map = nvs_runtime::NvsArray::new();
    map.set(key(b"name"), Value::text(name));
    map.set(key(b"on"), Value::text(fired.word()));
    match fired {
        nvs_server::Fired::Reload(reloaded) => {
            let count = |count: usize| Value::int(i64::try_from(count).unwrap_or(i64::MAX));
            map.set(key(b"outcome"), Value::text(reloaded.outcome()));
            map.set(key(b"restart"), list(&mut reloaded.restart.iter()));
            map.set(key(b"programs"), count(reloaded.programs));
            map.set(key(b"failed"), count(reloaded.failed));
        }
        nvs_server::Fired::Failed(failures) => {
            map.set(key(b"schedule"), list(&mut failures.schedule.iter()));
            map.set(
                key(b"dead_letter"),
                Value::int(i64::try_from(failures.dead_letter).unwrap_or(i64::MAX)),
            );
        }
        nvs_server::Fired::Cron | nvs_server::Fired::On(_) => {}
    }
    Value::array(map)
}

impl nvs_server::Fires for Scheduled {
    fn isolate(
        &self,
        entry: &nvs_server::Armed,
        fired: nvs_server::Fired,
        ctx: &mut Ctx,
    ) -> Option<Isolate> {
        // The fire's context arrives holding no tree, and this is the line that
        // gives it one: the snapshot the `[[app]]` blocks matching the entry's
        // own script fold to, as a request takes its file's
        // (`rule:config/a-scheduled-run-is-a-root-isolate`). Read
        // out of the holder per fire for the reason the accept loop reads it per
        // request (`rule:config/the-config-is-an-immutable-snapshot`): an entry
        // firing nightly runs under what a reload published, and a fire already
        // in flight keeps the clone it took. It is before the resolve because
        // `script.spawn` is the first thing that resolve asks for, and a context
        // holding no configuration grants nothing. A script whose blocks do not
        // fold is not run, for the reason a request's file is not: the host's
        // snapshot would hand it grants its own blocks narrowed.
        let published = self.current.published();
        let snapshot = match published.entry(
            std::path::Path::new(entry.script()),
            &crate::config::ServedFiles,
        ) {
            Ok(snapshot) => snapshot,
            Err(refused) => {
                self.not_started(entry, &refused.message);
                return None;
            }
        };
        ctx.set_config(snapshot);
        // The fire's app folder is its script's own, stored on this context
        // before the resolve below asks `script.spawn`, and on the isolate.
        let folder = published.folder(
            std::path::Path::new(entry.script()),
            &crate::config::ServedFiles,
        );
        ctx.set_app_folder(Arc::clone(&folder));
        // Resolved per fire and not once at boot, because `rule:config/an-edit-reaches-the-next-request-without-a-restart`'s unit swap is
        // the point: an entry that fires nightly picks up an edited script at the
        // next fire, exactly as a request picks it up at the next request. What
        // the cache makes cheap is the *repeat*, not the first one.
        let program = match nvs_runtime::script::resolve(ctx, entry.script(), "[[schedule]] script")
        {
            Ok(program) => program,
            Err(refused) => {
                self.not_started(entry, &refused.to_string());
                return None;
            }
        };
        // `rule:config/a-scheduled-run-is-a-root-isolate`: the script reads its
        // args map back through `Core\Script::arguments()`, and there is no
        // scheduler-specific accessor. Ownership: the map is the one reference
        // `Isolate::new` consumes, so nothing here releases anything.
        let args = run_args(entry.name(), &fired);
        // `Output::Capture` because a scheduled run's `echo` is its own captured
        // output rather than this process's stdout (`rule:tooling/echo-always-has-a-sink`'s table), and
        // that capture is what the line below reports.
        //
        // And the trace it runs in, drawn here for the reason the tree is read
        // here: a fire answers no request, so there is no `traceparent` to
        // continue and nothing but `[trace] sample` to decide it
        // (`rule:observability/sampling-is-head-based`). Every fire roots a
        // trace of its own — two runs of one entry are two units of work — and
        // the rate is read off the host's snapshot of the publish the run is
        // made under, since `[trace]` is process-wide, so a reload that changes
        // it reaches the next fire. With no `[trace]` exporter nothing records.
        Some(
            Isolate::new(program, args, Output::Capture)
                .running_as(nvs_runtime::RunKind::Schedule)
                .in_folder(folder)
                .recording(nvs_runtime::TraceContext::rooted(
                    nvs_config::export::head_sample(&published.host().config).unwrap_or(0.0),
                )),
        )
    }

    fn ran(&self, entry: &nvs_server::Armed, done: &nvs_host::Completion) {
        let failure = done
            .error
            .as_ref()
            .map(|failure| format!("{}: {}", failure.class, failure.message));
        self.listed.borrow_mut().fired(
            entry.name(),
            if done.ok {
                nvs_runtime::spool::FireOutcome::Ran
            } else {
                nvs_runtime::spool::FireOutcome::Failed
            },
            failure.as_deref(),
        );
        if done.ok {
            // `rule:config/a-scheduled-run-is-a-root-isolate`: the result is logged and not delivered — nothing is waiting for
            // it. A returned `string` is rendered; anything else is reported as
            // having returned, because rendering an arbitrary value is
            // `Core\Debug`'s job and a scheduled run has no sink to hand it to.
            let returned = done.value.get();
            let returned = returned.as_text().unwrap_or("");
            say(
                LogSource::Schedule,
                &fired_line(entry.name(), done.output.len(), returned),
            );
            return;
        }
        // `error` is present exactly when `ok` is false — `nvs_host::Completion`'s
        // own doc — so the fallback is unreachable for a completion this host
        // produced, and is written rather than asserted because a schedule whose
        // failures are silent is the failure `rule:config/scheduled-work-is-a-config-block`'s boot refusals exist to
        // prevent.
        match &done.error {
            Some(failure) => say(
                LogSource::Schedule,
                &threw_line(entry.name(), &failure.class, &failure.message),
            ),
            None => say(
                LogSource::Schedule,
                &format!(
                    "warning: the scheduled entry `{}` did not return and named no failure",
                    entry.name()
                ),
            ),
        }
    }

    fn note(&self, note: &str) {
        say(LogSource::Schedule, &format!("note: {note}"));
    }
}

/// The log line of a scheduled entry that ran and returned `returned`, or `""` for no text.
///
/// The text may be a visitor's, so [`crate::reload_cmd::shown`] keeps it on this one line. A raw
/// line feed in it would start a line that looks like the server's own.
fn fired_line(entry: &str, output: usize, returned: &str) -> String {
    format!(
        "note: the scheduled entry `{entry}` ran, {output} byte(s) of output{}{}",
        if returned.is_empty() {
            ""
        } else {
            ", returning "
        },
        crate::reload_cmd::shown(returned)
    )
}

/// The log line of a scheduled entry that threw, one line for [`fired_line`]'s reason.
fn threw_line(entry: &str, class: &str, message: &str) -> String {
    format!(
        "warning: the scheduled entry `{entry}` threw {class}: {}",
        crate::reload_cmd::shown(message)
    )
}

/// `rule:core-classes/temporary-directory-orphan-sweep`'s orphan sweep — run at a server boot and by hand from
/// `nvs tmp clean`, and the reason a hard-killed script's leftovers ever go away.
///
/// **Boot, and no other invocation.** A `nvs run` does not sweep and neither
/// does any other subcommand: taxing every CLI start with a walk of the root to
/// insure against a rare hard kill prices the common case for the exceptional
/// one. The deliberate consequence, which the rule states rather than regrets, is
/// that a machine where no server ever boots keeps a killed script's directory
/// until an operator runs `nvs tmp clean`.
///
/// **Before traffic, and as early as the root is knowable.** It sits with the
/// configuration rather than with the mounts because the owned root is the
/// host's and not the application's — nothing it deletes belongs to a program
/// this boot is about to compile, and a boot that goes on to fail has still done
/// no harm, since the predicate is liveness and a live owner's entry is never
/// touched ([`nvs_runtime::sweep::orphans`]).
///
/// **It cannot refuse the start.** Every failure here is a log line: a root that
/// cannot be listed is nothing to sweep, and a deletion the platform refuses —
/// on Windows, routinely a handle an indexer is holding — leaves the entry
/// standing for the next boot to try again. A server that would not start
/// because a stale directory could not be removed is the outage this sweep
/// exists to avoid, not one it may cause.
///
fn sweep_orphans(config: &nvs_config::Config) {
    let Some(root) = nvs_runtime::capability::temp_root(Some(config)) else {
        return;
    };
    for (path, error) in nvs_runtime::sweep::refusals(nvs_runtime::sweep::orphans(&root)) {
        say(
            LogSource::Start,
            &format!(
                "note: a leftover temporary directory could not be removed: {} ({error})",
                path.display()
            ),
        );
    }
}

/// `rule:http-server/a-request-resolves-in-five-steps`'s one row for a tree that mounts nothing: the file named on the
/// command line, mounted at `/`, with the directory it sits in as the mount
/// root.
///
/// Not [`nvs_config::mount::expand`]'s implicit mount, which names the default
/// entry of `rule:http-server/a-mount-table-expands-at-boot` — a file this
/// command was not told to serve and may not even have.
/// `rule:http-server/a-path-is-never-derived-from-a-url` is about the set being enumerated before a request arrives rather than
/// about how many rows it has, and a set of one is still a set. The module doc's
/// § *Decision* is the whole of why.
///
/// The root is canonical: steps 3 and 4 of the five compare a resolved remainder
/// against the mount root, and a `starts_with` between a canonical path and a
/// written one answers `false` for every file in the tree.
///
/// The entry is absolute and **not** resolved through its links. Each compile
/// resolves it again (`crate::script`), so a `current` link switched to a new
/// release reaches the next request
/// (`rule:config/an-edit-reaches-the-next-request-without-a-restart`). An entry
/// resolved here would name the release the server started with forever.
///
/// # Errors
///
/// A path that cannot be canonicalized — absent, or unreadable — and one that is
/// a filesystem root and so has no directory to be a mount root. Both are a
/// sentence rather than a [`nvs_diagnostics::Diagnostic`], for [`addresses`]'s
/// reason: the value came from a command line and there is no span to point into.
fn one_mount(path: &Path) -> Result<Mounted, String> {
    let cannot = |why: std::io::Error| format!("`{}` cannot be served: {why}", path.display());
    let real = nvs_config::trust::canonical(path).map_err(cannot)?;
    let root = real
        .parent()
        .ok_or_else(|| format!("`{}` is not a file in a directory", real.display()))?
        .to_path_buf();
    let entry = std::path::absolute(path).map_err(cannot)?;
    Ok(Mounted {
        prefix: "/".to_string(),
        host: None,
        entry,
        root,
        origin: None,
        captures: Vec::new(),
        block: 0,
        canonical: false,
        name: None,
        links: None,
    })
}

/// Why [`table_for`] produced no table: a diagnostic with a line of the
/// configuration to point at, or a sentence about the command line.
enum NoTable {
    Reported(Box<nvs_diagnostics::Diagnostic>),
    Said(String),
}

/// The mount table for this start, which the module doc's § *Decision* owns the
/// reasons of: a named file over a tree that writes no `[[server.mount]]` is
/// [`one_mount`], and a tree that writes some is
/// [`nvs_config::mount::expand`]'s whole table.
///
/// Three starts are refused here. One that names no file over a tree that
/// writes no mount was told nothing to serve. A table of nothing has no answer
/// to give, and only a `scan` that matched no file produces one, since every
/// other row names a file `expand` found on disk. A named file the table does
/// not mount is a request nobody could make: the command was told to serve it,
/// so serving the table without it would be answering with somebody else's
/// application.
///
/// `files` is the disk the expansion reads, which boot passes as
/// `mounts::Stamping`.
fn table_for(
    path: Option<&Path>,
    snapshot: &nvs_config::Snapshot,
    origins: &std::collections::BTreeMap<String, nvs_config::resolve::Origin>,
    files: &dyn nvs_config::resolve::Files,
) -> Result<Vec<Mounted>, NoTable> {
    if !writes_mounts(snapshot) {
        let Some(path) = path else {
            return Err(NoTable::Said(
                "no file was named and the configuration writes no `[[server.mount]]`; name the \
                 file to serve, as `nvs serve <file>`, or write a `[[server.mount]]` block"
                    .to_owned(),
            ));
        };
        return one_mount(path)
            .map(|mount| vec![mount])
            .map_err(NoTable::Said);
    }
    let mounts = nvs_config::mount::expand(&snapshot.config, origins, files)
        .map_err(|diagnostic| NoTable::Reported(Box::new(diagnostic)))?;
    if mounts.is_empty() {
        return Err(NoTable::Said(
            "the configuration mounts nothing: no `[[server.mount]]` `scan` matched a file; deploy \
             a module the scan finds, or name the file to serve"
                .to_owned(),
        ));
    }
    if let Some(path) = path
        && let named = files.canonical(path).ok()
        && !mounts
            .iter()
            .any(|mount| Some(&mount.entry) == named.as_ref())
    {
        return Err(NoTable::Said(format!(
            "`{}` is not one of the {} entries `[[server.mount]]` mounts; serve one of those, \
             name no file to serve them all, or remove the blocks to serve this file alone",
            path.display(),
            mounts.len()
        )));
    }
    Ok(mounts)
}

/// Whether the tree writes a `[[server.mount]]` block, which is what makes
/// [`table_for`] expand the configuration's table rather than serve one file.
fn writes_mounts(snapshot: &nvs_config::Snapshot) -> bool {
    snapshot
        .config
        .server
        .as_ref()
        .is_some_and(|server| !server.mount.is_empty())
}

/// The boot lines naming the folder each mounted application reads by default: one per app
/// folder whose entry's tree writes no `[capabilities.fs] read`
/// (`rule:config/no-configuration-file-is-a-complete-configuration`). An operator reads here which
/// files a request reaches before writing a line, and the folders are distinct and in mount order.
fn default_reads(mounts: &[Mounted], published: &nvs_config::Published) -> Vec<String> {
    let mut folders: Vec<Arc<Path>> = Vec::new();
    for mount in mounts {
        let written = published
            .entry(&mount.entry, &crate::config::ServedFiles)
            .ok()
            .and_then(|snapshot| {
                snapshot
                    .config
                    .capabilities
                    .as_ref()
                    .map(|caps| nvs_config::Cap::FsRead.grant(caps).is_some())
            })
            .unwrap_or(false);
        let folder = published.folder(&mount.entry, &crate::config::ServedFiles);
        if !written && !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    folders
        .iter()
        .map(|folder| {
            format!(
                "info: requests read files in {} except dot-files and nvs.toml, and write only \
                 their own temporary directories, until `[capabilities.fs]` says otherwise",
                folder.display()
            )
        })
        .collect()
}

/// `rule:routing/an-origin-is-per-mount-and-checked-at-boot`'s fallback: a row
/// that wrote no `origin` of its own takes `[app] origin`, and a row that wrote
/// one keeps it.
///
/// **Folded into the rows rather than read beside them**, because a fallback
/// consulted at each reader is a fallback two readers can apply differently —
/// and the two here are a boot refusal and a served link, which is the pair
/// that must not disagree. From here down, `Mounted::origin` is *the* origin
/// this mount resolved, whichever key wrote it.
///
/// [`fold_origins`] is how the boot and the rescan call it, with each row's
/// own entry's snapshot.
fn fall_back_to(mounts: &mut [Mounted], app: Option<&str>) {
    for mount in mounts {
        if mount.origin.is_none() {
            mount.origin = app.map(str::to_owned);
        }
    }
}

/// [`fall_back_to`] for every row, each with the `[app] origin` of its own
/// entry's snapshot in `published` (`rule:http-server/the-served-file-is-optional`),
/// so every mount takes the origin
/// its own `[[app]]` blocks write. An entry `published` has not met yet is
/// folded now. One whose blocks do not fold takes no origin, and its requests
/// fail on that fold.
fn fold_origins(mounts: &mut [Mounted], published: &nvs_config::Published) {
    for mount in mounts {
        let own = published
            .entry(&mount.entry, &crate::config::ServedFiles)
            .ok()
            .and_then(|config| config.origin.clone());
        fall_back_to(std::slice::from_mut(mount), own.as_deref());
    }
}

/// One mount's entry compiled, and
/// `rule:routing/an-origin-is-per-mount-and-checked-at-boot`'s boot check asked
/// of what came back: a unit that builds an absolute link under a mount that
/// resolved no origin refuses the start.
///
/// **Per resolved mount, and here rather than at the expansion**, because the
/// question needs the compiled unit and
/// `rule:routing/an-origin-is-per-mount-and-checked-at-boot` needs it per row: one entry serves
/// every tenant a `scan` glob enumerated, and each of those rows resolves its
/// own origin, so the same unit is a refusal under one and a start under
/// another. `nvs_config::mount`'s expander owns the substitution that decides
/// which, and this is the first point at which both halves are in hand.
///
/// **The failure is at deploy time rather than in a sent message**, which is
/// the whole of what the check buys: the alternative is a program that throws
/// out of `Core\Router::urlAbsolute` on whichever request first builds a link,
/// long after an operator stopped reading the start. It re-runs on reload for
/// the same reason a mount is expanded again there.
///
/// # Errors
///
/// [`Unserved::Uncompiled`] with the front end's own summary for an entry that
/// does not compile — it renders its diagnostics itself (`crate::script`) —
/// and [`Unserved::Unreached`] with a sentence naming the mount, the entry and
/// the two keys that resolve an origin for it.
fn compiled_under(
    compiler: &Compiler,
    mount: &Mounted,
) -> Result<Arc<nvs_runtime::routes::Routes>, Unserved> {
    let entry = mount.entry.to_string_lossy().into_owned();
    let (_program, routes) = compiler.compiled(&entry).map_err(Unserved::Uncompiled)?;
    match unreached_origin(mount, &routes) {
        Some(refusal) => Err(Unserved::Unreached(refusal)),
        None => Ok(routes),
    }
}

/// A link of one row to another module that [`link_rows`] found no row for.
#[derive(Debug)]
pub(crate) struct Unlinked {
    /// The linking row, as an index into the rows.
    pub(crate) row: usize,
    /// `true` for a tie `canonical` does not break, which fails a boot and
    /// leaves the linking row out of a later expansion. `false` for a link no
    /// row serves, which is logged and throws when it runs.
    pub(crate) tie: bool,
    /// The log line, naming the linking mount, its entry and the handler.
    pub(crate) sentence: String,
}

/// `rule:routing/a-link-reaches-another-module`'s tables: each row whose unit
/// links to another module gets [`Mounted::links`], from
/// `nvs_config::mount::links_of`. `routes` holds each row's compiled route
/// table, in the rows' order, and `None` for a row that did not compile, which
/// serves nothing. A row that links to no other module keeps `None`.
///
/// Boot and every later expansion call this after every row has compiled, and
/// so does `nvs config check` (`crate::config::mount_links`).
///
/// Cost: one set of handlers per compiled row, and one pass over the rows per
/// link, off the request path. Each linking row holds one table, shared by its
/// requests (`Mounted::links`).
pub(crate) fn link_rows(
    rows: &mut [Mounted],
    routes: &[Option<Arc<nvs_runtime::routes::Routes>>],
) -> Vec<Unlinked> {
    let handled: Vec<std::collections::HashSet<&str>> = routes
        .iter()
        .map(|table| {
            table.as_ref().map_or_else(Default::default, |table| {
                table.rows().iter().map(|route| route.handler()).collect()
            })
        })
        .collect();
    let serves =
        |at: usize, handler: &str| handled.get(at).is_some_and(|set| set.contains(handler));
    let mut unlinked = Vec::new();
    let mut tables = Vec::with_capacity(rows.len());
    for (at, table) in routes.iter().enumerate() {
        let handlers = table.as_ref().map_or(&[][..], |table| table.module_links());
        if handlers.is_empty() {
            tables.push(None);
            continue;
        }
        let (links, missed) = nvs_config::mount::links_of(rows, &serves, at, handlers);
        for (handler, why) in missed {
            let row = &rows[at];
            let tie = matches!(why, nvs_config::mount::Unlinked::Tie(_));
            let then = if tie {
                ""
            } else {
                ". The link throws when it runs"
            };
            unlinked.push(Unlinked {
                row: at,
                tie,
                sentence: format!(
                    "the mount at `{}` serves `{}`, and {}{then}",
                    row.prefix,
                    row.entry.display(),
                    why.describe(&handler, rows),
                ),
            });
        }
        tables.push(Some(Arc::new(links)));
    }
    for (row, links) in rows.iter_mut().zip(tables) {
        row.links = links;
    }
    unlinked
}

/// Why [`compiled_under`] did not pass a mount. The start keeps a mount that
/// does not compile and refuses one whose origin the check refuses.
#[derive(Debug)]
enum Unserved {
    /// The entry does not compile, and its requests answer `500` until it does.
    Uncompiled(String),
    /// The unit builds an absolute link and no origin resolves for the mount.
    Unreached(String),
}

/// The words of the start's line for a mount that did not compile, which
/// `nvs service status` finds that line by.
pub(crate) const NOT_COMPILED_AT_START: &str = "which did not compile at start";

/// [`compiled_under`]'s check of a unit that compiled: the sentence naming the
/// mount, the entry and the two keys that resolve an origin for it, where the
/// unit builds an absolute link under a mount that resolved no origin, and
/// `None` otherwise. `mounts`' background expansion asks the same of a row it
/// did not hold before.
fn unreached_origin(mount: &Mounted, routes: &nvs_runtime::routes::Routes) -> Option<String> {
    (routes.absolute_links() && mount.origin.is_none()).then(|| {
        format!(
            "the mount at `{}` serves `{}`, which builds an absolute link, and no origin \
             is set for it. Give this mount's `[[server.mount]]` block an `origin`, or set \
             `[[app]] origin` for every mount that has none of its own",
            mount.prefix,
            mount.entry.display()
        )
    })
}

/// `rule:routing/an-origin-is-per-mount-and-checked-at-boot`'s origin, from the
/// row step 1 of `rule:http-server/a-request-resolves-in-five-steps` chose onto the isolate that is about to answer the request.
///
/// **Nothing here resolves anything.** `Mounted::origin` is already
/// substituted — `{1}` is gone by the time a mount exists — so a request that
/// selected a host mount gets that tenant's origin and no other, which is the
/// whole of why the origin is per mount rather than per process.
///
/// It goes onto the isolate rather than onto the carrier beside
/// `nvs_server::mount::carry`'s prefix because it is not a fact about the
/// request: `nvs_host::Isolate::at_origin` owns that reading, and
/// `nvs_runtime::Ctx::set_origin` is where the child's context takes it.
///
/// **A mount that resolved no origin leaves the isolate as it was**, which is
/// the fail-closed direction: `Core\Router::urlAbsolute` throws in a program
/// with no origin rather than linking to an authority somebody guessed, and
/// that rule's boot check is what turns that throw into a start that fails instead.
/// The carrier for a request's verb, its path after the mount's prefix, its
/// query, its header lines and the peer it came from.
///
/// It interprets nothing: the verb is the token the peer wrote, the query is
/// everything after the `?` undecoded, and a header is one entry per field line
/// in arrival order. Who the request came from is *told* to the handler rather
/// than read: `rule:http-server/trusted-proxies-is-empty-and-empty-reads-nothing`'s
/// walk ran on the connection, because the answer decides policy on responses
/// no handler ever sees. `Inbound::set_peer` owns why its two answers are one
/// call, and `Core\Request::clientIp()` and `::scheme()` read them back.
///
/// `headers` is called twice, so the head is sized once and copied once
/// (`Inbound::framed`).
fn carrier<'h, I>(
    method: &str,
    path: &str,
    query: &str,
    headers: impl Fn() -> I,
    origin: Origin,
) -> Inbound
where
    I: Iterator<Item = (&'h str, &'h [u8])>,
{
    let mut inbound = Inbound::framed(method, path, query, headers);
    inbound.set_peer(origin.client(), origin.scheme());
    inbound
}

/// The carrier of a dispatching unit's rerun: the first carrier's `head`,
/// shared and not copied, and the same peer.
///
/// The door adds the trace, the mount and the refusal, as it did for the first
/// run (`rule:routing/a-gate-answers-around-every-handler`).
fn rerun_carrier(head: Rc<nvs_runtime::Head>, origin: Origin) -> Inbound {
    let mut inbound = Inbound::with_head(head);
    inbound.set_peer(origin.client(), origin.scheme());
    inbound
}

/// What a request for `file` under `mount` runs: the snapshot, the app folder
/// and the unit.
///
/// The row's own entry is read from this core's slot for the row, which takes
/// no lock while the publish and the compile cache stand
/// (`mounts::Local::entry`). Any other file, and an entry whose slot has nothing
/// to run, takes the shared lookups ([`mounts::Entry::looked_up`]).
fn entry_for(
    tables: &mounts::Local,
    table: &nvs_server::Table,
    compiler: &Compiler,
    mount: &Mounted,
    file: &Path,
    record: &nvs_server::Record,
) -> Rc<mounts::Entry> {
    (file == mount.entry)
        .then(|| tables.entry(table, mount, record.generation(), record.published()))
        .flatten()
        .unwrap_or_else(|| {
            // The isolate's copy of a folder the publish shares.
            #[cfg(debug_assertions)]
            nvs_diagnostics::shared::wrote(nvs_diagnostics::shared::Line::Folder, 2);
            Rc::new(mounts::Entry::looked_up(
                compiler,
                file,
                &mount.entry,
                record.published(),
            ))
        })
}

/// The program a request runs when its file did not compile: it fails with
/// `message`, which the accept loop turns into the request's `500`.
///
/// Reachable because step 4 can name a file the boot compile never saw: under
/// `dispatch = "path"` a `.nvs` under the mount root compiles on the request
/// that first asks for it. It is a failing program and not a panic, because a
/// handler answers with a reply and not with a `Result`
/// (`rule:security/isolate-shares-nothing`'s failure is a value). It matches
/// against no route table: a table is a product of the compile that did not
/// happen.
fn failing(message: String) -> Program {
    Box::new(move |ctx: &mut Ctx, _args| {
        ctx.set_pending(message);
        Value::null()
    })
}

fn at_mount_origin(isolate: Isolate, mount: &Mounted) -> Isolate {
    // The row's links to other modules travel the same way, for the same
    // reason: they are per mount (`rule:routing/a-link-reaches-another-module`).
    let isolate = match &mount.links {
        Some(links) => isolate.linking_through(Arc::clone(links)),
        None => isolate,
    };
    match &mount.origin {
        Some(origin) => isolate.at_origin(origin),
        None => isolate,
    }
}

/// Whether this boot has the shape of a proxied deployment that forgot
/// `[server] trusted_proxies`: `production`, a `[server]` block somebody wrote,
/// nobody trusted, and nothing bound that another machine can reach.
///
/// A Unix-domain entry counts beside a loopback one. An empty directive reads
/// no forwarded header from any peer, a socket's included
/// (`nvs_server::forwarded::walk`), so a proxy connecting over a socket leaves
/// every request with no client address until the directive names something.
///
/// Asked of the addresses actually bound and of all of them, rather than of
/// `[server] listen`, so a set with one entry reachable off this machine —
/// `--listen 0.0.0.0:80`, or a second written line — does not match.
fn forgot_its_proxies(
    nobody_trusted: bool,
    wrote_a_server_block: bool,
    started_in: &str,
    bound: &[Listen],
) -> bool {
    nobody_trusted
        && wrote_a_server_block
        && started_in == nvs_config::mode::PRODUCTION
        && bound.iter().all(|entry| match entry {
            Listen::Tcp(addr) => addr.ip().is_loopback(),
            Listen::Unix(_) => true,
        })
}

/// One resolved `listen` entry, as the operator wrote it.
///
/// A function rather than a `Display` on [`Listen`]: what an address and a
/// socket path have in common is that they are both what somebody typed, and
/// that is a fact about this command's messages rather than about the type.
fn written_as(entry: &Listen) -> String {
    match entry {
        Listen::Tcp(addr) => addr.to_string(),
        Listen::Unix(path) => path.display().to_string(),
    }
}

/// Every socket this server binds: the file's entries in the order written,
/// then whichever flag had the last word.
///
/// A [`Listen`] out as well as in, one step resolved: the flags have had their
/// say, the duplicates are gone, and a platform with no Unix-domain listener
/// has refused the entries it cannot bind — so what comes back is a set
/// [`bind_all`] can take one at a time with nothing left to decide.
///
/// `--listen` names one address and replaces the whole set, because that is
/// what overriding an array with a single spelling means. `--port` is the last
/// word for its own key alone and keeps each entry's host.
///
/// # Errors
///
/// A `--listen` that is not a literal address, and — on a platform with no
/// Unix-domain listener — every Unix entry the set holds. **One refusal names
/// every entry it applies to**, because the set is read here, once, before any
/// listener is bound. The refusal is a sentence rather than a
/// [`nvs_diagnostics::Diagnostic`] when it came from a flag, because a command
/// line has no file and no span to point into.
fn addresses(
    configured: &[Listen],
    listen: Option<&str>,
    port: Option<u16>,
) -> Result<Vec<Listen>, String> {
    if let Some(written) = listen {
        return written
            .parse::<SocketAddr>()
            .map(|addr| vec![Listen::Tcp(addr)])
            .map_err(|_| {
                format!(
                    "`--listen {written}` is not an address and a port; write `127.0.0.1:8000` or \
                     `[::1]:8000`"
                )
            });
    }
    let mut bound: Vec<Listen> = Vec::with_capacity(configured.len());
    #[cfg(windows)]
    let mut unsupported = Vec::new();
    for entry in configured {
        let resolved = match (entry, port) {
            (Listen::Tcp(addr), None) => Listen::Tcp(*addr),
            // The flag is the last word for its own key alone: a port written
            // here keeps the host the file chose, so `--port` over a `0.0.0.0:80`
            // does not quietly narrow the deployment to loopback.
            (Listen::Tcp(addr), Some(port)) => Listen::Tcp(SocketAddr::new(addr.ip(), port)),
            // And over a Unix entry it names a whole address, since there is no
            // host in one to keep. `127.0.0.1` because that is `[server] listen`'s own default
            // and the one a development machine means.
            (Listen::Unix(_), Some(port)) => {
                Listen::Tcp(SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, port)))
            }
            #[cfg(unix)]
            (Listen::Unix(path), None) => Listen::Unix(path.clone()),
            #[cfg(windows)]
            (Listen::Unix(path), None) => {
                unsupported.push(format!("`{}`", path.display()));
                continue;
            }
        };
        // Two entries that resolve to one socket are one socket: the platform
        // has no second one to give, and `--port` over a mixed set is how two
        // entries collapse into one. Port `0` is never a duplicate — it asks
        // for another free port, and the platform answers a different one.
        let ephemeral = matches!(resolved, Listen::Tcp(addr) if addr.port() == 0);
        if ephemeral || !bound.contains(&resolved) {
            bound.push(resolved);
        }
    }
    #[cfg(windows)]
    if !unsupported.is_empty() {
        return Err(format!(
            "`[server] listen` asks for the Unix-domain socket{} {}, and this platform has no \
             listener for one; write `--listen 127.0.0.1:8000` or a `host:port` entry",
            if unsupported.len() == 1 { "" } else { "s" },
            unsupported.join(", ")
        ));
    }
    // `listen_on` never answers with an empty list — an empty array is its own
    // refusal — so this is the file's set and not a server that accepts nothing.
    if bound.is_empty() {
        return Err("`[server] listen` named no address".to_owned());
    }
    Ok(bound)
}

/// The boot's last words: one line per socket for whoever is reading the
/// terminal, then `READY=1` for whatever started this process.
///
/// A named file is printed as it was written rather than the canonical one the
/// table holds, because an operator reads these against the command they typed;
/// a start that named none prints its one entry, or how many it mounted.
/// Each socket names *itself* ([`Socket::named`]) rather than what was asked
/// for, so an entry written with port `0` prints the port the platform chose.
///
/// **`READY=1` belongs here and last**, because what that state claims is
/// exactly what the lines above report: every socket in the set is bound, and
/// every mounted entry was compiled before any of them was. A `Type=notify`
/// unit whose process says it any earlier is one `systemctl start` returns from
/// while the port still refuses (`crate::service`).
fn listening(named: &[String], answering_with: &str, told: &Notify) {
    for listener in named {
        println!("listening on {listener} — {answering_with}");
    }
    told.state(State::Ready);
}

/// One socket the boot bound, before any core has taken a handle on it.
///
/// A `std` listener and not one of `nvs_host`'s: [`bind_all`] binds every
/// socket before any core runs, so each core
/// takes its own handle on the descriptor afterwards ([`Self::try_clone`]) and
/// turns it into a parking listener there ([`Self::accepting`]).
///
/// [`Listen`]'s two arms one step further on, and the last place the family is
/// a question this file asks: past [`Self::accepting`] a core holds a
/// `dyn nvs_server::Listening` and every connection is an
/// `nvs_host::NvsConnection`.
#[derive(Debug)]
enum Socket {
    /// A bound port.
    Tcp(std::net::TcpListener),
    /// A bound Unix-domain path, created with `[server] socket_mode` and not
    /// removed by this process's exit — `nvs_host::NvsUnixListener::bind` owns
    /// why unlinking a socket path is not something the process that bound it
    /// can do safely.
    #[cfg(unix)]
    Unix(std::os::unix::net::UnixListener),
}

impl Socket {
    /// What this socket is, for a line an operator reads.
    ///
    /// Asked of the socket rather than of the entry that named it, so a `:0`
    /// prints the port the platform actually chose. A socket that will not
    /// answer says so instead of this function inventing an address.
    fn named(&self) -> String {
        match self {
            Self::Tcp(socket) => socket.local_addr().map_or_else(
                |_| "an address this process no longer holds".to_owned(),
                |addr| format!("http://{addr}"),
            ),
            #[cfg(unix)]
            Self::Unix(socket) => socket
                .local_addr()
                .ok()
                .and_then(|addr| addr.as_pathname().map(std::path::Path::to_path_buf))
                .map_or_else(
                    || "an unnamed Unix-domain socket".to_owned(),
                    |path| format!("unix:{}", path.display()),
                ),
        }
    }

    /// The address a replay from the debug viewer is sent to: a bound port, with an unspecified
    /// address replaced by the loopback address of its family. `None` for a Unix-domain socket.
    fn replay_target(&self) -> Option<std::net::SocketAddr> {
        match self {
            Self::Tcp(socket) => {
                let mut addr = socket.local_addr().ok()?;
                if addr.ip().is_unspecified() {
                    addr.set_ip(match addr {
                        std::net::SocketAddr::V4(_) => std::net::Ipv4Addr::LOCALHOST.into(),
                        std::net::SocketAddr::V6(_) => std::net::Ipv6Addr::LOCALHOST.into(),
                    });
                }
                Some(addr)
            }
            #[cfg(unix)]
            Self::Unix(_) => None,
        }
    }

    /// Another handle on this same socket.
    ///
    /// # Errors
    ///
    /// The platform's, for a descriptor it will not duplicate.
    fn try_clone(&self) -> std::io::Result<Self> {
        match self {
            Self::Tcp(socket) => socket.try_clone().map(Self::Tcp),
            #[cfg(unix)]
            Self::Unix(socket) => socket.try_clone().map(Self::Unix),
        }
    }

    /// The address a bound port is on.
    ///
    /// # Panics
    ///
    /// For a Unix-domain socket, which has no such thing: the cases that ask
    /// this are the ones that then connect to a port.
    #[cfg(test)]
    fn address(&self) -> SocketAddr {
        match self {
            Self::Tcp(socket) => socket
                .local_addr()
                .expect("a bound socket knows its own address"),
            #[cfg(unix)]
            Self::Unix(_) => panic!("a Unix-domain socket has no address and a port"),
        }
    }

    /// This core's parking listener over the descriptor, ready to accept.
    ///
    /// Boxed because one `[server] listen` set may hold both families and a
    /// core accepts on every entry of it: what varies is behind one pointer
    /// rather than in the type of the loop, which is
    /// [`nvs_server::Listening`]'s own reason for being object-safe.
    ///
    /// # Errors
    ///
    /// The platform refused the mode change to non-blocking.
    fn accepting(self) -> std::io::Result<Box<dyn nvs_server::Listening>> {
        match self {
            Self::Tcp(socket) => Ok(Box::new(NvsListener::from_std(socket)?)),
            #[cfg(unix)]
            Self::Unix(socket) => Ok(Box::new(nvs_host::NvsUnixListener::from_std(socket)?)),
        }
    }
}

/// Whether `snapshot` writes `[debug.remote]`, and so starts the debug service. Writes the
/// `fingerprint = "..."` line of the certificate the remote service presents to `[log] target`
/// and the server's own lines in the spool, for a host where nobody has a shell to run
/// `nvs debug fingerprint`. The record carries the bare value as its `fingerprint` field, so a
/// JSON log is searched by the field. A fingerprint that cannot be read is a warning, and the
/// service then says why it cannot listen.
fn remote_debug(snapshot: &Arc<nvs_config::Snapshot>) -> bool {
    let Some(debug) = snapshot.config.debug.as_ref().filter(|debug| {
        debug
            .remote
            .as_ref()
            .is_some_and(nvs_config::debug_remote::written)
    }) else {
        return false;
    };
    let Some(folder) = nvs_config::data::current() else {
        return true;
    };
    let record = match crate::debug::secure::remote_fingerprint(debug, folder) {
        Ok(fingerprint) => {
            let mut record = nvs_runtime::floor::note(
                nvs_render::Level::Info,
                &format!(
                    "The remote debug service uses this certificate. Copy this line into the \
                     server's `[[debug.server]]` entry: fingerprint = \"{fingerprint}\""
                ),
            );
            record
                .envelope
                .fields
                .push(("fingerprint".into(), nvs_runtime::floor::text(&fingerprint)));
            record
        }
        Err(message) => nvs_runtime::floor::note(nvs_render::Level::Warn, &message),
    };
    let config = nvs_config::Request::new(Arc::clone(snapshot));
    drop(nvs_runtime::LogWriter::resolve(Some(&config)).write(&record));
    crate::server_log::recorded(LogSource::Start, &record);
    true
}

/// Writes one `Info` record to `[log] target` for each `[mail.<name>.limits]` table, saying whether
/// its account is counted across the servers in `[cache.shared]` or in this process alone. A log
/// write that fails is ignored, as the floor ignores it.
fn mail_limits(snapshot: &Arc<nvs_config::Snapshot>) {
    let notes = nvs_stdlib::mail_limits_notes(&snapshot.config);
    if notes.is_empty() {
        return;
    }
    let config = nvs_config::Request::new(Arc::clone(snapshot));
    let mut writer = nvs_runtime::LogWriter::resolve(Some(&config));
    for note in notes {
        let record = nvs_runtime::floor::note(nvs_render::Level::Info, &note);
        drop(writer.write(&record));
        crate::server_log::recorded(LogSource::Start, &record);
    }
}

/// Writes one `Error` record to `[log] target` saying that no request is recorded and why, with the
/// repair as a `help` field when the ownership check named one. A log write that fails is
/// ignored, as the floor ignores it.
fn unrecorded(snapshot: &Arc<nvs_config::Snapshot>, unusable: &nvs_config::data::SpoolUnusable) {
    let mut record = nvs_runtime::floor::note(nvs_render::Level::Error, &unusable.message());
    if let Some(help) = unusable.help() {
        record
            .envelope
            .fields
            .push(("help".into(), nvs_runtime::floor::text(help)));
    }
    let config = nvs_config::Request::new(Arc::clone(snapshot));
    drop(nvs_runtime::LogWriter::resolve(Some(&config)).write(&record));
}

/// Every address bound, in the order [`addresses`] gave them.
///
/// One call and one place, so a start that cannot have all of its sockets is a
/// start that fails: the listeners already bound are dropped on the way out of
/// the error, and nothing has accepted on any of them yet. They are `std`
/// listeners because a socket is bound before any core exists and each core
/// then takes its own handle on it ([`handles_for`],
/// [`nvs_host::NvsListener::from_std`]).
///
/// # Errors
///
/// The platform's, for the first entry it refuses — an address already in use
/// or not one of this host's, a socket path that already exists — with that
/// entry named, because a refusal an operator has to guess the subject of is
/// one they read the configuration twice for.
fn bind_all(wanted: &[Listen], mode: u32) -> Result<Vec<Socket>, String> {
    bind_adopting(wanted, mode, Vec::new())
}

/// [`bind_all`], with the sockets systemd passed ([`passed_by_systemd`]) taken
/// for the TCP entries whose address each one is on, and every other entry
/// bound as `bind_all` binds it.
///
/// This is `rule:packaging/the-generated-unit-is-hardened`'s socket
/// activation: the socket unit binds a privileged port, so this process needs
/// no capability to listen on it. A passed socket is matched by its local
/// address alone, and an entry with port `0` never matches one, because the
/// platform chooses that port at each bind.
///
/// # Errors
///
/// A passed socket on an address no entry names, before anything is bound,
/// because the operator changed `[server] listen` and did not install the
/// service again. Then [`bind_all`]'s.
fn bind_adopting(
    wanted: &[Listen],
    mode: u32,
    mut passed: Vec<(SocketAddr, std::net::TcpListener)>,
) -> Result<Vec<Socket>, String> {
    if let Some((addr, _)) = passed
        .iter()
        .find(|(addr, _)| !wanted.contains(&Listen::Tcp(*addr)))
    {
        return Err(format!(
            "systemd passed a socket for `{addr}`, and `[server] listen` does not list that address"
        ));
    }
    wanted
        .iter()
        .map(|entry| {
            let adopted = match entry {
                Listen::Tcp(addr) => passed.iter().position(|(on, _)| on == addr),
                Listen::Unix(_) => None,
            };
            match adopted {
                Some(at) => Ok(Socket::Tcp(passed.swap_remove(at).1)),
                None => bind_one(entry, mode),
            }
        })
        .collect()
}

/// The variables of systemd's protocol for a socket-activated service. `nvs dap` lets no launch
/// set one, because `passed` takes ownership of the descriptors they name.
pub(crate) const PASSED_VARIABLES: [&str; 3] = ["LISTEN_PID", "LISTEN_FDS", "LISTEN_FDNAMES"];

/// The first descriptor systemd passes a socket-activated service.
#[cfg(target_os = "linux")]
const FIRST_PASSED_FD: std::os::fd::RawFd = 3;

/// The TCP sockets systemd passed this process, each with its local address.
///
/// systemd's protocol is two variables and the descriptors from
/// [`FIRST_PASSED_FD`]: `LISTEN_FDS` counts them, and `LISTEN_PID` names the
/// process they are for. Both are removed here, with `LISTEN_FDNAMES`, so a
/// program this server starts does not read them. Called at the top of
/// [`run`], before the boot starts any thread, because removing a variable
/// while another thread reads the environment is undefined behaviour.
///
/// # Errors
///
/// [`passed`]'s.
#[cfg(target_os = "linux")]
fn passed_by_systemd() -> Result<Vec<(SocketAddr, std::net::TcpListener)>, String> {
    let pid = std::env::var("LISTEN_PID").ok();
    let fds = std::env::var("LISTEN_FDS").ok();
    for name in PASSED_VARIABLES {
        #[expect(
            unsafe_code,
            reason = "`remove_var` is unsafe while another thread may read the environment. \
                      No thread does: `run` calls this before the boot starts one, and under \
                      `nvs dap` the adapter's own threads read pipes and frames only."
        )]
        // SAFETY: as the reason says, nothing reads the environment during the call.
        unsafe {
            std::env::remove_var(name);
        }
    }
    passed(
        pid.as_deref(),
        fds.as_deref(),
        std::process::id(),
        FIRST_PASSED_FD,
    )
}

/// No platform but Linux passes a socket this way, so nothing was passed.
#[cfg(not(target_os = "linux"))]
#[expect(
    clippy::unnecessary_wraps,
    reason = "the Linux reader's signature, so `run` has one call for every platform"
)]
fn passed_by_systemd() -> Result<Vec<(SocketAddr, std::net::TcpListener)>, String> {
    Ok(Vec::new())
}

/// The sockets `listen_fds` counts from `first`, when `listen_pid` is `own`,
/// this process's id. Any other pid means the variables were inherited from a
/// process they were meant for, so none of the descriptors is this process's
/// and nothing is taken.
///
/// Each taken descriptor is closed on `exec`, so a program this server starts
/// does not inherit a listener.
///
/// # Errors
///
/// A descriptor that is not a bound TCP socket.
#[cfg(target_os = "linux")]
fn passed(
    listen_pid: Option<&str>,
    listen_fds: Option<&str>,
    own: u32,
    first: std::os::fd::RawFd,
) -> Result<Vec<(SocketAddr, std::net::TcpListener)>, String> {
    use std::os::fd::FromRawFd as _;

    if listen_pid.and_then(|pid| pid.trim().parse::<u32>().ok()) != Some(own) {
        return Ok(Vec::new());
    }
    let count = listen_fds
        .and_then(|count| count.trim().parse::<u16>().ok())
        .unwrap_or(0);
    let mut out = Vec::with_capacity(usize::from(count));
    for fd in (first..).take(usize::from(count)) {
        #[expect(
            unsafe_code,
            reason = "systemd passed this descriptor to this process, which `LISTEN_PID` says, \
                      and nothing else in it owns the descriptor"
        )]
        // SAFETY: as the reason says, this is the descriptor's one owner.
        let listener = unsafe { std::net::TcpListener::from_raw_fd(fd) };
        let addr = listener.local_addr().map_err(|error| {
            format!("systemd passed descriptor {fd}, which is not a bound TCP socket: {error}")
        })?;
        close_on_exec(fd).map_err(|error| {
            format!(
                "systemd passed the socket for `{addr}`, and it could not be kept from the \
                 programs this server starts: {error}"
            )
        })?;
        out.push((addr, listener));
    }
    Ok(out)
}

/// Sets `FD_CLOEXEC` on `fd`, which systemd passes without it.
///
/// # Errors
///
/// The platform's.
#[cfg(target_os = "linux")]
#[allow(
    unsafe_code,
    reason = "`fcntl` is the only call that sets a descriptor's flags, and it reads and writes \
              the flags of one descriptor this process owns"
)]
fn close_on_exec(fd: std::os::fd::RawFd) -> std::io::Result<()> {
    // SAFETY: as the reason says, `fd` is open and this process's.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
    // SAFETY: the same descriptor.
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// One entry bound, with `mode` on it if it is a socket path.
///
/// # Errors
///
/// [`bind_all`]'s, for this one entry.
#[cfg(unix)]
fn bind_one(entry: &Listen, mode: u32) -> Result<Socket, String> {
    use std::os::unix::fs::PermissionsExt as _;

    use std::os::fd::AsRawFd as _;

    let path = match entry {
        Listen::Tcp(addr) => {
            return std::net::TcpListener::bind(addr)
                .and_then(|listener| {
                    longest_accept_queue(listener.as_raw_fd())?;
                    Ok(Socket::Tcp(listener))
                })
                .map_err(|error| format!("could not listen on {addr}: {error}"));
        }
        Listen::Unix(path) => path,
    };
    // **The mask first, and a `set_permissions` only after that.** A socket
    // created under an ordinary `022` is world-connectable, and on this
    // transport `rule:http-server/a-unix-socket-listener` makes that
    // world-*trusted* — so a mode put on afterwards alone would leave a window
    // in which any local account can connect, and the connection would sit in
    // the backlog until the accept loops this boot has not started yet reach
    // it. Narrowing the mask first means the socket never exists wider than
    // `mode`; the call below only ever adds back what the mask denied.
    let previous = masked_to(bind_mask(mode));
    let bound = std::os::unix::net::UnixListener::bind(path);
    masked_to(previous);
    let listener = bound.map_err(|error| {
        format!(
            "could not listen on `{}`: {error}; a path that already exists is not reused, so \
             remove a socket no server holds before starting this one",
            path.display()
        )
    })?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).map_err(|error| {
        format!(
            "`{}` was bound and `[server] socket_mode` could not be put on it: {error}",
            path.display()
        )
    })?;
    longest_accept_queue(listener.as_raw_fd())
        .map_err(|error| format!("could not listen on `{}`: {error}", path.display()))?;
    Ok(Socket::Unix(listener))
}

/// The file-creation mask a socket with `mode` is bound under.
///
/// The mask is the whole process's, so another thread may create a file while
/// it is set. It denies the group and every other account all rights, whatever
/// `mode` gives them, so such a file is open to no other account. The socket
/// gets those rights from the `set_permissions` after the bind.
#[cfg(unix)]
fn bind_mask(mode: u32) -> libc::mode_t {
    libc::mode_t::try_from(0o077 | (0o777 & !mode)).unwrap_or(0o777)
}

/// Gives the listening socket `fd` the longest accept queue the kernel allows
/// (`rule:http-server/the-accept-fan-out-is-one-worker-per-core`).
///
/// `std` listens on a TCP socket with a queue of 128. Connections past the
/// queue are not refused: the kernel drops their handshakes, and each client
/// tries again a second later. The server sees none of it, so it answers no
/// `503` and writes no record.
///
/// A second `listen` on a listening socket changes its queue length and
/// nothing else. The kernel caps the length asked for at its own limit, which
/// is `net.core.somaxconn` on Linux and `kern.ipc.somaxconn` on macOS, so the
/// operator's setting is the bound.
///
/// **What it spends:** one system call per listener at boot. A queued
/// connection is kernel memory, bounded by that limit.
///
/// # Errors
///
/// The platform's, for a descriptor that is not a listening socket.
#[cfg(unix)]
#[allow(
    unsafe_code,
    reason = "`listen` is the only call that sets a socket's queue length, and `std` has no way \
              to pass one. It takes two integers and reads no memory of the caller's."
)]
fn longest_accept_queue(fd: std::os::fd::RawFd) -> std::io::Result<()> {
    // SAFETY: `fd` is a socket the caller holds open for the length of the call.
    if unsafe { libc::listen(fd, libc::c_int::MAX) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// Puts `mask` on this process's file-creation mask, answering the one it
/// replaced.
///
/// The only call that can bound the mode a `bind` *creates*. Correcting it
/// afterwards leaves the window [`bind_one`] explains. It touches nothing but
/// this process's own mask and cannot fail.
#[cfg(unix)]
#[allow(
    unsafe_code,
    reason = "`umask` is the only call that bounds the mode a socket is created with, and it \
              reads and writes one word of this process's own state"
)]
fn masked_to(mask: libc::mode_t) -> libc::mode_t {
    unsafe { libc::umask(mask) }
}

/// One entry bound. `mode` names a Unix-domain socket's permissions, and this
/// platform has no such socket to put them on — [`addresses`] has already
/// refused the whole set over any entry that asked for one, so the only entry
/// that reaches here is an address.
///
/// # Errors
///
/// [`bind_all`]'s, for this one entry.
#[cfg(windows)]
fn bind_one(entry: &Listen, _mode: u32) -> Result<Socket, String> {
    match entry {
        Listen::Tcp(addr) => std::net::TcpListener::bind(addr)
            .map(Socket::Tcp)
            .map_err(|error| format!("could not listen on {addr}: {error}")),
        Listen::Unix(path) => Err(format!(
            "`{}` is a Unix-domain socket, and this platform has no listener for one",
            path.display()
        )),
    }
}

/// One row of handles per worker: every socket the boot bound, duplicated once
/// for each core that will accept on it.
///
/// A duplicate is the same socket — [`Socket::try_clone`] — so
/// the cores share one accept queue per listener and a connection goes to
/// whichever of them reaches it first, which is
/// `rule:http-server/the-accept-fan-out-is-one-worker-per-core`'s first
/// sentence rather than a core handing work on. Taken here, before any worker
/// exists, so a platform that refuses is a start that fails rather than a core
/// quietly missing a listener.
///
/// # Errors
///
/// The platform's, for the first handle it will not duplicate.
fn handles_for(bound: &[Socket], workers: usize) -> std::io::Result<Vec<Vec<Socket>>> {
    (0..workers)
        .map(|_| {
            bound
                .iter()
                .map(Socket::try_clone)
                .collect::<std::io::Result<Vec<_>>>()
        })
        .collect()
}

/// The exporter's listener, where `[metrics]` asks for one.
///
/// `None` covers every way of not asking — no `[metrics]` block, `exporter =
/// false`, and an `otlp` exporter, which pushes and is never scraped — and is
/// the reading `rule:observability/the-exporter-is-a-feature-and-core-metrics-is-not`
/// wants: a deployment that configured no scrape endpoint opens no port.
///
/// **A `prometheus` exporter with no `listen` is refused rather than defaulted.**
/// The address a scrape arrives at decides who on the network can read this
/// process's series, and picking one on an operator's behalf is
/// `rule:http-server/an-unsafe-or-unbounded-default-is-a-defect`'s unsafe
/// default: the tree would open a port nobody wrote down. `nvs.toml`'s own
/// commented line is the one to uncomment.
///
/// **A build without the `exporter` feature refuses either protocol here**, which
/// is [`exporter_not_built`]'s sentence: a tree that configured an exporter has
/// asked this process for something it has no code for, and answering by serving
/// nothing would leave an operator watching a collector that never fills. It is
/// the one refusal this function makes before reading `listen` at all.
///
/// # Errors
///
/// The refusal as one line: an exporter this build cannot run, an exporter with
/// nowhere to answer, an address that does not resolve, or the platform's own on
/// the bind.
fn scrape_socket(config: &nvs_config::Config) -> Result<Option<Socket>, String> {
    scrape_address(config)?.map(scrape_bound).transpose()
}

/// The address [`scrape_socket`] binds, resolved and not yet bound — what a
/// reload compares with the address a running scrape listener is on, so an
/// unchanged `[metrics] listen` is never bound a second time.
///
/// # Errors
///
/// [`scrape_socket`]'s, except the bind.
fn scrape_address(config: &nvs_config::Config) -> Result<Option<SocketAddr>, String> {
    let Some(metering) = nvs_config::Metering::of(config) else {
        return Ok(None);
    };
    if let Some(refusal) =
        exporter_not_built(metering.exporter, "[metrics]", cfg!(feature = "exporter"))
    {
        return Err(refusal);
    }
    if metering.exporter != nvs_config::Exporter::Prometheus {
        return Ok(None);
    }
    let written = config
        .metrics
        .as_ref()
        .and_then(|metrics| metrics.listen.as_deref())
        .ok_or_else(|| {
            "`[metrics] exporter` is `prometheus` and `[metrics] listen` names no address, so a \
             scrape would have nowhere to arrive: write one, or `exporter = false`"
                .to_owned()
        })?;
    let address = written
        .to_socket_addrs()
        .map_err(|error| {
            format!("`[metrics] listen` names `{written}`, which does not resolve: {error}")
        })?
        .next()
        .ok_or_else(|| {
            format!("`[metrics] listen` names `{written}`, which resolves to no address at all")
        })?;
    Ok(Some(address))
}

/// The scrape listener on `address`.
///
/// The same bind every `[server] listen` entry takes, so a refusal reads the
/// same way whichever socket it was. The mode is the Unix-domain one and this
/// entry is always a port: a scrape endpoint is read by a collector on the
/// network.
///
/// # Errors
///
/// The platform's own, on the bind.
fn scrape_bound(address: SocketAddr) -> Result<Socket, String> {
    Ok(bind_all(&[Listen::Tcp(address)], 0o660)?.swap_remove(0))
}

/// The collector `[trace]` asks this process to push to, as written, or `None`
/// where it asks for nothing.
///
/// The sibling of [`scrape_socket`] on the other block, and the asymmetry
/// between them is `rule:observability/metrics-and-trace-blocks-are-system`'s: a scrape is answered at an address this process binds,
/// while a trace is pushed to one it dials, so what comes back here is a URL and
/// not a socket. Parsing and resolving it is `nvs_server::otlp::Endpoint`'s,
/// which is why this returns the written text — the type that holds a resolved
/// endpoint is behind the `exporter` feature and the refusals below are owed by
/// every build.
///
/// **An `otlp` exporter with no `endpoint` is refused rather than defaulted**,
/// for the reason a `prometheus` exporter with no `listen` is: a default here
/// would be an address nobody wrote down, and the failure it produces is silence
/// rather than an error
/// (`rule:http-server/an-unsafe-or-unbounded-default-is-a-defect`).
///
/// # Errors
///
/// The refusal as one line: an exporter this build cannot run, or one with
/// nowhere to push to.
fn trace_collector(config: &nvs_config::Config) -> Result<Option<String>, String> {
    let Some(tracing) = nvs_config::Tracing::of(config) else {
        return Ok(None);
    };
    if let Some(refusal) =
        exporter_not_built(tracing.exporter, "[trace]", cfg!(feature = "exporter"))
    {
        return Err(refusal);
    }
    // `[trace]` takes only a push, so there is no second protocol to fall
    // through to here — but the roster is the config crate's and this match is
    // what keeps a word it adds later from being read as `otlp`.
    if tracing.exporter != nvs_config::Exporter::Otlp {
        return Ok(None);
    }
    let written = tracing.endpoint.ok_or_else(|| {
        "`[trace] exporter` is `otlp` and `[trace] endpoint` names no collector, so a span would \
         have nowhere to go: write one, as `http://127.0.0.1:4318`, or `exporter = false`"
            .to_owned()
    })?;
    Ok(Some(written.to_owned()))
}

/// The collector `[metrics]` asks this process to push its registry to, as
/// written, or `None` where it asks for nothing.
///
/// The other half of [`scrape_socket`]'s block, and the pair of them is what
/// makes `[metrics]` the one block that takes both protocols
/// (`rule:observability/metrics-and-trace-blocks-are-system`): a tree writing
/// `prometheus` binds a socket there and a tree writing `otlp` dials a
/// collector here, and neither function answers anything for the protocol the
/// other one owns.
///
/// **An `otlp` exporter with no `endpoint` is refused rather than defaulted**,
/// which is [`trace_collector`]'s sentence over the other block and holds for
/// its reason: the failure a default produces here is silence
/// (`rule:http-server/an-unsafe-or-unbounded-default-is-a-defect`).
///
/// # Errors
///
/// The refusal as one line: an exporter this build cannot run, or one with
/// nowhere to push to.
fn metrics_collector(config: &nvs_config::Config) -> Result<Option<String>, String> {
    let Some(metering) = nvs_config::Metering::of(config) else {
        return Ok(None);
    };
    if let Some(refusal) =
        exporter_not_built(metering.exporter, "[metrics]", cfg!(feature = "exporter"))
    {
        return Err(refusal);
    }
    if metering.exporter != nvs_config::Exporter::Otlp {
        return Ok(None);
    }
    config
        .metrics
        .as_ref()
        .and_then(|metrics| metrics.endpoint.clone())
        .ok_or_else(|| {
            "`[metrics] exporter` is `otlp` and `[metrics] endpoint` names no collector, so a \
             series would have nowhere to go: write one, as `http://127.0.0.1:4318`, or \
             `exporter = false`"
                .to_owned()
        })
        .map(Some)
}

/// What a build carrying no exporter owes a tree that configured one, or `None`.
///
/// `built` is `cfg!(feature = "exporter")` at both call sites, and a parameter
/// rather than a `#[cfg]` in this body so that the sentence an operator reads is
/// written once and asserted in the same build everything else here is tested in.
/// `block` is the one written it — `[metrics]` or `[trace]` — because the two
/// blocks share this refusal and an operator is owed the name of the one they
/// wrote.
///
/// `None` is every build that has the feature, and — because
/// `nvs_config::Metering::of` already answers `None` for all three ways of writing
/// `exporter = false` — every tree that asked for nothing. So the refusal is owed
/// exactly where an operator wrote a protocol that this binary cannot speak, which
/// is what `rule:observability/the-exporter-is-a-feature-and-core-metrics-is-not`
/// asks a featureless build to say rather than start quietly without it.
fn exporter_not_built(asked: nvs_config::Exporter, block: &str, built: bool) -> Option<String> {
    if built {
        return None;
    }
    let protocol = match asked {
        nvs_config::Exporter::Prometheus => "prometheus",
        nvs_config::Exporter::Otlp => "otlp",
    };
    Some(format!(
        "`{block} exporter` is `{protocol}` and this `nvs` was built without the `exporter` \
         feature, so it can neither serve a scrape nor push to a collector: run a build that has \
         the feature, or write `exporter = false`"
    ))
}

/// One configuration refusal, rendered with the line it came from.
fn report(diagnostic: nvs_diagnostics::Diagnostic, sources: &SourceMap) -> ExitCode {
    let mut diags = Diagnostics::new();
    diags.report(diagnostic);
    crate::render_diagnostics(&mut diags, sources);
    ExitCode::FAILURE
}

#[cfg(test)]
mod tests {
    use super::{
        Compiler, Ctx, Inbound, Isolate, Listen, Mounted, NoTable, Notify, Output, OutputSink,
        Socket, SocketAddr, TaskRoot, Unserved, Value, addresses, at_mount_origin, bind_all,
        compiled_under, exporter_not_built, fall_back_to, fired_line, forgot_its_proxies,
        handles_for, listening, one_mount, scrape_socket, sweep_orphans, table_for, threw_line,
        trace_collector, workers_for,
    };
    use std::cell::Cell;
    use std::collections::BTreeMap;
    use std::io::{Read, Write};
    use std::num::NonZeroUsize;
    use std::ops::ControlFlow;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    fn tcp(written: &str) -> Listen {
        Listen::Tcp(written.parse::<SocketAddr>().expect("a literal address"))
    }

    /// A tree whose `[queue]` names a SQLite file converged to the queue's own
    /// schema, which is a block that needs no server to be reachable and is what
    /// `nvs queue migrate` leaves behind. The boot does open it: arming asks what
    /// the storage holds before it starts a worker, and a file holding nothing is
    /// [`queue_over_bare_sqlite`] and a refusal.
    fn queue_over_sqlite(workers: u32, name: &str) -> (nvs_repo::Scratch, String) {
        let (dir, written) = queue_over_bare_sqlite(workers, name);
        let config = config_of(&written);
        let block = config.db.get("jobs").expect("the block this case writes");
        let mut conn = crate::schema::open("jobs", block, nvs_db::Driver::Sqlite)
            .expect("a SQLite path opens where the process stands");
        let have = nvs_db::direct::schema_of(&mut conn).expect("an empty file introspects");
        let plan = nvs_db::diff(
            &nvs_stdlib::queue::schema(),
            &have,
            nvs_db::Dialect::of(conn.driver()),
        );
        for step in plan.runnable() {
            for sql in step.sql() {
                nvs_db::direct::run(&mut conn, sql).expect("the queue's own DDL on an empty file");
            }
        }
        (dir, written)
    }

    /// Text from outside stays inside the line of the scheduled entry that returned or threw it.
    #[test]
    fn a_scheduled_entry_writes_one_line_whatever_its_text_is() {
        let text = "x\nerror: forged\r\u{1b}[2J";
        for line in [
            fired_line("nightly", 0, text),
            threw_line("nightly", "RuntimeError", text),
        ] {
            assert!(!line.contains(char::is_control), "{line:?}");
            assert!(line.contains(r"x\nerror: forged\r\u{1b}[2J"), "{line:?}");
        }
        assert_eq!(
            fired_line("nightly", 3, ""),
            "note: the scheduled entry `nightly` ran, 3 byte(s) of output"
        );
    }

    /// The same tree over a file nothing has migrated: a SQLite path holding no
    /// table at all, which is the deployment a boot refuses to serve.
    ///
    /// The file sits in a fresh scratch directory, so what the boot introspects
    /// is what this case wrote and never what an earlier run of it left behind.
    /// The case keeps the guard for as long as it reads the file. A TOML
    /// literal string, because a Windows path is backslashes and a basic string
    /// would read them as escapes.
    fn queue_over_bare_sqlite(workers: u32, name: &str) -> (nvs_repo::Scratch, String) {
        let dir = nvs_repo::scratch(&format!("serve-{name}"));
        let written = format!(
            "[db.jobs]\ndriver = 'sqlite'\npath = '{}'\n\n[queue]\nconnection = 'jobs'\nworkers = \
             {workers}\n",
            dir.join("queue.db").display()
        );
        (dir, written)
    }

    /// The typed tree one written block deserializes into — the boot reads a
    /// `Config` and this command's own resolution needs a file on disk, which a
    /// case about one key should not have to lay out.
    fn config_of(written: &str) -> nvs_config::Config {
        written
            .parse::<toml::Table>()
            .expect("the case writes valid TOML")
            .try_into()
            .expect("the case writes a block this tree has")
    }

    /// A `scope = "fleet"` entry is armed exactly when this host has a lease to
    /// hold it with, which is the whole of the seam `nvs_server::schedule`'s
    /// module doc § *Where a `fleet` entry's lease comes from* describes, seen
    /// from the one crate that can close it.
    ///
    /// The same tree is armed twice — once with the lease this command builds
    /// from `[cache.shared]`, once with the [`None`] that was the only answer
    /// before it existed — because the feature is the *difference*: an entry
    /// that arms either way would prove nothing about the lease, and the note
    /// the second one writes is
    /// `rule:config/a-fleet-entry-fires-at-most-once-under-a-lease`'s refusal to
    /// fire on each host's own clock.
    ///
    /// The lease is then asked the question the ticker asks, against the store
    /// itself: a key is taken once and refused the second time. Skipped where
    /// `tests/db/compose.yaml`'s `redis` is not running, since a set-if-absent
    /// is the server's semantics and nothing here stands in for it. The store's
    /// timeout is a minute, so a store slowed by a loaded machine still answers.
    #[test]
    fn serve_arms_a_fleet_entry_when_the_shared_tier_can_take_a_lease() {
        let config = config_of(
            "[cache.shared]\nurl = 'redis://127.0.0.1:16379'\ntimeout = '60s'\n\n[[schedule]]\nname = \
             'fleet-case'\ncron = '0 3 * * *'\nscript = 'jobs/report.nvs'\nscope = 'fleet'\n",
        );
        let Some(lease) = super::fleet_lease(&config) else {
            eprintln!(
                "serve_arms_a_fleet_entry_when_the_shared_tier_can_take_a_lease asserted \
                 nothing: `docker compose -f tests/db/compose.yaml up -d --wait redis` starts \
                 the store it is written against"
            );
            return;
        };

        let mut notes: Vec<String> = Vec::new();
        let armed = nvs_server::arm(
            &config.schedule,
            &super::ZonedDateTime::now(),
            Some(&lease as &dyn nvs_server::Leases),
            |note| notes.push(note.to_owned()),
        );
        assert_eq!(
            armed.len(),
            1,
            "a fleet entry is armed when this host can hold its lease: {notes:?}"
        );
        assert!(
            notes.is_empty(),
            "an armed entry is not also refused: {notes:?}"
        );

        let unarmed = nvs_server::arm(
            &config.schedule,
            &super::ZonedDateTime::now(),
            None,
            |note| {
                notes.push(note.to_owned());
            },
        );
        assert!(
            unarmed.is_empty(),
            "with no lease to hold, the same entry is left unarmed"
        );
        assert_eq!(notes.len(), 1, "and it is named once: {notes:?}");

        let key = format!("serve-arms-{}", std::process::id());
        // Long enough that the renewal below cannot find the key expired on a
        // loaded machine: this case is about who holds the key, not its expiry.
        let held = std::time::Duration::from_secs(30);
        assert!(
            nvs_server::Leases::take(&lease, &key, held),
            "the lease this command built reaches the store and takes a key"
        );
        assert!(
            !nvs_server::Leases::take(&lease, &key, held),
            "and the store, not this process, is what refuses the second asker"
        );
        assert!(
            nvs_server::Leases::renew(&lease, &key, held),
            "and the renewal a fire runs on its own task holds the key this process took"
        );
    }

    /// A unit for a fire to be handed, so that a case about the configuration a
    /// fire runs under does not also need a compiler. It answers every path,
    /// which is what makes it usable as the control below: whether a fire got an
    /// isolate is then entirely a question of which side of `script.spawn` the
    /// entry's path fell on, since the door is asked before any resolver is
    /// (`nvs_runtime::script::resolve`).
    #[derive(Debug)]
    struct Compiles;

    impl nvs_runtime::script::Resolver for Compiles {
        fn resolve(&self, _path: &str) -> Result<nvs_runtime::script::Prepared, String> {
            let program: nvs_runtime::script::Program = Box::new(|_ctx, _args| Value::null());
            Ok(program.into())
        }
    }

    /// A unit whose program writes down the args it was started with, as
    /// `name=<name> on=<on>`, and returns `null`.
    ///
    /// The args are read inside the run, so the case checks the value the
    /// script itself receives.
    #[derive(Debug, Default)]
    struct ReadsArgs {
        read: Arc<parking_lot::Mutex<Vec<String>>>,
    }

    impl nvs_runtime::script::Resolver for ReadsArgs {
        fn resolve(&self, _path: &str) -> Result<nvs_runtime::script::Prepared, String> {
            let read = Arc::clone(&self.read);
            let program: nvs_runtime::script::Program = Box::new(move |_ctx, args| {
                let field = |key: &[u8]| {
                    args.as_array()
                        .and_then(|map| map.get(key))
                        .and_then(|value| value.as_text().map(str::to_owned))
                        .unwrap_or_else(|| "<missing>".to_owned())
                };
                let line = format!("name={} on={}", field(b"name"), field(b"on"));
                read.lock().push(line);
                Value::null()
            });
            Ok(program.into())
        }
    }

    /// `rule:config/an-entry-runs-on-a-server-event`: every scheduled run reads
    /// one map from `Core\Script::arguments()`, with the entry's `name` and what it
    /// ran for under `on`. A cron run reads `"cron"`, and an event run reads the
    /// event's word.
    #[test]
    fn every_scheduled_run_reads_one_map_from_its_args() {
        let (_dir, root, script) = scheduled_script("fire-args");
        let granted = firing(&script, Some(&root));
        let mut written = config_of(&granted).schedule;
        written.push(nvs_config::tree::Schedule {
            name: Some("warm-up".to_owned()),
            cron: None,
            on: Some("start".to_owned()),
            ..written[0].clone()
        });
        let armed = nvs_server::arm(&written, &super::ZonedDateTime::now(), None, |note| {
            panic!("both entries are `scope = \"host\"` and need no lease: {note}")
        });
        assert_eq!(
            armed.len(),
            2,
            "the case armed a cron entry and a start entry"
        );

        let reads = ReadsArgs::default();
        let fires = super::Scheduled {
            current: holding(&granted),
            listed: Rc::default(),
        };
        let runs = [
            (armed[0].clone(), nvs_server::Fired::Cron),
            (
                armed[1].clone(),
                nvs_server::Fired::On(nvs_config::schedule::Event::Start),
            ),
        ];
        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        let done = Rc::new(Cell::new(0_usize));
        for (entry, fired) in runs {
            let fires = super::Scheduled {
                current: Arc::clone(&fires.current),
                listed: Rc::default(),
            };
            let reads = ReadsArgs {
                read: Arc::clone(&reads.read),
            };
            let done = Rc::clone(&done);
            sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |ctx| {
                let isolate = nvs_runtime::script::scoped(&reads, || {
                    nvs_server::Fires::isolate(&fires, &entry, fired, ctx)
                })
                .expect("the deployment grants `script.spawn` over the script");
                let ran = isolate.run(ctx).expect("the args map crosses");
                assert!(ran.ok, "the run ended in {:?}", ran.error);
                done.set(done.get() + 1);
            });
        }
        nvs_host::run_until_idle(&mut sched).expect("the loop failed");

        assert_eq!(done.get(), 2, "both runs ended");
        assert_eq!(
            reads.read.lock().as_slice(),
            ["name=nightly on=cron", "name=warm-up on=start"],
            "each run reads its entry's name and what it ran for from one map"
        );
    }

    /// A deployment whose one entry fires `script` under a `[limits] memory`
    /// ceiling, granting `script.spawn` over `over` and nothing else, or
    /// writing it empty where there is no `over`.
    fn firing(script: &std::path::Path, over: Option<&std::path::Path>) -> String {
        let grant = match over {
            Some(root) => format!("[capabilities]\nscript.spawn = ['{}']\n\n", root.display()),
            // Written empty: a script in its own app folder spawns with no line.
            None => "[capabilities]\nscript.spawn = []\n\n".to_owned(),
        };
        format!(
            "[limits]\nmemory = '512M'\n\n{grant}[[schedule]]\nname = 'nightly'\ncron = '0 3 * * \
             *'\nscript = '{}'\nscope = 'host'\n",
            script.display()
        )
    }

    /// The written tree as a snapshot, with both halves filled: a directive is
    /// read off the table a boot kept and the typed tree is the view of it
    /// ([`nvs_config::Snapshot::table`]), so a case leaving one of them empty
    /// asserts against a deployment that configured nothing.
    fn tree_of(written: &str) -> nvs_config::Snapshot {
        nvs_config::Snapshot {
            config: config_of(written),
            table: written.parse().expect("the case writes valid TOML"),
            ..Default::default()
        }
    }

    /// One tree in the holder a reload publishes into, which is what a core hands
    /// its ticker.
    fn holding(written: &str) -> Arc<nvs_config::Current> {
        Arc::new(nvs_config::Current::new(Arc::new(tree_of(written))))
    }

    /// A scratch directory of this case's own, with one script in it for an
    /// entry to name. The case keeps the guard for as long as it fires.
    ///
    /// The directory is also returned canonical. A resolve canonicalizes every
    /// `script.spawn` root it reads, and [`nvs_config::tree::Capabilities::allows`]
    /// compares the canonical script path against those roots. [`tree_of`] runs
    /// no resolve, so the case writes the root in the form a resolve would have
    /// left it.
    fn scheduled_script(case: &str) -> (nvs_repo::Scratch, PathBuf, PathBuf) {
        let dir = nvs_repo::scratch(&format!("serve-{case}"));
        let root = nvs_config::trust::canonical(&dir).expect("the case's directory is there");
        let script = root.join("nightly.nvs");
        std::fs::write(&script, b"<?php\n").expect("the case writes its own script");
        (dir, root, script)
    }

    /// `rule:config/a-scheduled-run-is-a-root-isolate`'s two halves, which the
    /// ticker cannot supply and this crate can: a fire's budget is the
    /// deployment's `[limits]`, and its grants are the deployment's
    /// `[capabilities]`.
    ///
    /// The grant half is asserted as a **difference** rather than as a `Some`,
    /// because the same resolver answers both runs: the tree that wrote the grant
    /// gets an isolate and the tree that wrote none is refused at the door. A
    /// fire whose context held no configuration at all would look exactly like
    /// the second one, which is what this closes.
    #[test]
    fn a_scheduled_fire_runs_under_the_deployments_configuration() {
        let (_dir, root, script) = scheduled_script("fire-configured");
        let granted = firing(&script, Some(&root));
        let armed = nvs_server::arm(
            &config_of(&granted).schedule,
            &super::ZonedDateTime::now(),
            None,
            |note| panic!("a `scope = \"host\"` entry needs no lease and was not armed: {note}"),
        );
        assert_eq!(
            armed.len(),
            1,
            "the case wrote one entry for the ticker to hold"
        );

        let fires = super::Scheduled {
            current: holding(&granted),
            listed: Rc::default(),
        };
        let mut ctx = Ctx::new(OutputSink::Sink);
        // Uncapped at the start, so the ceiling read below can only be the
        // deployment's. A debug build arms the shipped default in `Ctx::new`,
        // so the case takes it off.
        ctx.set_memory_limit(0);
        let built = nvs_runtime::script::scoped(&Compiles, || {
            nvs_server::Fires::isolate(&fires, &armed[0], nvs_server::Fired::Cron, &mut ctx)
        });
        assert!(
            built.is_some(),
            "the fire's context did not carry the `script.spawn` grant its deployment wrote, so \
             the resolve was refused at the door"
        );
        // The written ceiling less the slice `rule:errors/on-limit` carves out of
        // it for the tier-1 handler, which is what ordinary execution is held to
        // and is bounded by a quarter of the ceiling
        // (`nvs_runtime::Ctx::refresh_limits`). Asserted as that band rather than
        // as one number, so the reserve's own size stays the runtime's to choose.
        let ceiling = 512 * 1024 * 1024;
        let held = ctx.memory_limit();
        assert!(
            held > 0 && held <= ceiling && ceiling - held <= ceiling / 4,
            "a fire is charged against the deployment's `[limits] memory = '512M'`, and this one \
             was held to {held} byte(s)"
        );

        let ungranted = super::Scheduled {
            current: holding(&firing(&script, None)),
            listed: Rc::default(),
        };
        let mut ctx = Ctx::new(OutputSink::Sink);
        let refused = nvs_runtime::script::scoped(&Compiles, || {
            nvs_server::Fires::isolate(&ungranted, &armed[0], nvs_server::Fired::Cron, &mut ctx)
        });
        assert!(
            refused.is_none(),
            "the same entry under a deployment granting no `script.spawn` still reached a resolver"
        );
    }

    /// The tree a fire runs under is the published one, which is
    /// `rule:config/an-edit-reaches-the-next-request-without-a-restart` read for
    /// a fire: the ticker holds its [`super::Scheduled`] for as long as the
    /// process runs, so a snapshot cloned into it at boot would outlive every
    /// reload.
    ///
    /// The entry is the same one on both sides of the publish, because the
    /// roster is re-armed by the ticker and not by [`super::Scheduled`]:
    /// `live_config.rs`'s `a_changed_schedule_roster_is_armed_from_the_next_tick`
    /// is where a reload that changes the roster is proved.
    #[test]
    fn a_fire_reads_the_published_tree_and_not_the_one_its_ticker_was_armed_on() {
        let (_dir, root, script) = scheduled_script("fire-reloaded");
        let booted = firing(&script, None);
        let armed = nvs_server::arm(
            &config_of(&booted).schedule,
            &super::ZonedDateTime::now(),
            None,
            |note| panic!("a `scope = \"host\"` entry needs no lease and was not armed: {note}"),
        );
        let fires = super::Scheduled {
            current: holding(&booted),
            listed: Rc::default(),
        };

        let mut ctx = Ctx::new(OutputSink::Sink);
        let before = nvs_runtime::script::scoped(&Compiles, || {
            nvs_server::Fires::isolate(&fires, &armed[0], nvs_server::Fired::Cron, &mut ctx)
        });
        assert!(
            before.is_none(),
            "the boot tree granted no `script.spawn`, so this fire had nothing to run"
        );

        fires
            .current
            .publish(tree_of(&firing(&script, Some(&root))))
            .expect("the case publishes a tree that changes no `Boot` key");

        let mut ctx = Ctx::new(OutputSink::Sink);
        let after = nvs_runtime::script::scoped(&Compiles, || {
            nvs_server::Fires::isolate(&fires, &armed[0], nvs_server::Fired::Cron, &mut ctx)
        });
        assert!(
            after.is_some(),
            "the next fire after a reload ran under the tree the boot resolved rather than the \
             one the reload published"
        );
    }

    /// A fire runs under the snapshot the `[[app]]` blocks matching its own
    /// script fold to (`rule:config/a-scheduled-run-is-a-root-isolate`), out of
    /// the publish the holder serves.
    ///
    /// Two entries under one tree that grants `script.spawn` over both scripts:
    /// the script whose block narrows `[app.limits] memory` gets an isolate held
    /// to that block's budget, and the script whose block narrows `script.spawn`
    /// to the other directory is refused at the door. A fire run under the
    /// host's snapshot runs both at the global `512M`.
    #[test]
    fn a_scheduled_script_runs_under_its_own_app_blocks() {
        let dir = nvs_repo::scratch_private("serve-fire-app-blocks");
        let root = nvs_config::trust::canonical(&dir).expect("the case's directory is there");
        for script in ["jobs/nightly.nvs", "other/nightly.nvs"] {
            let path = root.join(script);
            std::fs::create_dir_all(path.parent().expect("a script in the case's directory"))
                .expect("a scratch directory of this case's own");
            std::fs::write(&path, b"<?php\n").expect("the case writes its own script");
        }
        let toml = root.join("nvs.toml");
        let jobs = root.join("jobs");
        std::fs::write(
            &toml,
            format!(
                "[limits]\nmemory = '512M'\n\n[capabilities]\nscript.spawn = ['{}']\n\n\
                 [[schedule]]\nname = 'granted'\ncron = '0 3 * * *'\nscript = \
                 'jobs/nightly.nvs'\nscope = 'host'\n\n\
                 [[schedule]]\nname = 'ungranted'\ncron = '0 3 * * *'\nscript = \
                 'other/nightly.nvs'\nscope = 'host'\n\n\
                 [[app]]\nroot = 'jobs'\n\n[app.limits]\nmemory = '256M'\n\n\
                 [[app]]\nroot = 'other'\n\n[app.capabilities]\nscript.spawn = ['{}']\n",
                root.display(),
                jobs.display()
            ),
        )
        .expect("a tree of this case's own");
        let mut sources = nvs_diagnostics::SourceMap::new();
        let ((host, blocks, _), _) = crate::config::boot_set(
            std::slice::from_ref(&toml),
            &mut sources,
            crate::config::Init::Never,
        )
        .expect("the tree this case wrote resolves");
        let armed = nvs_server::arm(
            &host.config.schedule,
            &super::ZonedDateTime::now(),
            None,
            |note| panic!("a `scope = \"host\"` entry needs no lease and was not armed: {note}"),
        );
        let named = |name: &str| {
            armed
                .iter()
                .find(|entry| entry.name() == name)
                .unwrap_or_else(|| panic!("the case wrote an entry named `{name}`"))
        };
        let published = nvs_config::Published::new(host, blocks, &[], &crate::config::LocalFiles)
            .expect("the case's one block folds");
        let fires = super::Scheduled {
            current: Arc::new(nvs_config::Current::of(published)),
            listed: Rc::default(),
        };

        let mut ctx = Ctx::new(OutputSink::Sink);
        let built = nvs_runtime::script::scoped(&Compiles, || {
            nvs_server::Fires::isolate(&fires, named("granted"), nvs_server::Fired::Cron, &mut ctx)
        });
        assert!(
            built.is_some(),
            "the fire did not carry the `script.spawn` grant its deployment wrote"
        );
        // The block's ceiling less the tier-1 handler's reserve, as the
        // deployment-wide case above bands it.
        let ceiling = 256 * 1024 * 1024;
        let held = ctx.memory_limit();
        assert!(
            held > 0 && held <= ceiling && ceiling - held <= ceiling / 4,
            "a fire is charged against its script's `[app.limits] memory = '256M'`, and this one \
             was held to {held} byte(s)"
        );

        let mut ctx = Ctx::new(OutputSink::Sink);
        let refused = nvs_runtime::script::scoped(&Compiles, || {
            nvs_server::Fires::isolate(
                &fires,
                named("ungranted"),
                nvs_server::Fired::Cron,
                &mut ctx,
            )
        });
        assert!(
            refused.is_none(),
            "a script whose own block narrows `script.spawn` away from it ran under the host's grant"
        );
    }

    /// `rule:core-classes/temporary-directory-orphan-sweep`'s boot sweep, asserted from both directions in one case
    /// because the sweep has exactly one way to be wrong in each.
    ///
    /// The dead owner's entry going is the feature. The live owner's entry
    /// **and its contents** staying is the invariant — an age rule, a looser
    /// name parse or a liveness question answered the wrong way round all
    /// delete a running process's directory out from under it, and the rule allows
    /// under-deleting and never the reverse. The operator's own directory is
    /// the third: this walk is over a root Novis owns, but it still does not
    /// touch a name it did not write.
    #[test]
    fn serve_boot_removes_a_dead_owners_entry_and_skips_a_live_one() {
        let root = nvs_repo::scratch("serve-sweep");
        // Above every platform's pid ceiling, so no process can be holding it
        // and the answer is not a race with anything this machine is running.
        let dead = root.join(format!("nvs-{}-0123456789abcdef", i32::MAX - 1));
        let live = root.join(format!("nvs-{}-0123456789abcdef", std::process::id()));
        let theirs = root.join("notes");
        for path in [&dead, &live, &theirs] {
            std::fs::create_dir_all(path).expect("the scratch root is writable");
        }
        let held = live.join("still-in-use");
        std::fs::write(&held, b"a live owner's file").expect("the case writes into its own entry");

        sweep_orphans(&config_of(&format!(
            "[io]\ntemp_root = '{}'\n",
            root.display()
        )));

        assert!(
            !dead.exists(),
            "the owner of {} is gone, so the boot reclaims it",
            dead.display()
        );
        assert!(
            held.is_file(),
            "this process is alive, so {} is untouchable — contents and all",
            live.display()
        );
        assert!(
            theirs.is_dir(),
            "a name this runtime never wrote is not the sweep's to delete: {}",
            theirs.display()
        );
    }

    /// `rule:http-server/the-server-block-is-boot-class`'s own sentence, in
    /// both directions the flags have and the one refusal between them —
    /// unchanged by the fan-out, which is the half this case exists to hold.
    ///
    /// `--listen` replaces the configured set whole rather than merging into
    /// it, which is what overriding an array with one spelling means; it is
    /// asserted against a set that is nothing like it and longer than it, so a
    /// reading that kept the entries the flag did not mention would fail here.
    /// `--port` is the last word for its own key alone, so every entry keeps
    /// the host the file chose — the half a flag replacing whole addresses
    /// would get wrong, since a deployment listening on every interface still
    /// is one after it. And the two conflict at the command line, so there is
    /// never a set the two of them would have to be merged into.
    // covers: tools:server/nvs-serve
    #[test]
    fn listen_and_port_flags_still_override_the_file_and_still_conflict() {
        use clap::Parser as _;

        let configured = vec![tcp("0.0.0.0:80"), tcp("127.0.0.1:8000")];
        assert_eq!(
            addresses(&configured, Some("127.0.0.1:9001"), None).expect("a literal address"),
            vec![tcp("127.0.0.1:9001")]
        );
        assert!(addresses(&configured, Some("localhost:9001"), None).is_err());
        assert_eq!(
            addresses(&configured, None, Some(9001)).expect("an address per entry"),
            vec![tcp("0.0.0.0:9001"), tcp("127.0.0.1:9001")]
        );
        assert_eq!(
            addresses(&configured, None, None).expect("the file's own set"),
            vec![tcp("0.0.0.0:80"), tcp("127.0.0.1:8000")]
        );

        assert!(
            crate::Cli::try_parse_from([
                "nvs",
                "serve",
                "app.nvs",
                "--listen",
                "127.0.0.1:9001",
                "--port",
                "9002",
            ])
            .is_err(),
            "two spellings of one address are refused rather than merged"
        );
        assert!(
            crate::Cli::try_parse_from(["nvs", "serve", "app.nvs", "--listen", "127.0.0.1:9001"])
                .is_ok(),
            "`--listen` alone is the last word"
        );
        assert!(
            crate::Cli::try_parse_from(["nvs", "serve", "app.nvs", "--port", "9002"]).is_ok(),
            "`--port` alone is the last word"
        );
    }

    /// `rule:http-server/the-accept-fan-out-is-one-worker-per-core`'s first
    /// sentence, from both of the ends it has: the set every entry resolves to,
    /// and the sockets that set leaves listening.
    ///
    /// The bind half is what a resolution answering three addresses and a boot
    /// binding the first of them would still pass without, so the case connects
    /// to each listener's own address — which no unbound port answers. Port `0`
    /// for each, so the platform picks three free ones and this case races
    /// nothing else on the machine running it.
    #[test]
    fn every_entry_of_server_listen_is_bound_rather_than_the_first() {
        let configured = vec![tcp("0.0.0.0:80"), tcp("127.0.0.1:8000"), tcp("[::1]:8100")];
        assert_eq!(
            addresses(&configured, None, None).expect("a literal set"),
            vec![tcp("0.0.0.0:80"), tcp("127.0.0.1:8000"), tcp("[::1]:8100"),]
        );

        let ephemeral = vec![tcp("127.0.0.1:0"), tcp("127.0.0.1:0"), tcp("127.0.0.1:0")];
        let wanted = addresses(&ephemeral, None, None).expect("three loopback entries");
        assert_eq!(wanted.len(), 3);
        let listeners = bind_all(&wanted, 0o660).expect("three free ports on the loopback");
        let mut answered = Vec::new();
        for listener in &listeners {
            let addr = listener.address();
            std::net::TcpStream::connect(addr)
                .unwrap_or_else(|error| panic!("nothing is listening on {addr}: {error}"));
            answered.push(addr);
        }
        answered.sort();
        answered.dedup();
        assert_eq!(answered.len(), 3, "three entries are three sockets");
    }

    /// `rule:http-server/the-accept-fan-out-is-one-worker-per-core`: a listener
    /// queues more connections than the standard library's 128 before anything
    /// accepts one. The case opens 256, or as many as the kernel's own limit
    /// where that is lower, and a kernel limited to 128 has nothing to show.
    /// A connection past the queue would wait for a handshake nobody answers,
    /// so each connect is bounded.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_listener_queues_more_connections_than_the_standard_librarys_128() {
        let limit: usize = std::fs::read_to_string("/proc/sys/net/core/somaxconn")
            .ok()
            .and_then(|text| text.trim().parse().ok())
            .expect("the kernel states its accept queue limit");
        let wanted = limit.min(256);
        let entry = Listen::Tcp("127.0.0.1:0".parse().expect("a loopback address"));
        let Socket::Tcp(listener) = super::bind_one(&entry, 0o660).expect("a free loopback port")
        else {
            panic!("a TCP entry bound a socket of another family");
        };
        let addr = listener.local_addr().expect("a bound address");
        // Nothing accepts, so every connection stays in the queue.
        let queued: Vec<_> = (0..wanted)
            .map(|connection| {
                std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(5)).unwrap_or_else(
                    |error| {
                        panic!(
                            "connection {connection} of {wanted} was not queued, under a kernel \
                             limit of {limit}: {error}"
                        )
                    },
                )
            })
            .collect();
        assert_eq!(queued.len(), wanted);
    }

    /// A socket bound by this case and given to [`super::passed`] as systemd
    /// gives one, with its address. The descriptor is the reader's from here.
    #[cfg(target_os = "linux")]
    fn passed_socket() -> (SocketAddr, std::os::fd::RawFd) {
        use std::os::fd::IntoRawFd as _;

        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free loopback port");
        let addr = listener.local_addr().expect("a bound address");
        (addr, listener.into_raw_fd())
    }

    /// `rule:packaging/the-generated-unit-is-hardened`'s socket activation: a
    /// socket systemd passed for a `listen` entry is that entry's socket, and
    /// nothing binds the address a second time.
    #[cfg(target_os = "linux")]
    #[test]
    fn adopting_a_socket_answers_on_its_listen_address() {
        use std::os::fd::AsRawFd as _;

        let (addr, fd) = passed_socket();
        let own = std::process::id().to_string();
        let passed = super::passed(Some(&own), Some("1"), std::process::id(), fd)
            .expect("one passed TCP socket");
        assert_eq!(passed.len(), 1);
        assert_eq!(passed[0].0, addr);

        let bound = super::bind_adopting(&[Listen::Tcp(addr)], 0o660, passed)
            .expect("the entry takes the passed socket");
        match &bound[..] {
            [Socket::Tcp(listener)] => assert_eq!(listener.as_raw_fd(), fd),
            other => panic!("not the one passed socket: {other:?}"),
        }
        std::net::TcpStream::connect(addr)
            .unwrap_or_else(|error| panic!("nothing is listening on {addr}: {error}"));
    }

    /// A passed socket on an address `[server] listen` does not list stops
    /// the start, and names that address.
    #[cfg(target_os = "linux")]
    #[test]
    fn adopting_a_socket_no_listen_entry_names_stops_the_start() {
        let (addr, fd) = passed_socket();
        let passed = super::passed(
            Some(&std::process::id().to_string()),
            Some("1"),
            std::process::id(),
            fd,
        )
        .expect("one passed TCP socket");
        let refusal = super::bind_adopting(&[tcp("127.0.0.1:0")], 0o660, passed)
            .expect_err("an address no entry names");
        assert_eq!(
            refusal,
            format!(
                "systemd passed a socket for `{addr}`, and `[server] listen` does not list that \
                 address"
            )
        );
    }

    /// Variables meant for another process take nothing: a `LISTEN_PID` that
    /// is not this process's, or none, leaves every descriptor where it is.
    #[cfg(target_os = "linux")]
    #[test]
    fn adopting_ignores_listen_fds_meant_for_another_process() {
        use std::os::fd::AsRawFd as _;

        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free loopback port");
        let own = std::process::id();
        let other = own.wrapping_add(1).to_string();
        for pid in [Some(other.as_str()), None, Some("not a pid")] {
            let passed =
                super::passed(pid, Some("1"), own, listener.as_raw_fd()).expect("nothing to read");
            assert!(passed.is_empty(), "{pid:?} took a socket");
        }
        // The descriptor is still open and still this case's.
        let addr = listener.local_addr().expect("the listener is still open");
        std::net::TcpStream::connect(addr)
            .unwrap_or_else(|error| panic!("nothing is listening on {addr}: {error}"));
    }

    /// `rule:http-server/the-accept-fan-out-is-one-worker-per-core`'s second
    /// half: the count is `[server] workers`, and every one of those workers
    /// holds its own handle on every socket the boot bound.
    ///
    /// Driven through `nvs_host::Worker` rather than asserted on the rows
    /// alone, because a handle that does not survive the move onto another
    /// thread is exactly the failure this shape exists to avoid: each worker
    /// answers with the addresses it can see from its own core, and they are
    /// the same sockets in the same order. The sockets outliving every worker
    /// is the other half — a row is a duplicate of the descriptor and not the
    /// only one, so a core that ends closes nothing for its neighbours.
    // covers: tools:server/nvs-serve
    #[test]
    fn one_worker_is_spawned_per_core_and_each_takes_its_own_listener_handle() {
        let configured = vec![tcp("127.0.0.1:0"), tcp("127.0.0.1:0")];
        let bound = bind_all(
            &addresses(&configured, None, None).expect("two loopback entries"),
            0o660,
        )
        .expect("two free ports on the loopback");
        let listening: Vec<SocketAddr> = bound.iter().map(Socket::address).collect();

        let workers = workers_for(&config_of("[server]\nworkers = 3\n"), &BTreeMap::new())
            .expect("a written count was refused");
        let rows = handles_for(&bound, workers).expect("a handle per socket per worker");
        assert_eq!(rows.len(), 3, "one row of handles per worker");

        let cpus = nvs_host::cpus();
        if cpus.is_empty() {
            // No `CpuId` to pin to is the one host `run` serves from this
            // thread instead, and there is no worker here to assert about.
            return;
        }
        let mut running = Vec::new();
        for (index, row) in rows.into_iter().enumerate() {
            let cpu = cpus[index % cpus.len()];
            running.push(
                nvs_host::Worker::spawn(cpu, move |_sched| {
                    row.iter().map(Socket::address).collect::<Vec<_>>()
                })
                .expect("the platform started a worker"),
            );
        }
        for worker in running {
            assert_eq!(
                worker.join().expect("a worker ended in a panic"),
                listening,
                "every worker sees every socket, in the order they were bound"
            );
        }
        for addr in &listening {
            std::net::TcpStream::connect(addr)
                .unwrap_or_else(|error| panic!("{addr} stopped listening: {error}"));
        }
    }

    /// A serving core offers itself as a placement destination as it starts,
    /// and a process that can reach one starts no core beside it.
    ///
    /// [`super::offer_this_core_for_placements`] is the line under test — what
    /// [`super::serve_on_worker`] does beside its accept loops, on the
    /// scheduler this command already turns — and the process's destination set
    /// is what it is observable through with no socket bound: a placement
    /// written on another core runs on the registered one, and
    /// [`nvs_host::worker::cores_started`] is unmoved by it. Both halves are
    /// `rule:concurrency/on-worker-runs-the-child-on-another-core`, whose
    /// destination under `nvs serve` is a sibling serving core and whose threads
    /// are the ones already serving.
    ///
    /// A detached drain rather than the process's bit, because what ends the
    /// receptionist here is the offer being withdrawn: the process's bit is one
    /// other cases in this binary begin, and a case resting on it would be
    /// answering a neighbour's drain.
    #[test]
    fn a_serving_core_registers_its_inbox_as_it_starts() {
        let cpus = nvs_host::cpus();
        if cpus.is_empty() {
            // No `CpuId` to pin to is the one host `run` serves from this
            // thread instead, and there is no serving core here to offer one.
            return;
        }
        let started = nvs_host::worker::cores_started();
        let ending = nvs_runtime::Drain::detached();
        let (up, arrived) = crossbeam_channel::unbounded();
        let serving = nvs_host::Worker::spawn(cpus[0], move |sched| {
            let _installed = nvs_host::reactor::install(
                nvs_host::Reactor::new().expect("the OS refused a poll"),
            );
            let registered = super::offer_this_core_for_placements(sched, &ending);
            up.send((std::thread::current().id(), registered))
                .expect("the test went away");
            // The serving loop's own end: a report with something still parked
            // is a turn to take, and `parked == 0` is this core being done.
            loop {
                let report = nvs_host::run_until_idle(sched).expect("the loop failed");
                if report.parked == 0 {
                    break;
                }
            }
        })
        .expect("the platform started a worker");
        let (receptionist, registered) = arrived
            .recv_timeout(Duration::from_secs(5))
            .expect("the serving core never registered its inbox");

        // The placing side is a core of its own, as it is for any placement:
        // `place` parks the task that asked, and a parked task needs a
        // scheduler and a reactor under it.
        let placer = nvs_host::Worker::spawn(cpus[cpus.len() - 1], |sched| {
            let _installed = nvs_host::reactor::install(
                nvs_host::Reactor::new().expect("the OS refused a poll"),
            );
            let answer: Rc<Cell<Option<std::thread::ThreadId>>> = Rc::new(Cell::new(None));
            let collected = Rc::clone(&answer);
            sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Worker, move |_| {
                if let nvs_host::worker::Answer::Value(ran_on) =
                    nvs_host::worker::place(|| std::thread::current().id())
                {
                    collected.set(Some(ran_on));
                }
            });
            loop {
                let report = nvs_host::run_until_idle(sched).expect("the loop failed");
                if report.parked == 0 {
                    break;
                }
            }
            answer.take()
        })
        .expect("the platform started a worker");

        let ran_on = placer
            .join()
            .expect("the placing core panicked")
            .expect("the placement never answered");
        assert_eq!(
            ran_on, receptionist,
            "a placement ran somewhere other than the serving core that offered itself"
        );
        assert_eq!(
            nvs_host::worker::cores_started(),
            started,
            "a process that could reach a serving core started one of its own anyway"
        );

        // Withdrawn from this thread, which the guard allows and is what ends
        // the receptionist: the inbox closes, its bell rings, and the serving
        // core's loop reaches `parked == 0`.
        drop(registered);
        serving
            .join()
            .expect("the serving core panicked, or never ended");
    }

    /// `rule:http-server/trusted-proxies-is-empty-and-empty-reads-nothing`'s
    /// boot `Warn` is for a production server with a written `[server]` block,
    /// an empty `trusted_proxies` and no listener another machine can reach —
    /// loopback, a Unix socket, or both — and any one of those facts being
    /// otherwise turns it off.
    // covers: tools:server/behind-a-proxy-trusted-proxies
    #[test]
    fn the_forgotten_proxies_warning_needs_every_one_of_its_four_facts() {
        let production = nvs_config::mode::PRODUCTION;
        let socket = Listen::Unix(PathBuf::from("/run/nvs.sock"));
        let unreachable = [
            vec![tcp("127.0.0.1:8000"), tcp("[::1]:8000")],
            vec![socket.clone()],
            vec![tcp("127.0.0.1:8000"), socket.clone()],
        ];
        for bound in &unreachable {
            assert!(
                forgot_its_proxies(true, true, production, bound),
                "no warning over {bound:?}"
            );
            assert!(
                !forgot_its_proxies(false, true, production, bound),
                "a server that trusts a proxy was warned over {bound:?}"
            );
            assert!(
                !forgot_its_proxies(true, false, production, bound),
                "a tree with no `[server]` block was warned over {bound:?}"
            );
            assert!(
                !forgot_its_proxies(true, true, nvs_config::mode::DEVELOPMENT, bound),
                "a development server was warned over {bound:?}"
            );
        }

        // One entry another machine can reach is a server that may have no
        // proxy in front of it at all.
        for bound in [
            vec![tcp("0.0.0.0:80")],
            vec![tcp("127.0.0.1:8000"), tcp("192.0.2.10:8000")],
            vec![socket, tcp("[::]:80")],
        ] {
            assert!(
                !forgot_its_proxies(true, true, production, &bound),
                "a reachable server was warned over {bound:?}"
            );
        }
    }

    /// `rule:http-server/a-unix-socket-listener` from both of the ends it
    /// has, which is one per platform: the entry is bound with `[server]
    /// socket_mode` on it where the rule admits a Unix socket, and the whole
    /// set is refused once where it does not.
    ///
    /// One case and not two, because the rule is one sentence with a platform
    /// in it and a case per leg would let the other leg's half rot unnoticed.
    /// The refusal half asserts *once* over two entries rather than a message
    /// per entry, since taking it in [`addresses`] is what makes a deployment
    /// mistake one report before any socket exists. The bind half asserts the
    /// mode on the socket the platform actually created and then connects to
    /// it, which is what a mode silently left at the umask's answer and a path
    /// that was created but never listened on would each fail. The flag is
    /// asserted on both legs, because a configuration a proxy should prefer
    /// must not fail to start with nothing to try.
    #[test]
    fn a_unix_socket_listen_entry_binds_with_its_mode_on_unix_and_is_refused_once_elsewhere() {
        #[cfg(windows)]
        {
            let configured = vec![
                tcp("127.0.0.1:8000"),
                Listen::Unix(PathBuf::from("/run/nvs.sock")),
                Listen::Unix(PathBuf::from("/run/nvs-admin.sock")),
            ];
            let refusal = addresses(&configured, None, None).expect_err("a socket was bound");
            assert!(
                refusal.contains("/run/nvs.sock") && refusal.contains("/run/nvs-admin.sock"),
                "one refusal names every entry it applies to: {refusal}"
            );
            assert_eq!(
                refusal.matches("no listener for one").count(),
                1,
                "one deployment mistake is one refusal: {refusal}"
            );
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;

            // The longer name is the one `nvs_repo::socket` checks against the limit.
            let (dir, admin) = nvs_repo::socket("nvs-admin.sock");
            let configured = vec![Listen::Unix(dir.join("nvs.sock")), Listen::Unix(admin)];
            let wanted = addresses(&configured, None, None).expect("two socket paths");
            assert_eq!(
                wanted, configured,
                "a socket path is admitted rather than refused on this platform"
            );
            for mode in [0o600, 0o640, 0o660, 0o666] {
                assert_eq!(
                    super::bind_mask(mode) & 0o077,
                    0o077,
                    "a file another thread creates during the bind of a {mode:o} socket is private"
                );
            }
            // Not `0660`, which is the default: a mode the case wrote is the
            // only one that can tell the directive being read apart from the
            // directive's absence happening to agree with it.
            let bound = bind_all(&wanted, 0o640).expect("two paths this account may create");
            for (socket, entry) in bound.iter().zip(&configured) {
                let Listen::Unix(path) = entry else {
                    unreachable!("the resolved set is socket paths alone")
                };
                assert_eq!(
                    std::fs::metadata(path)
                        .expect("a bound socket is a name on disk")
                        .permissions()
                        .mode()
                        & 0o777,
                    0o640,
                    "`{}` carries `[server] socket_mode` and not the umask's answer",
                    path.display()
                );
                assert_eq!(socket.named(), format!("unix:{}", path.display()));
                std::os::unix::net::UnixStream::connect(path).unwrap_or_else(|error| {
                    panic!("nothing is listening on `{}`: {error}", path.display())
                });
            }
        }
        assert_eq!(
            addresses(
                &[Listen::Unix(PathBuf::from("/run/nvs.sock"))],
                None,
                Some(8080)
            )
            .expect("the flag is the last word"),
            vec![tcp("127.0.0.1:8080")]
        );
    }

    /// `rule:http-server/the-accept-fan-out-is-one-worker-per-core`'s count, from every direction
    /// it has, because the key's whole content is which answer wins.
    ///
    /// The default is asserted against this machine's own parallelism rather than against a number
    /// the case picked, since a resolution that answered a constant such as `1` would pass against
    /// anything else. The written count is asserted **above** the machine's own
    /// as well as below it: a clamp against the box is exactly what the goal's § *Standing
    /// decisions* refuses, and only the high side can tell one from a bound that merely happens to
    /// agree. `0` is the one refusal, on `listen = []`'s reasoning reached from the other end.
    #[test]
    fn a_server_workers_key_bounds_the_count_and_defaults_to_available_parallelism() {
        let origins = BTreeMap::new();
        let machine = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
        for written in ["", "[server]\nlisten = [\"127.0.0.1:8000\"]\n"] {
            assert_eq!(
                workers_for(&config_of(written), &origins).expect("an unwritten count was refused"),
                machine,
                "for {written:?}"
            );
        }
        for count in [1, machine, machine + 7] {
            assert_eq!(
                workers_for(
                    &config_of(&format!("[server]\nworkers = {count}\n")),
                    &origins
                )
                .expect("a written count was refused"),
                count,
                "for {count}"
            );
        }
        let refused = workers_for(&config_of("[server]\nworkers = 0\n"), &origins)
            .expect_err("a server with no core to accept on was started");
        assert_eq!(refused.code, Some(nvs_diagnostics::code::E_NO_WORKERS));
    }

    /// How many requests one core serves in one arm of the measurement below.
    /// Enough that an arm lasts milliseconds rather than microseconds, since an
    /// arm shorter than the noise around it measures the noise, and no more than
    /// that, because the arm is paid for `ROUNDS` times on each side.
    const PER_CORE: usize = 400;

    /// The entry every request in that measurement runs, whose whole body is a
    /// bounded arithmetic loop: work a core does *itself*, with no syscall in it
    /// for the kernel to serialise the fleet on and nothing echoed for a sink to
    /// order. The loop's length is what puts one request far enough above the cost
    /// of spawning its task that an arm measures serving rather than scheduling.
    fn an_entry_that_costs_a_request() -> (nvs_repo::Scratch, PathBuf) {
        const SPINS: usize = 20_000;
        let dir = nvs_repo::scratch("serve-scale");
        let path = dir.join("entry.nvs");
        std::fs::write(
            &path,
            format!(
                "<?nvs\nint $total = 0;\nint $i = 0;\n\
                 while ($i < {SPINS}) {{ $total = $total + $i; $i = $i + 1; }}\n\
                 return $total;\n"
            ),
        )
        .expect("the entry is writable");
        (dir, path)
    }

    /// One arm: a worker pinned to each of `cpus`, each serving [`PER_CORE`]
    /// requests off the one shared compiler, and how long the fleet took over the
    /// requests **alone**. Every queue is spawned before the barrier and the
    /// clock starts after it, so [`nvs_host::Worker::spawn`] and the front end are
    /// outside what is timed, and the clock stops when the last worker's run
    /// returns, so the thread's exit is outside it too.
    ///
    /// A request here is what [`super::serve_on_worker`]'s handler does per
    /// request either side of `hyper`: the fleet's one `Arc<Compiler>` read for
    /// the unit, and that unit run as `rule:security/isolate-shares-nothing`'s
    /// isolate on this core's own scheduler.
    ///
    /// **Each worker serves one untimed batch first**, so the arm measures a
    /// warm core, which is what a server that has been up for a moment is. A
    /// fresh worker's stack pool is empty, every queued request's isolate is a
    /// child task that runs only after the whole queue has had its first turn,
    /// and so a cold arm maps a new stack for every request and unmaps them all
    /// when the thread exits. On Linux each of those `mmap`, `mprotect` and
    /// `munmap` calls takes the process's one address-space lock and flushes
    /// the TLB on every core the process runs on, so a cold arm measures four
    /// cores queueing on the kernel rather than four cores serving, and scaled
    /// barely past one. The warm batch leaves twice [`PER_CORE`] stacks in the
    /// pool, which has no cap here and keeps them all, so the timed batch maps
    /// none.
    ///
    /// The ratio does not rest on the pinning, which is a best effort the OS may
    /// refuse ([`nvs_host::Worker::pinned`]): a worker is one thread and so is
    /// worth at most one core's throughput either way, which is what makes the
    /// one-core side of that ratio a floor rather than a hope.
    fn requests_on(cpus: &[nvs_host::CpuId], compiler: &Arc<Compiler>, path: &str) -> Duration {
        fn queue(
            sched: &mut nvs_host::Scheduler,
            compiler: &Arc<Compiler>,
            path: &str,
            answered: &Arc<AtomicUsize>,
        ) {
            for _ in 0..PER_CORE {
                let compiler = Arc::clone(compiler);
                let answered = Arc::clone(answered);
                let path = path.to_owned();
                sched.spawn(
                    Ctx::new(OutputSink::Buffer(Vec::new())),
                    TaskRoot::Request,
                    move |ctx| {
                        let (program, _routes) =
                            compiler.compiled(&path).expect("the entry compiles");
                        let done = Isolate::new(program, Value::null(), Output::Capture)
                            .run(ctx)
                            .expect("a null argument crosses");
                        if done.ok {
                            answered.fetch_add(1, Ordering::Relaxed);
                        }
                    },
                );
            }
        }
        let answered = Arc::new(AtomicUsize::new(0));
        let ready = Arc::new(std::sync::Barrier::new(cpus.len() + 1));
        let mut running = Vec::with_capacity(cpus.len());
        for cpu in cpus {
            let compiler = Arc::clone(compiler);
            let answered = Arc::clone(&answered);
            let ready = Arc::clone(&ready);
            let path = path.to_owned();
            running.push(
                nvs_host::Worker::spawn(*cpu, move |sched| {
                    queue(sched, &compiler, &path, &Arc::new(AtomicUsize::new(0)));
                    sched.run();
                    queue(sched, &compiler, &path, &answered);
                    // Every worker's whole queue exists before any worker takes a
                    // turn of one, so the fleet serves together rather than one
                    // core finishing while the last is still spawning.
                    ready.wait();
                    sched.run();
                    Instant::now()
                })
                .expect("the platform started a worker"),
            );
        }
        ready.wait();
        let started = Instant::now();
        let mut finished = started;
        for worker in running {
            finished = finished.max(worker.join().expect("a worker ended in a panic"));
        }
        let took = finished - started;
        // Every request, answered by an isolate that ran to its end — which is
        // both halves of what an arm has to be true of before its duration means
        // anything, since a fleet that skipped its queue is the fastest of all.
        assert_eq!(
            answered.load(Ordering::Relaxed),
            cpus.len() * PER_CORE,
            "a request was not answered by an isolate that ran to its end"
        );
        took
    }

    /// A holder serving a snapshot whose tree is the written one, which is
    /// what the boot hands every core.
    fn current_of(written: &str) -> Arc<nvs_config::Current> {
        Arc::new(nvs_config::Current::new(Arc::new(nvs_config::Snapshot {
            config: config_of(written),
            ..Default::default()
        })))
    }

    /// `[queue]` off the boot snapshot arms that many worker tasks, on the
    /// scheduler this command already turns.
    ///
    /// **What "before the accept loop is spawned" is read as here**: the arming
    /// returns with the scheduler holding those tasks and nothing else, which is
    /// the state the listener loop below it is then queued onto. Where the call
    /// sits in [`super::serve_on_worker`] is a line rather than a state, so it is
    /// not what this asserts — what it asserts is that arming needs no listener,
    /// no reactor and no request to have happened first.
    #[test]
    fn serve_arms_queue_workers_from_the_boot_snapshot_before_the_accept_loop_is_spawned() {
        let (_db, written) = queue_over_sqlite(2, "arms-from-the-snapshot");
        let current = current_of(&written);
        let mut sched = nvs_host::Scheduler::new();
        let armed = super::arm_queue_workers(
            &mut sched,
            &current,
            ONE_CORE,
            &nvs_server::Draining::detached(),
            None,
            None,
        )
        .len();
        assert_eq!(
            armed, 2,
            "the boot snapshot's `[queue] workers = 2` armed {armed} worker(s)"
        );
        assert_eq!(
            sched.tracked_tasks(),
            2,
            "the scheduler the accept loops are spawned onto holds {} task(s) after the queue was \
             armed on it",
            sched.tracked_tasks()
        );
    }

    /// The one core of a server that serves on one.
    const ONE_CORE: crate::worker::Place = crate::worker::Place { index: 0, cores: 1 };

    /// `workers` is a count per instance, split round-robin over the cores: the
    /// parts sum to the operator's number on any count of cores, and the first
    /// `workers % cores` cores run one more than the rest.
    ///
    /// The sum is the half that matters most: a thirty-two-core host reading
    /// `workers = 4` per core is a hundred and twenty-eight connections against
    /// a database an operator sized for four
    /// (`rule:concurrency/who-runs-a-job-is-configuration`).
    #[test]
    fn workers_is_split_round_robin_and_never_multiplied_by_the_cores() {
        let parts = |workers: u32, cores: usize| -> Vec<usize> {
            (0..cores)
                .map(|index| crate::worker::part_of(workers, crate::worker::Place { index, cores }))
                .collect()
        };
        assert_eq!(parts(6, 4), [2, 2, 1, 1], "six workers over four cores");
        assert_eq!(
            parts(4, 32).iter().sum::<usize>(),
            4,
            "four workers over 32 cores"
        );
        assert_eq!(
            parts(4, 32)[..5],
            [1, 1, 1, 1, 0],
            "four workers over 32 cores"
        );
        assert_eq!(parts(3, 1), [3], "three workers on one core");
        assert_eq!(parts(0, 4), [0, 0, 0, 0], "no worker over four cores");
    }

    /// A queue whose storage nothing has migrated is refused at boot, which
    /// runs before any core arms a worker or accepts.
    /// `rule:core-classes/queue-storage-is-a-table`'s "at most one pending job
    /// per key" is a unique key on a table: a database without it takes a
    /// second pending job under one key and reports nothing, which is why the
    /// boot asks rather than leaving it to the first push that races.
    #[test]
    fn a_queue_behind_its_schema_is_refused_before_a_worker_is_armed() {
        let (_db, written) = queue_over_bare_sqlite(2, "behind-at-boot");
        let config = config_of(&written);
        assert!(
            super::queue_at_boot(&config).is_err(),
            "a queue over a file holding no table at all was served"
        );
    }

    /// A tree with no `[queue]` block arms nothing and spawns no task, which is
    /// the ticker's shape: an `Option` read at boot and no cost beyond it.
    #[test]
    fn a_tree_with_no_queue_block_arms_no_worker_and_spawns_no_task() {
        let current = current_of("[server]\nlisten = ['127.0.0.1:8000']\n");
        assert!(
            matches!(super::queue_at_boot(&current.load().config), Ok(None)),
            "a tree writing no `[queue]` block resolved one anyway"
        );
        let mut sched = nvs_host::Scheduler::new();
        let armed = super::arm_queue_workers(
            &mut sched,
            &current,
            ONE_CORE,
            &nvs_server::Draining::detached(),
            None,
            None,
        )
        .len();
        assert_eq!(armed, 0, "{armed} worker(s) armed off a tree with no queue");
        assert_eq!(
            sched.tracked_tasks(),
            0,
            "a tree with no `[queue]` block spawned {} task(s)",
            sched.tracked_tasks()
        );
    }

    /// `workers = 0` arms no worker and is not an error: it is the enqueue-only
    /// deployment `rule:core-classes/queue-storage-is-a-table` names, which is how
    /// an operator separates the machines that accept requests from the ones that
    /// drain the queue.
    ///
    /// The resolution is asserted to succeed as well as to arm nothing, because a
    /// refusal would also arm nothing — and would take the whole boot with it,
    /// over a tree that is spelled the way the rule spells it.
    ///
    /// The file is the unmigrated one on purpose: an instance that arms no worker
    /// asks its storage nothing, so a tree holding no queue table at all is served
    /// here where the same tree with `workers = 2` is refused.
    #[test]
    fn workers_zero_arms_no_worker_and_is_not_an_error() {
        let (_db, written) = queue_over_bare_sqlite(0, "enqueue-only");
        let config = config_of(&written);
        let resolved = nvs_config::queue::queue_for(&config, &BTreeMap::new())
            .expect("`workers = 0` is a deployment and not a refusal");
        assert_eq!(
            resolved.map(|bounds| bounds.workers),
            Some(0),
            "the tree's `workers = 0` did not survive resolution"
        );
        assert!(
            matches!(super::queue_at_boot(&config), Ok(None)),
            "an enqueue-only instance armed a worker, or asked a database it arms nothing against"
        );
    }

    /// `rule:http-server/the-accept-fan-out-is-one-worker-per-core` as a number:
    /// the fan-out exists to serve more requests per second than one core can, and
    /// one that does not is a fan-out to delete rather than to keep and explain.
    ///
    /// **The ratio has the two bounds of `rule:testing/perf-two-mechanisms`**,
    /// because "faster" with no floor under it passes on noise, and one floor set
    /// from one machine fails on a loaded one. Four times is the ideal and nothing
    /// reaches it: `nvs_host::cpus` enumerates *logical* CPUs, so the four cores
    /// this asks for are two physical ones on any machine that pairs them — and a
    /// second thread on a core already saturated with arithmetic adds a fraction
    /// of a core rather than one — while a box doing something else at the time
    /// lends less again. The soft bound, `1.5`, is where four hyperthreads on two
    /// cores stay on an ordinary machine, and a run under it prints a warning. A
    /// loaded Windows runner reads as low as `1.31` with nothing wrong in the tree.
    ///
    /// What the hard bound has to separate from that is a fan-out that does not
    /// scale at all — a lock every request takes, a compile per core, one core
    /// accepting for the fleet — and every one of those lands at or under `1.0`.
    /// So the hard bound is `1.1`, and a ratio under it fails after three
    /// attempts. Both are floors and not targets: the tree's own per-request cost
    /// is what decides how far above them a given run lands, and closing that
    /// distance is a perf question this test does not answer. A runner that gives
    /// four CPUs one core of time between them judges nothing: there
    /// [`crate::testing::machine_scaling`] is under the soft bound as well.
    ///
    /// **What the arms measure** is [`requests_on`]'s doc: every per-request cost
    /// above the socket. Not the accept and not the message parse, because driving
    /// those takes a client, and a loopback client fast enough not to be the
    /// bottleneck is a second fleet — the test would be measuring itself. That
    /// every core accepts on its own handle rather than through one is
    /// `one_worker_is_spawned_per_core_and_each_takes_its_own_listener_handle`'s
    /// claim, and this is the other half of it.
    ///
    /// **The arms are the best of `ROUNDS`, interleaved**, which is what makes this
    /// survive a box under load: noise only ever makes a run slower, so the
    /// shortest of several is the least contaminated estimate of each side, and
    /// interleaving keeps a slow patch of the machine from landing on one side of
    /// the ratio alone.
    ///
    /// **Skipped in the debug profile**, for the reason `benches/abi-probe`'s
    /// guards are: a cost margin holds only on an idle machine, and
    /// `nv verify` runs this binary beside every other test binary in
    /// the workspace. CI's `Warm-start and core-scaling margins` step runs it
    /// under `--release` on all three runners.
    #[test]
    #[cfg_attr(
        debug_assertions,
        ignore = "a cost margin needs an idle machine; the driver's release slot is one"
    )]
    fn serve_throughput_scales_from_one_core_to_four_by_the_margin_this_test_names() {
        let _alone = crate::testing::measuring_alone();
        const CORES: usize = 4;
        const ROUNDS: usize = 10;
        /// Four cores serve at least half again the requests per second one
        /// serves, or the guard warns, and more than one core's, or it fails. The
        /// paragraphs above are why the bounds are here and not at four.
        const SCALES_BY: crate::testing::Margin = crate::testing::Margin {
            soft: 1.5,
            hard: 1.1,
        };

        let cpus = nvs_host::cpus();
        if cpus.len() < CORES {
            // Fewer logical CPUs than the claim is about. There is nothing to
            // measure here rather than something to assert against a smaller
            // number: a ratio this machine cannot reach is not this fan-out's
            // failure, and `run` itself cycles the cores it was given.
            return;
        }
        let (_dir, entry) = an_entry_that_costs_a_request();
        let path = entry.to_string_lossy().into_owned();
        // The `[opcache]` defaults on purpose, which is the warm server this is
        // about: a compiler written to re-hash the file on every resolve would put
        // a `stat` in every request and measure the filesystem instead. The one
        // compile is warmed here, so no arm carries it and both sides read the same
        // published unit.
        let compiler = Arc::new(Compiler::new(&nvs_config::Config::default()));
        let (warm, _routes) = compiler.compiled(&path).expect("the entry compiles");
        drop(warm);

        let alone = [cpus[0]];
        let fleet = &cpus[..CORES];
        crate::testing::judge_margin(
            "four cores over one core's requests per second",
            SCALES_BY,
            "A fan-out that serves no more than one core is one to delete, not to keep and \
             explain.",
            Some(&|| crate::testing::machine_scaling(fleet)),
            || {
                let mut one_core = Duration::MAX;
                let mut four_cores = Duration::MAX;
                for _ in 0..ROUNDS {
                    one_core = one_core.min(requests_on(&alone, &compiler, &path));
                    four_cores = four_cores.min(requests_on(fleet, &compiler, &path));
                }
                // Requests per second, four cores over one: each side served
                // `PER_CORE` per core, so the fleet's throughput is `CORES` times its
                // own arm's rate.
                let scaled = CORES as f64 * one_core.as_secs_f64() / four_cores.as_secs_f64();
                let detail = format!(
                    " ({PER_CORE} requests on one core took {one_core:?}, and {} on four took \
                     {four_cores:?})",
                    CORES * PER_CORE
                );
                (scaled, detail)
            },
        );
    }

    /// `rule:programs/memory-priority`'s O(in-flight) bound on the served path:
    /// one core serves thousands of requests over the loopback, and the bytes
    /// its thread holds between two of them do not grow with the count.
    ///
    /// The path is [`a_runaway_then_an_answer`]'s, which is
    /// [`super::serve_on_worker`]'s: the accept loop, `hyper`, a unit off the
    /// shared compiler and an isolate per request under the watchdog's
    /// registration. The entry builds an array of strings and echoes it, so
    /// every request allocates and frees on the heap the reading counts.
    ///
    /// **The reading is [`nvs_runtime::budget::live_bytes`] on the serving
    /// thread**, taken by the handler as a request arrives, which is exact
    /// where `held_by_cores` moves a whole step at a time. Only the request
    /// halfway down each connection is read, so every reading has the same one
    /// connection open at the same point in it, and none is taken while a
    /// closed connection may still be being torn down. A connection is
    /// [`SOAK_PER_CONNECTION`] requests and ends with `Connection: close`, so
    /// a cost per connection is counted as well as a cost per request.
    ///
    /// The two readings are [`SOAK_WARM`] requests in, once every cache a
    /// first request fills is full, and [`SOAK_SPAN`] requests after that.
    /// A server that leaks nothing gives the same reading at both counts, to
    /// the byte. [`SOAK_DRIFT`] is what a leak of about one byte per request
    /// reaches over the span.
    ///
    /// **Ignored outside the nightly**, which runs it under `--release` in
    /// `ci.yml`'s `Serve soak` step: thousands of requests are a soak, and the
    /// debug suite does not pay for one.
    #[test]
    #[ignore = "a soak of the nightly lane: ci.yml's `Serve soak` step runs it under --release"]
    fn live_bytes_stay_flat_while_one_core_serves_thousands_of_requests() {
        let dir = nvs_repo::scratch("serve-soak");
        let entry = dir.join("entry.nvs");
        std::fs::write(
            &entry,
            "<?nvs\narray<string> $rows = [];\nint $i = 0;\n\
             while ($i < 64) { $rows[] = \"row \" . $i; $i = $i + 1; }\n\
             string $body = \"\";\n\
             foreach ($rows as string $row) { $body = $body . $row . \"\\n\"; }\n\
             echo $body;\n",
        )
        .expect("the entry is writable");
        let path = entry.to_string_lossy().into_owned();

        let mut listener =
            nvs_host::NvsListener::bind(a_free_address()).expect("the loopback refused a listener");
        let addr = listener
            .local_addr()
            .expect("a bound listener knows its own address");
        let draining = nvs_server::Draining::detached();

        let connections = (SOAK_WARM + SOAK_SPAN).div_ceil(SOAK_PER_CONNECTION) + 1;
        let drained = draining.clone();
        let client = std::thread::spawn(move || {
            let _ends = EndsTheServer(drained);
            for _ in 0..connections {
                let mut socket =
                    std::net::TcpStream::connect(addr).expect("the loopback refused a socket");
                socket
                    .set_read_timeout(Some(CLIENT_PATIENCE))
                    .expect("the socket refused a read timeout");
                for asked in 1..=SOAK_PER_CONNECTION {
                    let closing = if asked == SOAK_PER_CONNECTION {
                        "Connection: close\r\n"
                    } else {
                        ""
                    };
                    socket
                        .write_all(
                            format!("GET / HTTP/1.1\r\nHost: localhost\r\n{closing}\r\n")
                                .as_bytes(),
                        )
                        .expect("a request could not be written");
                    let head = head_from(&mut socket);
                    assert!(
                        head.starts_with("HTTP/1.1 200 "),
                        "a request failed: {head}"
                    );
                    let length = head
                        .lines()
                        .find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            name.eq_ignore_ascii_case("content-length")
                                .then(|| value.trim().parse::<usize>().ok())?
                        })
                        .unwrap_or_else(|| panic!("a response had no length: {head}"));
                    let mut body = vec![0; length];
                    socket
                        .read_exact(&mut body)
                        .expect("a response's body could not be read");
                }
                let mut rest = Vec::new();
                socket
                    .read_to_end(&mut rest)
                    .expect("a closed connection could not be read to its end");
            }
        });

        let compiler = Arc::new(Compiler::default());
        let serving = nvs_server::Serving::new(
            Arc::new(nvs_server::Admission::new(&nvs_server::Ceiling::of(
                &nvs_config::server::Capacity {
                    configured: u64::MAX,
                    per_request: None,
                    budget: None,
                },
            ))),
            Arc::new(nvs_server::Secure::of(None)),
            Arc::new(nvs_server::Trusted::of(&[]).0),
            Arc::new(nvs_server::Cors::of(None)),
            Arc::default(),
        );
        let watchdog = nvs_host::Watchdog::with(
            Duration::from_secs(3600),
            Duration::from_millis(5),
            |_stall| {},
        );
        let mut sched = nvs_host::Scheduler::new();
        let installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        let watched = Rc::new(
            nvs_host::cpus()
                .first()
                .copied()
                .zip(nvs_host::reactor::with_current(|reactor| {
                    reactor.deadline_view()
                }))
                .map_or_else(
                    || watchdog.register_requests(),
                    |(cpu, view)| watchdog.register(cpu, view),
                ),
        );
        let served = Rc::new(Cell::new(0_usize));
        // Sized for every reading up front, so its own growth is not counted.
        let readings = Rc::new(std::cell::RefCell::new(
            Vec::<(usize, isize)>::with_capacity(connections + 1),
        ));
        let handler = Rc::new({
            let compiler = Arc::clone(&compiler);
            let served = Rc::clone(&served);
            let readings = Rc::clone(&readings);
            move |request: nvs_server::Request<nvs_server::Incoming>,
                  _origin: nvs_server::Origin,
                  _: &nvs_server::Record| {
                let count = served.get();
                served.set(count + 1);
                if count % SOAK_PER_CONNECTION == SOAK_PER_CONNECTION / 2 {
                    readings
                        .borrow_mut()
                        .push((count, nvs_runtime::budget::live_bytes()));
                }
                let (program, _routes) = compiler.compiled(&path).expect("the entry compiles");
                let inbound = Inbound::new(request.method().as_str(), request.uri().path(), "");
                nvs_server::Reply::Run(
                    Isolate::new(program, Value::null(), Output::Capture)
                        .answering(inbound)
                        .watched_by(Rc::clone(&watched)),
                    None,
                    None,
                )
            }
        });
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, {
            let draining = draining.clone();
            move |_ctx| {
                nvs_server::serve_on_this_core(
                    &mut listener,
                    &handler,
                    nvs_config::server::Waits::default(),
                    &serving,
                    &draining,
                    |_note| {},
                    || ControlFlow::Continue(()),
                )
                .expect("the accept loop failed");
            }
        });
        loop {
            match nvs_host::run_until_idle(&mut sched) {
                Ok(report) if report.parked > 0 => {}
                Ok(_) => break,
                Err(error) => panic!("the scheduler stopped: {error}"),
            }
        }
        drop(installed);
        client.join().expect("the client thread panicked");

        let readings = readings.borrow();
        let reading_at = |count: usize| {
            readings
                .iter()
                .find(|(at, _)| *at >= count)
                .copied()
                .unwrap_or_else(|| panic!("no reading at or after request {count}: {readings:?}"))
        };
        let (first_at, first) = reading_at(SOAK_WARM);
        let (second_at, second) = reading_at(SOAK_WARM + SOAK_SPAN - SOAK_PER_CONNECTION);
        let grew = second - first;
        assert!(
            grew <= SOAK_DRIFT,
            "the serving thread held {grew} bytes more after request {second_at} than after \
             request {first_at}, over the {SOAK_DRIFT} a flat server stays under: {readings:?}"
        );
    }

    /// How many requests [`live_bytes_stay_flat_while_one_core_serves_thousands_of_requests`]
    /// serves before its first reading.
    const SOAK_WARM: usize = 500;

    /// How many requests it serves between its two readings.
    const SOAK_SPAN: usize = 4_000;

    /// How many requests it sends down one connection before closing it.
    const SOAK_PER_CONNECTION: usize = 50;

    /// How many bytes the serving thread may gain over [`SOAK_SPAN`] requests.
    const SOAK_DRIFT: isize = 4 * 1024;

    /// What one waiting request holds on the heap of the core that serves it,
    /// split into its connection's part and its request's part.
    ///
    /// The core serves [`WAITING`] connections that first send nothing and then
    /// each send a request whose program sleeps. A `/probe` request reads
    /// [`nvs_runtime::budget::live_bytes`] on the serving thread three times: with
    /// nothing open, with every connection open and idle, and with every request
    /// asleep. The differences, per connection, are the two parts
    /// `nvs_host::stack`'s *What a waiting request holds* records. Each probe runs
    /// after a warm-up `/wait` and `/probe`, so the caches a first request fills
    /// are in all three readings.
    ///
    /// Both programs are compiled before the server starts. A compile leaves
    /// about 100 pages resident on the stack it runs on. On a connection's stack
    /// they would count against whichever connection takes that stack next.
    ///
    /// Each probe also reads `nvs_host::counts::StackPages` in a debug build, so
    /// the same differences give the pages each part keeps resident on the
    /// connection's stack and on the program's.
    #[test]
    fn a_waiting_request_holds_its_connection_and_its_isolate_on_the_heap() {
        let dir = nvs_repo::scratch("serve-waiting-heap");
        let waits = dir.join("wait.nvs");
        let probes = dir.join("probe.nvs");
        std::fs::write(
            &waits,
            "<?nvs\nCore\\Time::sleep(Core\\Time\\Duration::milliseconds(1500));\necho \"woke\";\n",
        )
        .expect("the entry is writable");
        std::fs::write(&probes, "<?nvs\necho \"probe\";\n").expect("the entry is writable");
        let waits = waits.to_string_lossy().into_owned();
        let probes = probes.to_string_lossy().into_owned();

        let mut listener =
            nvs_host::NvsListener::bind(a_free_address()).expect("the loopback refused a listener");
        let addr = listener
            .local_addr()
            .expect("a bound listener knows its own address");
        let draining = nvs_server::Draining::detached();
        let drained = draining.clone();
        let client = std::thread::spawn(move || {
            let _ends = EndsTheServer(drained);
            let connect = || {
                let socket =
                    std::net::TcpStream::connect(addr).expect("the loopback refused a socket");
                socket
                    .set_read_timeout(Some(CLIENT_PATIENCE))
                    .expect("the socket refused a read timeout");
                socket
            };
            let ask = |socket: &mut std::net::TcpStream, path: &str| {
                socket
                    .write_all(
                        format!(
                            "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
                        )
                        .as_bytes(),
                    )
                    .expect("a request could not be written");
            };
            let answer = |mut socket: std::net::TcpStream| {
                let mut reply = Vec::new();
                socket
                    .read_to_end(&mut reply)
                    .expect("a reply could not be read to its end");
                let reply = String::from_utf8_lossy(&reply).into_owned();
                assert!(
                    reply.starts_with("HTTP/1.1 200 "),
                    "a request failed: {reply}"
                );
            };
            let probe = || {
                let mut socket = connect();
                ask(&mut socket, "/probe");
                answer(socket);
            };
            let settle = || std::thread::sleep(Duration::from_millis(300));

            let mut warm = connect();
            ask(&mut warm, "/wait");
            answer(warm);
            probe();
            settle();
            probe();
            let mut open: Vec<_> = (0..WAITING).map(|_| connect()).collect();
            settle();
            probe();
            for socket in &mut open {
                ask(socket, "/wait");
            }
            settle();
            probe();
            for socket in open {
                answer(socket);
            }
        });

        let compiler = Arc::new(Compiler::default());
        for entry in [&waits, &probes] {
            drop(compiler.compiled(entry).expect("the entry compiles"));
        }
        let serving = nvs_server::Serving::new(
            Arc::new(nvs_server::Admission::new(&nvs_server::Ceiling::of(
                &nvs_config::server::Capacity {
                    configured: u64::MAX,
                    per_request: None,
                    budget: None,
                },
            ))),
            Arc::new(nvs_server::Secure::of(None)),
            Arc::new(nvs_server::Trusted::of(&[]).0),
            Arc::new(nvs_server::Cors::of(None)),
            Arc::default(),
        );
        let mut sched = nvs_host::Scheduler::new();
        let installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        // Sized for every reading up front, so its own growth is not counted.
        let readings = Rc::new(std::cell::RefCell::new(Vec::<isize>::with_capacity(8)));
        let stacks = Rc::new(std::cell::RefCell::new(Vec::with_capacity(8)));
        let handler = Rc::new({
            let compiler = Arc::clone(&compiler);
            let readings = Rc::clone(&readings);
            let stacks = Rc::clone(&stacks);
            move |request: nvs_server::Request<nvs_server::Incoming>,
                  _origin: nvs_server::Origin,
                  _: &nvs_server::Record| {
                let path = if request.uri().path() == "/probe" {
                    readings
                        .borrow_mut()
                        .push(nvs_runtime::budget::thread_live_bytes());
                    stacks.borrow_mut().push(stack_pages());
                    &probes
                } else {
                    &waits
                };
                let (program, _routes) = compiler.compiled(path).expect("the entry compiles");
                let mut inbound = Inbound::new(request.method().as_str(), request.uri().path(), "");
                // The door decides the trace, as the served handler does, so
                // the request's context draws none.
                nvs_server::trace::take(&mut inbound, None);
                nvs_server::Reply::Run(
                    Isolate::new(program, Value::null(), Output::Capture).answering(inbound),
                    None,
                    None,
                )
            }
        });
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, {
            let draining = draining.clone();
            move |_ctx| {
                nvs_server::serve_on_this_core(
                    &mut listener,
                    &handler,
                    nvs_config::server::Waits::default(),
                    &serving,
                    &draining,
                    |_note| {},
                    || ControlFlow::Continue(()),
                )
                .expect("the accept loop failed");
            }
        });
        loop {
            match nvs_host::run_until_idle(&mut sched) {
                Ok(report) if report.parked > 0 => {}
                Ok(_) => break,
                Err(error) => panic!("the scheduler stopped: {error}"),
            }
        }
        drop(installed);
        client.join().expect("the client thread panicked");

        let readings = readings.borrow();
        let [_warm, nothing, idle, waiting] = readings[..] else {
            panic!("the probes read {readings:?}, not four readings");
        };
        let per = |from: isize, to: isize| (to - from) / WAITING;
        let connection = per(nothing, idle);
        let request = per(idle, waiting);

        assert!(
            connection <= CONNECTION_HEAP && request <= REQUEST_HEAP,
            "an idle connection held {connection} bytes, over {CONNECTION_HEAP}, or a waiting \
             request {request} more, over {REQUEST_HEAP}: {readings:?}"
        );

        let stacks = stacks.borrow();
        let [_warm, nothing, idle, waiting] = stacks[..] else {
            panic!("the probes read {stacks:?}, not four readings");
        };
        if cfg!(all(debug_assertions, any(target_os = "linux", windows))) {
            let waiting_count = WAITING.unsigned_abs();
            assert!(
                idle.0 - nothing.0 <= CONNECTION_STACK_PAGES * waiting_count
                    && waiting.0 - idle.0 <= REQUEST_HOST_STACK_PAGES * waiting_count
                    && waiting.1 - idle.1 <= REQUEST_PROGRAM_STACK_PAGES * waiting_count,
                "{WAITING} connections' stacks went from {nothing:?} pages to {idle:?} idle and \
                 {waiting:?} waiting, as (host, program), over {CONNECTION_STACK_PAGES}, \
                 {REQUEST_HOST_STACK_PAGES} and {REQUEST_PROGRAM_STACK_PAGES} each"
            );
        }
    }

    /// The pages resident on the stacks of this thread's tasks, as (host, program),
    /// which only a debug build can read.
    #[cfg(debug_assertions)]
    fn stack_pages() -> (usize, usize) {
        let pages = nvs_host::counts::StackPages::now();
        (pages.host, pages.program)
    }

    /// [`stack_pages`] in a release build, which has no reading.
    #[cfg(not(debug_assertions))]
    fn stack_pages() -> (usize, usize) {
        (0, 0)
    }

    /// How many connections [`a_waiting_request_holds_its_connection_and_its_isolate_on_the_heap`]
    /// opens at once.
    const WAITING: isize = 32;

    /// How many heap bytes an idle connection may hold on its core: about
    /// 22 KiB measured, and less than the 8 KiB a second read buffer would add.
    const CONNECTION_HEAP: isize = 24 * 1024;

    /// How many heap bytes a waiting request may hold on its core, beyond its
    /// connection's: about 3.7 KiB measured, and less than the 8 KiB a head
    /// buffer kept for the whole request would add.
    const REQUEST_HEAP: isize = 6 * 1024;

    /// How many stack pages an idle connection may keep resident in a debug
    /// build: 8.3 measured on a Windows workstation, and under 9 on Linux
    /// x86_64. CI's Windows and Linux aarch64 runners measured 9.8. A release
    /// build measured 3.1.
    const CONNECTION_STACK_PAGES: usize = 11;

    /// How many more pages a waiting request may keep resident on its
    /// connection's stack in a debug build: 11.7 measured on Linux x86_64, and
    /// 2.9 in a release build.
    ///
    /// On Linux every one of the stacks has 19 pages once its request waits,
    /// so the reading is the same in each run. Its deepest code is the making of the
    /// child context in `nvs_host::isolate`'s start, about 3 KiB short of a
    /// twentieth page. A start that grows past that adds a page to every
    /// stack and fails the bound, so look there first when this test is red.
    ///
    /// The handler takes the trace at the door, as `nvs serve`'s does. A
    /// context that draws its own trace ids can refill the thread's random
    /// generator at that depth. In a debug build that is two pages more on the
    /// stacks it happens on, and which ones depends on what the thread drew
    /// before.
    const REQUEST_HOST_STACK_PAGES: usize = 12;

    /// How many pages a waiting request's program may keep resident on its own
    /// stack in a debug build: 3.0 measured on Linux, 4.0 on a Windows
    /// workstation, and 1.0 in release. One page over the highest, for the
    /// reason [`REQUEST_HOST_STACK_PAGES`] gives.
    const REQUEST_PROGRAM_STACK_PAGES: usize = 5;

    /// One keep-alive connection of `asked` requests to `entry`, served on one
    /// core the way `nvs serve`'s handler serves a mount's entry: the core's
    /// table over one row, its slot for that row, and [`entry_for`].
    ///
    /// The core's table is built before the socket accepts, as
    /// `serve_on_worker` builds it, so a unit `compiler` already holds fills
    /// the slot then. `between` runs on the client after the response to each
    /// request and before the next one is sent, with the request's number,
    /// counted from 1. Answers the [`Reading`] taken as each request arrived,
    /// and the body of each response.
    ///
    /// `way` says what each request sends and how the core runs it:
    /// [`Way::BARE`] is a `GET` to an isolate nothing watches, and
    /// [`Way::served`] is what `nvs serve`'s own handler does, with a body if
    /// one is given.
    #[cfg(debug_assertions)]
    fn one_connection_through_the_slot(
        entry: &std::path::Path,
        compiler: &Arc<Compiler>,
        asked: usize,
        way: Way,
        mut between: impl FnMut(usize) + Send + 'static,
    ) -> (Vec<Reading>, Vec<String>) {
        let mut listener =
            nvs_host::NvsListener::bind(a_free_address()).expect("the loopback refused a listener");
        let addr = listener
            .local_addr()
            .expect("a bound listener knows its own address");
        let draining = nvs_server::Draining::detached();
        let drained = draining.clone();
        // The handler says it has run, for a client that holds part of a body
        // back until the server has read the head. Made only for such a body.
        let (heard, hears) = if way.late > 0 {
            let (heard, hears) = crossbeam_channel::bounded::<()>(asked);
            (Some(heard), Some(hears))
        } else {
            (None, None)
        };
        let client = std::thread::spawn(move || {
            let _ends = EndsTheServer(drained);
            let mut socket =
                std::net::TcpStream::connect(addr).expect("the loopback refused a socket");
            socket
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            let mut bodies = Vec::with_capacity(asked);
            for at in 1..=asked {
                let closing = if at == asked {
                    "Connection: close\r\n"
                } else {
                    ""
                };
                let early = if way.expect {
                    ""
                } else {
                    &way.body[..way.body.len() - way.late]
                };
                let path = way.path;
                let sent = if way.body.is_empty() {
                    format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n{closing}\r\n")
                } else {
                    // The head and the body in one write, so the body has
                    // arrived by the time the head is read. A late part and
                    // a body behind an `Expect` are not in it.
                    format!(
                        "POST {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: {}\r\n\
                         Content-Length: {}\r\n{}{closing}\r\n{early}",
                        way.content_type,
                        way.body.len(),
                        if way.expect {
                            "Expect: 100-continue\r\n"
                        } else {
                            ""
                        },
                    )
                };
                socket
                    .write_all(sent.as_bytes())
                    .expect("a request could not be written");
                if let Some(hears) = hears.as_ref() {
                    hears
                        .recv()
                        .expect("the server ended before its handler ran");
                    socket
                        .write_all(&way.body.as_bytes()[way.body.len() - way.late..])
                        .expect("the late part of a body could not be written");
                }
                let head = head_from(&mut socket);
                assert!(
                    head.starts_with("HTTP/1.1 200 "),
                    "a request failed: {head}"
                );
                let length = head
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().ok())?
                    })
                    .unwrap_or_else(|| panic!("a response had no length: {head}"));
                let mut body = vec![0; length];
                socket
                    .read_exact(&mut body)
                    .expect("a response's body could not be read");
                bodies.push(String::from_utf8_lossy(&body).into_owned());
                if at < asked {
                    between(at);
                }
            }
            let mut rest = Vec::new();
            socket
                .read_to_end(&mut rest)
                .expect("a closed connection could not be read to its end");
            bodies
        });

        let current = Arc::new(nvs_config::Current::new(Arc::default()));
        let serving = nvs_server::Serving::live(
            Arc::new(nvs_server::Admission::new(&nvs_server::Ceiling::of(
                &nvs_config::server::Capacity {
                    configured: u64::MAX,
                    per_request: None,
                    budget: None,
                },
            ))),
            Arc::new(nvs_server::Secure::of(None)),
            Arc::new(nvs_server::Trusted::of(&[]).0),
            Arc::new(nvs_server::Cors::of(None)),
            Arc::clone(&current),
        );
        let row = nvs_config::mount::Mounted {
            prefix: "/".to_owned(),
            host: None,
            root: entry
                .parent()
                .expect("the entry is in a folder")
                .to_path_buf(),
            entry: entry.to_path_buf(),
            origin: None,
            captures: Vec::new(),
            block: 0,
            canonical: false,
            name: None,
            links: None,
        };
        let tables = Rc::new({
            let (generation, published) = current.published_at();
            super::mounts::Local::new(
                Arc::new(super::mounts::Mounts::new(vec![row])),
                Arc::clone(compiler),
                generation,
                &published,
            )
        });
        let mut sched = nvs_host::Scheduler::new();
        let installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        // The process's watchdog in `nvs serve`, with a margin no test reaches.
        let watchdog = nvs_host::Watchdog::with(
            Duration::from_secs(3600),
            Duration::from_secs(3600),
            |_stall| {},
        );
        let watched = way.served.then(|| {
            Rc::new(
                nvs_host::cpus()
                    .first()
                    .copied()
                    .zip(nvs_host::reactor::with_current(|reactor| {
                        reactor.deadline_view()
                    }))
                    .map_or_else(
                        || watchdog.register_requests(),
                        |(cpu, view)| watchdog.register(cpu, view),
                    ),
            )
        });
        // Sized for every reading up front.
        let readings = Rc::new(std::cell::RefCell::new(Vec::<Reading>::with_capacity(
            asked,
        )));
        let handler = Rc::new({
            let compiler = Arc::clone(compiler);
            let readings = Rc::clone(&readings);
            move |request: nvs_server::Request<nvs_server::Incoming>,
                  _origin: nvs_server::Origin,
                  record: &nvs_server::Record| {
                let at = readings.borrow().len();
                if way.watch.is_some_and(|watch| at == watch + 1) {
                    nvs_runtime::budget::watch_allocations(None);
                }
                readings.borrow_mut().push(Reading::now());
                if way.watch == Some(at) {
                    nvs_runtime::budget::watch_allocations(Some(note_allocation));
                }
                if let Some(heard) = heard.as_ref() {
                    heard
                        .send(())
                        .expect("the client went away before its body ended");
                }
                let table = tables.table(record.generation(), record.published());
                let mount = &table.mounts()[0];
                let chosen =
                    super::entry_for(&tables, &table, &compiler, mount, &mount.entry, record);
                let config = chosen.config();
                let program = match &chosen.unit {
                    Ok(unit) => unit.program(),
                    Err(message) => super::failing(message.clone()),
                };
                let (head, incoming) = request.into_parts();
                let mut inbound = Inbound::new(head.method.as_str(), head.uri.path(), "");
                let supply = match nvs_server::body::of(&head.headers, incoming, u64::MAX) {
                    nvs_server::body::Arrived::Streaming(supply, pull) => {
                        inbound.set_body(pull);
                        Some(supply)
                    }
                    _ => None,
                };
                drop(head);
                let isolate = Isolate::new(program, Value::null(), Output::Capture)
                    .answering(inbound)
                    .in_folder(Arc::clone(&chosen.folder));
                match &watched {
                    Some(watched) => nvs_server::Reply::Run(
                        isolate.watched_by(Rc::clone(watched)),
                        supply,
                        config,
                    ),
                    None => nvs_server::Reply::Run(isolate, supply, None),
                }
            }
        });
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, {
            let draining = draining.clone();
            move |_ctx| {
                nvs_server::serve_on_this_core(
                    &mut listener,
                    &handler,
                    nvs_config::server::Waits::default(),
                    &serving,
                    &draining,
                    |_note| {},
                    || ControlFlow::Continue(()),
                )
                .expect("the accept loop failed");
            }
        });
        loop {
            match nvs_host::run_until_idle(&mut sched) {
                Ok(report) if report.parked > 0 => {}
                Ok(_) => break,
                Err(error) => panic!("the scheduler stopped: {error}"),
            }
        }
        drop(installed);
        let bodies = client.join().expect("the client thread panicked");
        let readings = readings.borrow().clone();
        assert_eq!(
            readings.len(),
            asked,
            "the handler ran {} times",
            readings.len()
        );
        (readings, bodies)
    }

    /// A scratch entry file that prints `said`, in a folder named `name`,
    /// compiled once into `compiler`, as the boot compiles every mount's entry.
    /// The folder is deleted when the [`nvs_repo::Scratch`] is dropped.
    #[cfg(debug_assertions)]
    fn a_compiled_entry(
        name: &str,
        said: &str,
        compiler: &Compiler,
    ) -> (nvs_repo::Scratch, PathBuf) {
        a_compiled_program(name, &format!("<?nvs\necho \"{said}\";\n"), compiler)
    }

    /// A scratch entry file of `source`, in a folder named `name`, compiled
    /// once into `compiler`. The folder is deleted when the
    /// [`nvs_repo::Scratch`] is dropped.
    #[cfg(debug_assertions)]
    fn a_compiled_program(
        name: &str,
        source: &str,
        compiler: &Compiler,
    ) -> (nvs_repo::Scratch, PathBuf) {
        let dir = nvs_repo::scratch(name);
        let entry = dir.join("entry.nvs");
        std::fs::write(&entry, source).expect("the entry is writable");
        compiler
            .unit(&entry.to_string_lossy())
            .expect("the entry compiles");
        (dir, entry)
    }

    /// What each request of [`one_connection_through_the_slot`] sends, and
    /// how the core runs it.
    #[cfg(debug_assertions)]
    #[derive(Clone, Copy)]
    struct Way {
        /// The request's path and query.
        path: &'static str,
        /// The `Content-Type` a request with a body sends.
        content_type: &'static str,
        /// The request's body, sent with its head in one write; empty for a
        /// `GET` with no body.
        body: &'static str,
        /// Whether the core runs the request as `nvs serve`'s handler does:
        /// registered with a watchdog, the isolate watched by it, and the
        /// entry's configuration handed to the request.
        served: bool,
        /// How many bytes at the end of `body` are held back until the
        /// handler has run, and then sent in a second write.
        late: usize,
        /// Whether the head carries `Expect: 100-continue`. The client then
        /// sends no body at all.
        expect: bool,
        /// The request, counted from 0, whose allocations [`note_allocation`]
        /// records, from its arrival at the handler to the next request's.
        watch: Option<usize>,
    }

    #[cfg(debug_assertions)]
    impl Way {
        /// A `GET` to an isolate nothing watches.
        const BARE: Self = Self {
            path: "/",
            content_type: "text/plain",
            body: "",
            served: false,
            late: 0,
            expect: false,
            watch: None,
        };

        /// A request run as `nvs serve` runs it, carrying `body`.
        const fn served(body: &'static str) -> Self {
            Self {
                path: "/",
                content_type: "text/plain",
                body,
                served: true,
                late: 0,
                expect: false,
                watch: None,
            }
        }
    }

    #[cfg(debug_assertions)]
    thread_local! {
        /// Each allocation [`note_allocation`] saw: its size and its backtrace.
        static NOTED: std::cell::RefCell<Vec<(usize, std::backtrace::Backtrace)>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }

    /// Records one allocation's size and backtrace in [`NOTED`]. The hook
    /// [`Way::watch`] installs.
    #[cfg(debug_assertions)]
    fn note_allocation(bytes: usize) {
        let trace = std::backtrace::Backtrace::force_capture();
        NOTED.with(|noted| noted.borrow_mut().push((bytes, trace)));
    }

    /// One frame of a backtrace.
    #[cfg(debug_assertions)]
    struct Frame {
        /// The function, as the platform writes its name. Windows writes the
        /// whole path. Linux and macOS write some functions by their own name
        /// alone, which is all a debug build's line tables keep.
        name: String,
        /// The source file the frame is in, made absolute. `None` for a
        /// function built with no line tables, such as most of a dependency.
        file: Option<PathBuf>,
    }

    /// The frames of `trace`, innermost first.
    #[cfg(debug_assertions)]
    fn frames_of(trace: &std::backtrace::Backtrace) -> Vec<Frame> {
        // A backtrace writes a file under the current folder as `./path`, and
        // a test of this package runs in the package's own folder.
        let here = nvs_repo::path("crates/nvs-cli");
        let mut frames = Vec::<Frame>::new();
        for line in trace.to_string().lines() {
            let line = line.trim_start();
            if let Some(at) = line.strip_prefix("at ") {
                // `path:line:column`, and a Windows path starts with `C:`.
                let mut file = at;
                for _ in 0..2 {
                    if let Some((before, number)) = file.rsplit_once(':')
                        && number.parse::<u32>().is_ok()
                    {
                        file = before;
                    }
                }
                if let Some(frame) = frames.last_mut()
                    && frame.file.is_none()
                {
                    frame.file = Some(here.join(file));
                }
            } else if let Some((number, name)) = line.split_once(": ")
                && number.parse::<usize>().is_ok()
            {
                frames.push(Frame {
                    name: name.trim().to_owned(),
                    file: None,
                });
            }
        }
        frames
    }

    /// The frames of `trace` above the allocator: the frames of the
    /// allocator, of the hook it calls and of the standard library are
    /// skipped.
    #[cfg(debug_assertions)]
    fn frames_above_the_allocator(trace: &std::backtrace::Backtrace) -> Vec<Frame> {
        const SKIPPED: &[&str] = &[
            "std::",
            "core::",
            "alloc::",
            "<std::",
            "<core::",
            "<alloc::",
            "__rust",
            "__rdl",
            "__rg_",
            "nvs_runtime::_::",
            "nvs_runtime::budget::",
            "<nvs_runtime::budget::",
            "backtrace",
        ];
        const LIBRARY: &[&str] = &["/library/std/", "/library/core/", "/library/alloc/"];
        let allocator = std::path::Path::new("crates/nvs-runtime/src/budget.rs");
        frames_of(trace)
            .into_iter()
            .filter(|frame| {
                let skipped = SKIPPED
                    .iter()
                    .any(|skipped| frame.name.starts_with(skipped))
                    || own_name(&frame.name) == "note_allocation";
                let in_library = frame.file.as_deref().is_some_and(|file| {
                    let written = file.to_string_lossy().replace('\\', "/");
                    file.ends_with(allocator)
                        || LIBRARY.iter().any(|library| written.contains(library))
                });
                !skipped && !in_library
            })
            .collect()
    }

    /// A function's own name: the last part of its path, with no type
    /// parameters. Every platform writes this part the same way, so
    /// `<a::B as c::D<E>>::f::<G>` and `f<G>` are both `f`.
    #[cfg(debug_assertions)]
    fn own_name(name: &str) -> String {
        let mut outside = String::with_capacity(name.len());
        let mut depth = 0_usize;
        let mut previous = ' ';
        for c in name.chars() {
            match c {
                '<' => depth += 1,
                // The `>` of a function type's `->` closes nothing.
                '>' if previous != '-' => depth = depth.saturating_sub(1),
                _ if depth == 0 => outside.push(c),
                _ => {}
            }
            previous = c;
        }
        outside
            .trim_end_matches(':')
            .rsplit("::")
            .next()
            .unwrap_or_default()
            .to_owned()
    }

    /// The serving thread's counters, read as a request reaches the handler.
    #[cfg(debug_assertions)]
    #[derive(Clone, Copy)]
    struct Reading {
        /// The writes to cache lines every core shares.
        shared: nvs_diagnostics::shared::Shared,
        /// The allocations this thread has made.
        allocations: usize,
        /// The readings of a CPU clock this thread has made.
        clock_reads: u64,
        /// The times a body pull on this thread has parked for a chunk.
        body_parks: u64,
    }

    #[cfg(debug_assertions)]
    impl Reading {
        fn now() -> Self {
            Self {
                shared: nvs_diagnostics::shared::Shared::now(),
                allocations: nvs_runtime::budget::allocations(),
                clock_reads: nvs_host::cpuclock::reads_on_this_thread(),
                body_parks: nvs_server::body::parks_on_this_thread(),
            }
        }
    }

    /// The `hello` case of `benches/compare/cases/hello/main.nvs`.
    #[cfg(debug_assertions)]
    const HELLO: &str = "<?nvs\necho \"hello, world\\n\";\n";

    /// How many requests warm the connection before [`HELLO_COUNTED`] are
    /// counted.
    #[cfg(debug_assertions)]
    const HELLO_WARM: usize = 50;

    /// How many `hello` requests the allocation count is taken over.
    #[cfg(debug_assertions)]
    const HELLO_COUNTED: usize = 200;

    /// How many allocations one served `hello` request makes on its core, in
    /// a debug build: one per kept row of [`HELLO_ROWS`]. A change that
    /// removes an allocation marks its row removed.
    #[cfg(debug_assertions)]
    const HELLO_ALLOCATIONS: usize = kept_rows();

    /// How many times a served request with a body reads its core's CPU
    /// clock, in a debug build, when the body is sent in the same write as
    /// its head.
    #[cfg(debug_assertions)]
    const BODY_CLOCK_READS: u64 = 1;

    /// One `hello` request, served on one keep-alive connection as `nvs serve`
    /// serves it, makes [`HELLO_ALLOCATIONS`] allocations on its core.
    ///
    /// [`HELLO_WARM`] requests go first, so a buffer that grows once is not
    /// counted. The count over the next [`HELLO_COUNTED`] is exactly that many
    /// times the constant, so nothing in it grows with the requests served.
    #[cfg(debug_assertions)]
    #[test]
    fn a_served_request_allocates_its_recorded_count() {
        let compiler = Arc::new(Compiler::default());
        let (_dir, entry) = a_compiled_program("serve-hello-allocations", HELLO, &compiler);
        let asked = HELLO_WARM + HELLO_COUNTED + 1;
        let (readings, bodies) =
            one_connection_through_the_slot(&entry, &compiler, asked, Way::served(""), |_| {});
        assert!(
            bodies.iter().all(|body| body == "hello, world\n"),
            "{:?}",
            bodies.first()
        );
        let over =
            readings[HELLO_WARM + HELLO_COUNTED].allocations - readings[HELLO_WARM].allocations;
        println!(
            "allocations per served hello request: {} (and {} over)",
            over / HELLO_COUNTED,
            over % HELLO_COUNTED
        );
        assert_eq!(
            over,
            HELLO_ALLOCATIONS * HELLO_COUNTED,
            "{HELLO_COUNTED} served hello requests made {over} allocations, and each is held to \
             {HELLO_ALLOCATIONS}"
        );
    }

    /// A case of `benches/compare/cases/`: its program, the request it is
    /// served, the start of its response's body, and how many allocations one
    /// served request makes on its core in a debug build.
    #[cfg(debug_assertions)]
    struct CompareCase {
        name: &'static str,
        source: &'static str,
        way: Way,
        starts: &'static str,
        allocations: usize,
    }

    /// The `json-api` and `html-page` cases, sent what
    /// `tools/nv/cmd/bench-compare.ts` times them with. Their counts record a
    /// cost; unlike [`HELLO_ROWS`], no table accounts for each allocation.
    #[cfg(debug_assertions)]
    const COMPARE_CASES: &[CompareCase] = &[
        CompareCase {
            name: "json-api",
            source: include_str!("../../../benches/compare/cases/json-api/main.nvs"),
            way: Way {
                path: "/orders",
                content_type: "application/json",
                ..Way::served(include_str!(
                    "../../../benches/compare/cases/json-api/order.json"
                ))
            },
            starts: "{",
            // macOS makes one allocation more per request, every run. Its
            // site is not found yet: a watched request on a Mac names it.
            allocations: if cfg!(target_os = "macos") { 152 } else { 151 },
        },
        CompareCase {
            name: "html-page",
            source: include_str!("../../../benches/compare/cases/html-page/main.nvs"),
            way: Way {
                path: "/products?q=%3Cb%3E%22Tea%22%20%26%20'Cups'%3C%2Fb%3E",
                ..Way::served("")
            },
            starts: "<!DOCTYPE html>",
            allocations: 650,
        },
    ];

    /// One `json-api` and one `html-page` request, each served on one
    /// keep-alive connection as `nvs serve` serves it, make their case's
    /// recorded number of allocations on the core.
    ///
    /// [`HELLO_WARM`] requests go first and [`HELLO_COUNTED`] are counted, as
    /// in [`a_served_request_allocates_its_recorded_count`], so a count that
    /// grows with the requests served does not divide evenly.
    #[cfg(debug_assertions)]
    #[test]
    fn a_served_compare_case_allocates_its_recorded_count() {
        let compiler = Arc::new(Compiler::default());
        let mut failed = Vec::new();
        for case in COMPARE_CASES {
            let (_dir, entry) = a_compiled_program(
                &format!("serve-{}-allocations", case.name),
                case.source,
                &compiler,
            );
            let asked = HELLO_WARM + HELLO_COUNTED + 1;
            let (readings, bodies) =
                one_connection_through_the_slot(&entry, &compiler, asked, case.way, |_| {});
            assert!(
                bodies.iter().all(|body| body.starts_with(case.starts)),
                "{}: {:?}",
                case.name,
                bodies.first()
            );
            let over =
                readings[HELLO_WARM + HELLO_COUNTED].allocations - readings[HELLO_WARM].allocations;
            println!(
                "allocations per served {} request: {} (and {} over)",
                case.name,
                over / HELLO_COUNTED,
                over % HELLO_COUNTED
            );
            if over != case.allocations * HELLO_COUNTED {
                failed.push(format!(
                    "{HELLO_COUNTED} served {} requests made {over} allocations, and each is \
                     held to {}",
                    case.name, case.allocations
                ));
            }
        }
        assert!(failed.is_empty(), "{failed:#?}");
    }

    /// Every allocation of one warm served `hello` request has a row.
    #[cfg(debug_assertions)]
    #[test]
    fn every_allocation_of_a_served_request_has_a_row() {
        let compiler = Arc::new(Compiler::default());
        let (_dir, entry) = a_compiled_program("serve-hello-rows", HELLO, &compiler);
        let way = Way {
            watch: Some(HELLO_WARM),
            ..Way::served("")
        };
        let (_readings, bodies) =
            one_connection_through_the_slot(&entry, &compiler, HELLO_WARM + 2, way, |_| {});
        assert!(bodies.iter().all(|body| body == "hello, world\n"));
        let noted = NOTED.with(|noted| std::mem::take(&mut *noted.borrow_mut()));
        let mut taken = vec![false; HELLO_ROWS.len()];
        for (bytes, trace) in &noted {
            let frames = frames_above_the_allocator(trace);
            let shown = frames
                .iter()
                .take(6)
                .map(|frame| frame.name.as_str())
                .collect::<Vec<_>>()
                .join("\n    ");
            let site = frames.iter().find_map(|frame| {
                let rows = HELLO_ROWS
                    .iter()
                    .enumerate()
                    .filter(|(_, row)| row.names(frame))
                    .collect::<Vec<_>>();
                (!rows.is_empty()).then_some(rows)
            });
            let Some(rows) = site else {
                panic!("an allocation of {bytes} B has no row:\n    {shown}");
            };
            let (_, first) = rows[0];
            assert!(
                first.kept,
                "an allocation of {bytes} B was made at {}, whose row is removed:\n    {shown}",
                first.site
            );
            let Some(&(at, _)) = rows.iter().find(|(at, _)| !taken[*at]) else {
                panic!(
                    "{} made more allocations than its {} rows; this one is {bytes} B:\n    {shown}",
                    first.site,
                    rows.len()
                );
            };
            taken[at] = true;
        }
        let unmade = HELLO_ROWS
            .iter()
            .zip(&taken)
            .filter(|(row, taken)| row.kept && !**taken)
            .map(|(row, _)| row.site)
            .collect::<Vec<_>>();
        assert!(
            unmade.is_empty(),
            "these kept rows made no allocation, so they are removed now: {unmade:?}"
        );
    }

    /// One allocation of a served `hello` request: the function that makes
    /// it, whether it is still made, and why.
    #[cfg(debug_assertions)]
    struct Row {
        /// The innermost function that makes the allocation, by its path.
        site: &'static str,
        /// The source file `site` is in, from the repository root. Empty for
        /// a function of a dependency, whose frame may have no file.
        file: &'static str,
        /// Whether the request still makes it.
        kept: bool,
        /// Why the answer needs it, or how it was removed.
        #[expect(dead_code, reason = "read by a person; the test reads the other three")]
        why: &'static str,
    }

    #[cfg(debug_assertions)]
    impl Row {
        /// Whether `frame` is a frame of this row's function: it has the
        /// same own name, and it is in the same file when the row names one.
        fn names(&self, frame: &Frame) -> bool {
            own_name(&frame.name) == own_name(self.site)
                && (self.file.is_empty()
                    || frame
                        .file
                        .as_deref()
                        .is_some_and(|file| file.ends_with(self.file)))
        }
    }

    /// Every allocation of one warm served `hello` request, in the order the
    /// request makes them.
    #[cfg(debug_assertions)]
    const HELLO_ROWS: &[Row] = &[
        Row {
            site: "nvs::script::program_over",
            file: "crates/nvs-cli/src/script.rs",
            kept: true,
            why: "the program is a boxed closure the isolate owns, over the shared unit",
        },
        Row {
            site: "nvs_runtime::ctx::inbound::Head::with_capacity",
            file: "crates/nvs-runtime/src/ctx/inbound.rs",
            kept: true,
            why: "the program's own copy of the method and the path",
        },
        Row {
            site: "nvs_runtime::ctx::inbound::Head::with_capacity",
            file: "crates/nvs-runtime/src/ctx/inbound.rs",
            kept: true,
            why: "the offsets into that copy",
        },
        Row {
            site: "nvs_runtime::ctx::inbound::Inbound::new",
            file: "crates/nvs-runtime/src/ctx/inbound.rs",
            kept: true,
            why: "the head the program reads, shared by the carrier and the program",
        },
        Row {
            site: "nvs_host::isolate::Isolate::answering",
            file: "crates/nvs-host/src/isolate.rs",
            kept: true,
            why: "the carrier, boxed into the isolate",
        },
        Row {
            site: "nvs_runtime::ctx::inbound::SseSlot::new",
            file: "crates/nvs-runtime/src/ctx/inbound.rs",
            kept: true,
            why: "the event-stream cell; nothing on the request path is made on first use",
        },
        Row {
            site: "nvs_runtime::stream::BodySlot::new",
            file: "crates/nvs-runtime/src/stream.rs",
            kept: true,
            why: "the streamed-body cell, on the same terms",
        },
        Row {
            site: "nvs_runtime::ctx::Ctx::reroot",
            file: "crates/nvs-runtime/src/ctx/safepoint.rs",
            kept: true,
            why: "a fresh tree for the connection's context, so no state reaches the next request",
        },
        Row {
            site: "nvs_runtime::ctx::Ctx::in_trace",
            file: "crates/nvs-runtime/src/ctx/wiring.rs",
            kept: true,
            why: "the isolate's tree state, which its limits and its safepoint word live in",
        },
        Row {
            site: "nvs_runtime::ctx::Ctx::in_trace",
            file: "crates/nvs-runtime/src/ctx/wiring.rs",
            kept: true,
            why: "the isolate's deadline word, which the watchdog reads",
        },
        Row {
            site: "nvs_runtime::ctx::Ctx::sharing",
            file: "crates/nvs-runtime/src/ctx/wiring.rs",
            kept: true,
            why: "the isolate's own list of live objects",
        },
        Row {
            site: "nvs_host::isolate::Isolate::start",
            file: "crates/nvs-host/src/isolate.rs",
            kept: true,
            why: "the isolate's task, with its context",
        },
        Row {
            site: "nvs_host::isolate::Isolate::start",
            file: "crates/nvs-host/src/isolate.rs",
            kept: true,
            why: "the wake the connection is woken by when the program ends",
        },
        Row {
            site: "nvs_host::isolate::start_as_task",
            file: "crates/nvs-host/src/isolate.rs",
            kept: true,
            why: "the cell the completion is filed in",
        },
        Row {
            site: "nvs_host::isolate::start_as_task",
            file: "crates/nvs-host/src/isolate.rs",
            kept: true,
            why: "the flag that says the program ended",
        },
        Row {
            site: "nvs_host::scheduler::spawn_child_ordered",
            file: "crates/nvs-host/src/scheduler.rs",
            kept: true,
            why: "the child task's entry on the scheduler",
        },
        Row {
            site: "nvs_host::isolate::start_as_task",
            file: "crates/nvs-host/src/isolate.rs",
            kept: true,
            why: "the child task's body",
        },
        Row {
            site: "nvs_host::scheduler::Scheduler::drain_pending",
            file: "crates/nvs-host/src/scheduler.rs",
            kept: false,
            why: "the spawns are started in place, with no list split in two",
        },
        Row {
            site: "nvs_host::watchdog::Local::publish",
            file: "crates/nvs-host/src/watchdog.rs",
            kept: true,
            why: "the handle the watchdog stops the request with",
        },
        Row {
            site: "nvs_runtime::ctx::output::append_asked",
            file: "crates/nvs-runtime/src/ctx/output.rs",
            kept: true,
            why: "the answer's bytes, which ask the memory limit before the buffer grows",
        },
        Row {
            site: "nvs_host::scheduler::Wake::wake",
            file: "crates/nvs-host/src/scheduler.rs",
            kept: false,
            why: "the list of wakes keeps its buffer",
        },
        Row {
            site: "nvs_host::scheduler::Scheduler::run",
            file: "crates/nvs-host/src/scheduler.rs",
            kept: false,
            why: "the list of ended tasks is drained in place",
        },
        Row {
            site: "nvs_server::serve::answer",
            file: "crates/nvs-server/src/serve.rs",
            kept: false,
            why: "the default content type is a static header value",
        },
        Row {
            site: "http::header::map::HeaderMap::try_reserve_one",
            file: "",
            kept: true,
            why: "the response's header indices",
        },
        Row {
            site: "http::header::map::HeaderMap::try_reserve_one",
            file: "",
            kept: true,
            why: "the response's header entries",
        },
        Row {
            site: "nvs_runtime::trace_context::TraceContext::traceparent",
            file: "crates/nvs-runtime/src/trace_context.rs",
            kept: false,
            why: "the value is written on the stack",
        },
        Row {
            site: "nvs_server::trace::respond",
            file: "crates/nvs-server/src/trace.rs",
            kept: true,
            why: "the traceresponse header's value",
        },
        Row {
            site: "http::header::map::HeaderMap::drain",
            file: "",
            kept: true,
            why: "hyper drains the response's headers as it writes them, and `http` boxes the \
                  map's part for repeated names on the first drain, empty or not",
        },
        Row {
            site: "bytes::bytes_mut::BytesMut::promote_to_shared",
            file: "",
            kept: true,
            why: "hyper shares its read buffer with the head it parsed",
        },
        Row {
            site: "hyper::proto::h1::io::Buffered::poll_read_from_io",
            file: "",
            kept: true,
            why: "hyper reads ahead for a client that hangs up, while the head shares the buffer",
        },
        Row {
            site: "nvs_server::serve::serve_connection",
            file: "crates/nvs-server/src/serve.rs",
            kept: true,
            why: "the path for the access line, which outlives the request's head",
        },
    ];

    /// How many rows of [`HELLO_ROWS`] are kept.
    #[cfg(debug_assertions)]
    const fn kept_rows() -> usize {
        let mut kept = 0;
        let mut at = 0;
        while at < HELLO_ROWS.len() {
            if HELLO_ROWS[at].kept {
                kept += 1;
            }
            at += 1;
        }
        kept
    }

    /// A served request whose body arrived with its head reads its core's CPU
    /// clock [`BODY_CLOCK_READS`] times.
    #[cfg(debug_assertions)]
    #[test]
    fn a_request_with_a_body_reads_the_core_clock_once() {
        let compiler = Arc::new(Compiler::default());
        let (_dir, entry) = a_compiled_program(
            "serve-body-clock",
            "<?nvs\necho Core\\Str::length(Core\\Request::body());\n",
            &compiler,
        );
        let way = Way::served("a body that arrived with its head");
        let (readings, bodies) =
            one_connection_through_the_slot(&entry, &compiler, 2 + 20 + 1, way, |_| {});
        let length = way.body.len().to_string();
        assert!(bodies.iter().all(|body| *body == length), "{bodies:?}");
        let over = readings[2 + 20].clock_reads - readings[2].clock_reads;
        println!("core clock readings per request with a body: {over} over 20");
        assert_eq!(
            over,
            BODY_CLOCK_READS * 20,
            "20 requests with a body read the core's clock {over} times, and each is held to \
             {BODY_CLOCK_READS}"
        );
    }

    /// The program of the three body tests below: it prints how many bytes
    /// of body it read.
    #[cfg(debug_assertions)]
    const BODY_LENGTH: &str = "<?nvs\necho Core\\Str::length(Core\\Request::body());\n";

    /// A served request whose body arrived in the same write as its head
    /// reaches the program with no park: the connection's one early poll
    /// gives the program the body, and its end comes with it.
    #[cfg(debug_assertions)]
    #[test]
    fn a_body_that_arrived_with_its_head_reaches_the_program_with_no_park() {
        let compiler = Arc::new(Compiler::default());
        let (_dir, entry) = a_compiled_program("serve-body-no-park", BODY_LENGTH, &compiler);
        let way = Way::served("a body that arrived with its head");
        let (readings, bodies) =
            one_connection_through_the_slot(&entry, &compiler, 2 + 20 + 1, way, |_| {});
        let length = way.body.len().to_string();
        assert!(bodies.iter().all(|body| *body == length), "{bodies:?}");
        let parks = readings[2 + 20].body_parks - readings[2].body_parks;
        assert_eq!(
            parks, 0,
            "20 requests whose body came with the head parked {parks} times for it"
        );
    }

    /// A served request whose body arrives in two writes, the second sent
    /// only once the handler has run, still gives the program the whole body.
    #[cfg(debug_assertions)]
    #[test]
    fn a_body_that_arrives_late_is_still_read_whole() {
        let compiler = Arc::new(Compiler::default());
        let (_dir, entry) = a_compiled_program("serve-body-late", BODY_LENGTH, &compiler);
        let way = Way {
            late: 12,
            ..Way::served("a body whose last part arrives after its head")
        };
        let (_readings, bodies) =
            one_connection_through_the_slot(&entry, &compiler, 4, way, |_| {});
        let length = way.body.len().to_string();
        assert!(bodies.iter().all(|body| *body == length), "{bodies:?}");
    }

    /// A served request with `Expect: 100-continue` whose program never reads
    /// the body is answered with no `100 Continue` first: the connection does
    /// not poll a body the program has not asked for. The harness checks that
    /// the first head the client reads is the `200`.
    #[cfg(debug_assertions)]
    #[test]
    fn a_request_that_expects_continue_is_not_read_before_the_program_asks() {
        let compiler = Arc::new(Compiler::default());
        let (_dir, entry) = a_compiled_entry("serve-body-expect", "unread", &compiler);
        let way = Way {
            expect: true,
            ..Way::served("a body the client sends only after 100 Continue")
        };
        let (_readings, bodies) =
            one_connection_through_the_slot(&entry, &compiler, 1, way, |_| {});
        assert_eq!(bodies, ["unread"]);
    }

    /// The writes one keep-alive request makes to cache lines every core
    /// shares, counted by `nvs_diagnostics::shared` on the serving thread.
    ///
    /// One client sends two warm-up requests down one connection, then
    /// [`SHARED_FIRST`] and [`SHARED_SECOND`] more, and one last request that
    /// closes it ([`one_connection_through_the_slot`]). The count per request
    /// is the same over both spans, so nothing in it grows with the requests
    /// served, and it is at most [`SHARED_WRITES`].
    ///
    /// Debug builds only, because the counter exists only there.
    #[cfg(debug_assertions)]
    #[test]
    fn a_keep_alive_request_makes_its_counted_shared_writes() {
        let compiler = Arc::new(Compiler::default());
        let (_dir, entry) = a_compiled_entry("serve-shared-writes", "counted", &compiler);
        let asked = 2 + SHARED_FIRST + SHARED_SECOND + 1;
        let (readings, _bodies) =
            one_connection_through_the_slot(&entry, &compiler, asked, Way::BARE, |_| {});
        let warm = readings[2].shared;
        let first = readings[2 + SHARED_FIRST].shared;
        let second = readings[2 + SHARED_FIRST + SHARED_SECOND].shared;
        let over_first = first.since(warm);
        let over_second = second.since(first);
        let per_request = over_first.per(SHARED_FIRST as u64);
        println!("shared writes per keep-alive request:\n{per_request}");
        assert!(
            over_first == per_request.times(SHARED_FIRST as u64)
                && over_second == per_request.times(SHARED_SECOND as u64),
            "the shared writes grew with the requests served: over {SHARED_FIRST} requests\n\
             {over_first}\nand over {SHARED_SECOND} requests\n{over_second}"
        );
        assert!(
            per_request.total() <= SHARED_WRITES,
            "a keep-alive request made {} shared writes, over the {SHARED_WRITES} it is held \
             to:\n{per_request}",
            per_request.total()
        );
    }

    /// `rule:testing/perf-two-mechanisms`: a request for a mount's own entry
    /// reads the core's slot for the row, so after a warm-up, 20 requests take
    /// no lock of the configuration holder, a publish or the compile cache.
    #[cfg(debug_assertions)]
    #[test]
    fn a_mounts_entry_is_read_from_its_cores_record_without_a_lock() {
        use nvs_diagnostics::shared::Line;

        let compiler = Arc::new(Compiler::default());
        let (_dir, entry) = a_compiled_entry("serve-slot-no-lock", "slot", &compiler);
        let (readings, bodies) =
            one_connection_through_the_slot(&entry, &compiler, 2 + 20 + 1, Way::BARE, |_| {});
        assert!(bodies.iter().all(|body| body == "slot"), "{bodies:?}");
        let over = readings[2 + 20].shared.since(readings[2].shared);
        for line in [
            Line::CurrentLock,
            Line::PublishLock,
            Line::PolicyLock,
            Line::UnitsLock,
        ] {
            assert_eq!(
                over.on(line),
                0,
                "20 requests for a mount's entry wrote the {line:?} line:\n{over}"
            );
        }
    }

    /// `rule:config/an-edit-reaches-the-next-request-without-a-restart` on one
    /// core: the entry is rewritten and the cache checks it between two
    /// requests on one connection. The core's slot was read under the old
    /// epoch, so the second request reads it again and runs the new program.
    #[cfg(debug_assertions)]
    #[test]
    fn a_unit_swapped_between_two_requests_on_one_core_reaches_the_second() {
        let config: nvs_config::tree::Config = toml::from_str(
            "[opcache]\nvalidate = \"hash\"\nrevalidate_freq = \"0s\"\nsettle = \"0s\"\n",
        )
        .expect("the fixture deserializes");
        let compiler = Arc::new(Compiler::new(&config));
        let (_dir, entry) = a_compiled_entry("serve-slot-swap", "old", &compiler);
        let rewrite = {
            let compiler = Arc::clone(&compiler);
            let entry = entry.clone();
            move |_at: usize| {
                std::fs::write(&entry, "<?nvs\necho \"new\";\n").expect("the entry is writable");
                compiler.revalidate();
            }
        };
        let (_readings, bodies) =
            one_connection_through_the_slot(&entry, &compiler, 2, Way::BARE, rewrite);
        assert_eq!(
            bodies,
            ["old", "new"],
            "the second request did not run the swapped unit"
        );
    }

    /// `rule:routing/a-gate-answers-around-every-handler`'s rerun reads the
    /// request the first run read, from the same buffer: the head is shared,
    /// not copied, and the peer is the same.
    #[test]
    fn a_dispatching_units_rerun_shares_the_first_runs_head() {
        let mut lines = hyper::HeaderMap::new();
        lines.append(
            "host",
            hyper::header::HeaderValue::from_static("example.com"),
        );
        lines.append(
            "accept",
            hyper::header::HeaderValue::from_static("text/html"),
        );
        lines.append(
            "accept",
            hyper::header::HeaderValue::from_static("application/json"),
        );
        let origin = nvs_server::forwarded::walk(
            nvs_server::Arrival::Tcp("192.0.2.7".parse().expect("an address")),
            &nvs_server::Trusted::none(),
            &lines,
        )
        .expect("an untrusted peer is never refused");
        let first = super::carrier(
            "POST",
            "/orders",
            "page=2",
            || {
                lines
                    .iter()
                    .map(|(name, value)| (name.as_str(), value.as_bytes()))
            },
            origin,
        );
        let rerun = super::rerun_carrier(Rc::clone(first.head()), origin);
        assert!(
            Rc::ptr_eq(first.head(), rerun.head()),
            "the rerun copied the head"
        );
        assert_eq!(
            (rerun.method(), rerun.path(), rerun.query()),
            ("POST", "/orders", "page=2")
        );
        assert_eq!(
            rerun.headers().collect::<Vec<_>>(),
            first.headers().collect::<Vec<_>>()
        );
        assert_eq!(rerun.headers().len(), 3);
        assert_eq!(
            (rerun.client(), rerun.scheme()),
            (first.client(), first.scheme())
        );
    }

    /// How many requests [`a_keep_alive_request_makes_its_counted_shared_writes`]
    /// counts over first.
    #[cfg(debug_assertions)]
    const SHARED_FIRST: usize = 20;

    /// How many requests it counts over second.
    #[cfg(debug_assertions)]
    const SHARED_SECOND: usize = 40;

    /// How many shared writes one keep-alive request may make: 16 measured,
    /// since the door reads its core's record and the handler reads its row's
    /// slot. What remains, line by line:
    ///
    /// - `snapshot`, 6: the request's own reference to its entry's snapshot,
    ///   the context's clone at `set_config`, and the copy `Ctx::isolate` makes.
    /// - `unit`, 8: the program's reference to the unit, and the statics, the
    ///   class table, the id and the query sites `program_over` installs.
    /// - `admit`, 2: the in-flight count.
    ///
    /// No lock line is written. A change that removes a counted site lowers
    /// this to what the test prints.
    #[cfg(debug_assertions)]
    const SHARED_WRITES: u64 = 16;

    /// An address on the loopback nothing is listening on, taken from the
    /// platform and given straight back so the boot under test is what binds it.
    fn a_free_address() -> SocketAddr {
        std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .expect("the loopback has a free port")
            .local_addr()
            .expect("a bound listener knows its own address")
    }

    /// How long the client below waits on a server that may already have
    /// stopped: a loaded machine is not the failure this case is looking for,
    /// and a run that stopped answering has to fail rather than hang.
    const CLIENT_PATIENCE: Duration = Duration::from_secs(20);

    /// The idle waits the connection below is given, shortened for this case
    /// from the deployment defaults.
    ///
    /// **Neither is what bounds the close.** A connection idle between one
    /// response and the next request closes the moment it sees the drain
    /// (`nvs_server::io`'s `ending_at_drain`), so the wait it was parked in
    /// never expires. They are short so that a run in which the drain did not
    /// end that wait fails inside `CLIENT_PATIENCE` rather than passing
    /// slowly, and both are set because which of the two is armed in that gap
    /// is `nvs_server::io`'s business and not this case's. What it asserts is
    /// unaffected either way: the close is the connection's own, and it
    /// arrives without a reset.
    const KEPT_ALIVE_FOR: Duration = Duration::from_millis(250);

    /// One response head off the wire, read a byte at a time so that nothing
    /// after it is taken with it — what the case asserts next is that the
    /// server writes nothing more.
    fn head_from(socket: &mut std::net::TcpStream) -> String {
        let mut head = Vec::new();
        let mut byte = [0_u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            let got = socket
                .read(&mut byte)
                .expect("the response could not be read");
            assert_eq!(got, 1, "the connection ended before its response head did");
            head.push(byte[0]);
        }
        String::from_utf8(head).expect("a response head is text")
    }

    /// An accept loop that panics starts again, and the connection it had accepted is answered.
    #[test]
    fn an_accept_loop_that_panics_starts_again_and_keeps_its_connections() {
        let mut listener =
            nvs_host::NvsListener::bind(a_free_address()).expect("the loopback refused a listener");
        let addr = listener
            .local_addr()
            .expect("a bound listener knows its own address");
        let client = std::thread::spawn(move || {
            [(); 2].map(|()| {
                let mut socket =
                    std::net::TcpStream::connect(addr).expect("the loopback refused a socket");
                socket
                    .set_read_timeout(Some(CLIENT_PATIENCE))
                    .expect("the socket refused a read timeout");
                socket
                    .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                    .expect("the request could not be written");
                head_from(&mut socket)
            })
        });

        let serving = nvs_server::Serving::new(
            Arc::new(nvs_server::Admission::new(&nvs_server::Ceiling::of(
                &nvs_config::server::Capacity {
                    configured: u64::MAX,
                    per_request: None,
                    budget: None,
                },
            ))),
            Arc::new(nvs_server::Secure::of(None)),
            Arc::new(nvs_server::Trusted::of(&[]).0),
            Arc::new(nvs_server::Cors::of(None)),
            Arc::default(),
        );
        let handler = Rc::new(
            |_request: nvs_server::Request<nvs_server::Incoming>,
             _origin: nvs_server::Origin,
             _: &nvs_server::Record| { nvs_server::Reply::healthy() },
        );
        let draining = nvs_server::Draining::detached();
        let accepted = Rc::new(Cell::new(0_usize));
        let mut sched = nvs_host::Scheduler::new();
        let installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, {
            let accepted = Rc::clone(&accepted);
            move |_ctx| {
                super::kept_accepting("a test's listener", || {
                    nvs_server::serve_on_this_core(
                        &mut listener,
                        &handler,
                        nvs_config::server::Waits::default(),
                        &serving,
                        &draining,
                        |_note| {},
                        || {
                            accepted.set(accepted.get() + 1);
                            assert!(accepted.get() > 1, "the first accept panics");
                            ControlFlow::Break(())
                        },
                    )
                })
                .expect("the accept loop failed");
            }
        });
        loop {
            match nvs_host::run_until_idle(&mut sched) {
                Ok(report) if report.parked > 0 => {}
                Ok(_) => break,
                Err(error) => panic!("the scheduler stopped: {error}"),
            }
        }
        drop(installed);

        for head in client.join().expect("the client thread panicked") {
            assert!(head.starts_with("HTTP/1.1 200 OK\r\n"), "{head}");
        }
        assert_eq!(accepted.get(), 2);
    }

    /// A core that is torn down while its accept loop waits does not start that loop again.
    #[test]
    fn an_accept_loop_that_is_torn_down_does_not_start_again() {
        let runs = Rc::new(Cell::new(0_usize));
        let ended = Rc::new(Cell::new(false));
        let mut sched = nvs_host::Scheduler::new();
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, {
            let runs = Rc::clone(&runs);
            let ended = Rc::clone(&ended);
            move |_ctx| {
                let _served = super::kept_accepting("a test's listener", || {
                    runs.set(runs.get() + 1);
                    nvs_host::suspend_current(nvs_host::Waiting::Parked);
                    Ok(())
                });
                ended.set(true);
            }
        });
        assert_eq!(sched.run().parked, 1, "the loop did not wait");
        drop(sched);
        assert_eq!(runs.get(), 1, "the teardown started the loop again");
        assert!(!ended.get(), "code after the loop ran in the teardown");
    }

    /// `rule:concurrency/a-drain-closes-a-connection-cleanly` end to end, from
    /// the seam the operating system's handler calls: the delivery begins the
    /// process's drain, the accept loop parked in `accept` on another thread is
    /// told rather than finding out at its next connection, and the connection
    /// already handed over ends in a clean close.
    ///
    /// **Nothing else could have stopped this loop.** Its `keep_serving` seam
    /// answers `Continue` for ever, so the return asserted below is the drain's
    /// and only the drain's — and the drain is the **process's** bit, which
    /// every other case in this binary avoids on purpose
    /// ([`crate::worker`]'s cases say why). Here it is the subject: a signal
    /// handler is handed no server, so the bit it writes has to be the one a
    /// worker takes for itself.
    ///
    /// The close is asserted as *what the client's socket saw*, since that is
    /// the whole of the rule: end of stream after a response that was finished,
    /// never a reset, and nothing written after the head that was already sent.
    // covers: tools:server/stopping-and-reloading-the-drain
    #[test]
    fn a_terminating_signal_drains_serve_and_every_connection_closes_cleanly() {
        let _in_turn = crate::stop::ONE_STOP_AT_A_TIME.lock();
        crate::stop::on_termination().expect("this process's terminating signals arm");
        let mut listener =
            nvs_host::NvsListener::bind(a_free_address()).expect("the loopback refused a listener");
        let addr = listener
            .local_addr()
            .expect("a bound listener knows its own address");

        // The client is a thread because this one is about to be the server. It
        // asks for one response, keeps the connection — no `Connection: close`,
        // so what closes it is the server's own decision and not the request's
        // — and only then asks the process to stop.
        let client = std::thread::spawn(move || {
            let mut socket =
                std::net::TcpStream::connect(addr).expect("the loopback refused a socket");
            socket
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            socket
                .write_all(b"GET /healthz HTTP/1.1\r\nHost: localhost\r\n\r\n")
                .expect("the request could not be written");
            let answered = head_from(&mut socket);
            // The delivery itself, made from a thread that is not a core's —
            // which is where a signal handler's call comes from.
            crate::stop::deliver();
            let mut after = Vec::new();
            let closed = socket.read_to_end(&mut after);
            (answered, after, closed)
        });

        let serving = nvs_server::Serving::new(
            Arc::new(nvs_server::Admission::new(&nvs_server::Ceiling::of(
                &nvs_config::server::Capacity {
                    configured: u64::MAX,
                    per_request: None,
                    budget: None,
                },
            ))),
            Arc::new(nvs_server::Secure::of(None)),
            Arc::new(nvs_server::Trusted::of(&[]).0),
            Arc::new(nvs_server::Cors::of(None)),
            Arc::default(),
        );
        let handler = Rc::new(
            |_request: nvs_server::Request<nvs_server::Incoming>,
             _origin: nvs_server::Origin,
             _: &nvs_server::Record| { nvs_server::Reply::healthy() },
        );
        let waits = nvs_config::server::Waits {
            header: KEPT_ALIVE_FOR,
            keepalive: KEPT_ALIVE_FOR,
            ..nvs_config::server::Waits::default()
        };
        let draining = nvs_server::Draining::process();
        let returned = Rc::new(Cell::new(false));
        let mut sched = nvs_host::Scheduler::new();
        let installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, {
            let draining = draining.clone();
            let returned = Rc::clone(&returned);
            move |_ctx| {
                nvs_server::serve_on_this_core(
                    &mut listener,
                    &handler,
                    waits,
                    &serving,
                    &draining,
                    |_note| {},
                    || ControlFlow::Continue(()),
                )
                .expect("the accept loop failed");
                returned.set(true);
            }
        });
        // The same loop `serve_on_worker` turns, and for its reason: the accept
        // loop is a parked task for as long as it is serving, so a report with
        // anything still parked is a turn to take rather than an end.
        loop {
            match nvs_host::run_until_idle(&mut sched) {
                Ok(report) if report.parked > 0 => {}
                Ok(_) => break,
                Err(error) => panic!("the scheduler stopped: {error}"),
            }
        }
        drop(installed);

        let (answered, after, closed) = client.join().expect("the client thread panicked");
        assert!(
            answered.starts_with("HTTP/1.1 200 OK\r\n"),
            "the request made before the stop was not answered: {answered}"
        );
        assert!(
            draining.is_draining(),
            "the delivery did not begin this process's drain"
        );
        assert!(
            returned.get(),
            "the accept loop was still accepting after the drain began"
        );
        let after = String::from_utf8_lossy(&after).into_owned();
        assert_eq!(
            after, "",
            "the drained server wrote something after the response it had already finished"
        );
        closed.expect("the drained connection ended in a reset rather than a clean close");
    }

    /// A directory of this case's own holding `files`, and what [`table_for`]
    /// answers for a start over its `nvs.toml` that names `named` — or no file,
    /// for `None`. `{root}` in `toml` is the directory, written as a TOML literal
    /// string because a Windows path is backslashes.
    fn table_over(
        case: &str,
        toml: &str,
        files: &[&str],
        named: Option<&str>,
    ) -> Result<Vec<Mounted>, NoTable> {
        let beside = std::env::current_exe().expect("the test binary knows its own path");
        let dir = beside
            .parent()
            .expect("a test binary sits in a directory")
            .join(format!("nvs-serve-{}-{case}", std::process::id()));
        drop(std::fs::remove_dir_all(&dir));
        for file in files {
            let path = dir.join(file);
            std::fs::create_dir_all(path.parent().expect("a file in the case's directory"))
                .expect("a scratch directory of this case's own");
            std::fs::write(&path, "fn main(): void {}\n").expect("an entry of this case's own");
        }
        std::fs::create_dir_all(&dir).expect("a scratch directory of this case's own");
        let root = dir.join("nvs.toml");
        std::fs::write(
            &root,
            toml.replace("{root}", &format!("'{}'", dir.display())),
        )
        .expect("a tree of this case's own");
        let named = named.map(|file| dir.join(file));
        let mut sources = nvs_diagnostics::SourceMap::new();
        let (snapshot, origins) = crate::config::boot_origins(
            std::slice::from_ref(&root),
            named.as_deref(),
            &mut sources,
            crate::config::Init::Never,
        )
        .expect("the tree this case wrote resolves");
        table_for(
            named.as_deref(),
            &snapshot,
            &origins,
            &crate::config::LocalFiles,
        )
    }

    /// A start that names no file serves the configuration's table whole, and a
    /// named file still has to be in it. This is the deployment a `scan` mounts
    /// many modules for: none of them is named to start it.
    #[test]
    fn a_start_with_no_file_serves_every_mount_the_configuration_writes() {
        let toml = "[server]\nroot = {root}\n\n[[server.mount]]\nscan = \"*/public/index.nvs\"\n\
                    prefix = \"/{1:lower}\"\n";
        let files = [
            "Blog/public/index.nvs",
            "Shop/public/index.nvs",
            "loose.nvs",
        ];

        let Ok(mounts) = table_over("scan-no-file", toml, &files, None) else {
            panic!("a start that named no file had no table over two scanned modules")
        };
        let prefixes: Vec<&str> = mounts.iter().map(|mount| mount.prefix.as_str()).collect();
        assert_eq!(prefixes, ["/blog", "/shop"]);

        let Ok(mounts) = table_over(
            "scan-one-named",
            toml,
            &files,
            Some("Shop/public/index.nvs"),
        ) else {
            panic!("a named file the scan mounts was refused")
        };
        assert_eq!(
            mounts.len(),
            2,
            "naming one entry still serves the whole table"
        );

        let Err(NoTable::Said(refusal)) = table_over("scan-loose", toml, &files, Some("loose.nvs"))
        else {
            panic!("a named file the table does not mount was served")
        };
        assert!(refusal.contains("is not one of the 2 entries"), "{refusal}");
    }

    /// With no file named and no block written the start is refused, even over
    /// a disk that holds the implicit mount's `public/index.nvs`: nothing runs
    /// that neither the command line nor the configuration named. A `scan` that
    /// matched nothing is refused as a table of nothing.
    // covers: tools:server/nvs-serve
    #[test]
    fn a_start_with_no_file_and_no_mounts_is_refused() {
        let toml = "[server]\nroot = {root}\n";

        let Err(NoTable::Said(refusal)) =
            table_over("no-mounts", toml, &["public/index.nvs"], None)
        else {
            panic!("a start that named nothing was given a table")
        };
        assert!(refusal.contains("nvs serve <file>"), "{refusal}");
        assert!(refusal.contains("[[server.mount]]"), "{refusal}");

        let scan = "[server]\nroot = {root}\n\n[[server.mount]]\nscan = \"*/public/index.nvs\"\n\
                    prefix = \"/{1}\"\n";
        let Err(NoTable::Said(refusal)) = table_over("scan-empty", scan, &[], None) else {
            panic!("a scan that matched nothing produced a table")
        };
        assert!(refusal.contains("mounts nothing"), "{refusal}");
    }

    /// A tree of this case's own on disk, the [`crate::reload::Process`]
    /// serving it, and the path of its `nvs.toml` — the reload driven below is
    /// the real one, which re-resolves these files exactly as the boot that
    /// wrote them would.
    ///
    /// The drain is `Draining::detached` because this server's stopping is not
    /// this process's, and this process's is what the case stops afterwards.
    /// The directory is private, because a reload checks who may write each
    /// file it reads. It is deleted when the returned guard drops.
    fn a_server_over(
        case: &str,
        told: &Notify,
    ) -> (
        crate::reload::Process,
        std::path::PathBuf,
        nvs_repo::Scratch,
    ) {
        let scratch = nvs_repo::scratch_private(&format!("nvs-serve-{case}"));
        let dir = nvs_config::trust::canonical(&scratch).expect("the case's directory is there");
        let root = dir.join("nvs.toml");
        std::fs::write(&root, "[limits]\nmemory = \"64M\"\n").expect("a tree of this case's own");
        let entry = dir.join("app.nvs");
        std::fs::write(&entry, "fn main(): void {}\n")
            .expect("an entry file for the tree to be about");
        let mut sources = nvs_diagnostics::SourceMap::new();
        let (snapshot, _) = crate::config::boot_origins(
            std::slice::from_ref(&root),
            Some(&entry),
            &mut sources,
            crate::config::Init::Never,
        )
        .expect("the tree this case wrote resolves");
        let current = Arc::new(nvs_config::snapshot::Current::new(snapshot));
        let capacity = nvs_config::server::capacity_for(&current.load().config, &BTreeMap::new())
            .expect("a tree that named no ceiling has this machine's");
        let process = crate::reload::Process::new(
            Arc::clone(&current),
            nvs_config::Roots::Files(vec![root.clone()]),
            Arc::new(Compiler::default()),
            Arc::new(nvs_server::Admission::new(&nvs_server::Ceiling::of(
                &capacity,
            ))),
            nvs_server::Draining::detached(),
            told.clone(),
        );
        (process, root, scratch)
    }

    /// The four states a `Type=notify` unit is owed, in the order a served life
    /// sends them and each taken from the call the process itself makes:
    /// [`listening`] is the boot's last act, `Process::noticed` is where the
    /// configuration check starts every reload, and [`crate::stop::deliver`] is
    /// what a terminating signal ends in.
    ///
    /// **The manager is a recording sink rather than a datagram socket**,
    /// because a case may not assume it is running under systemd — and on
    /// Windows there is no socket of that kind to bind at all. What is asserted
    /// is still the protocol's own lines, so the seam is the only thing
    /// standing in.
    ///
    /// The reload is the real one over a real tree that was saved with a new
    /// value, so the pair around it is the pair a reload in a running server
    /// produces rather than two calls a case made in the right order.
    #[test]
    fn sd_notify_messages_are_ready_then_reloading_and_ready_then_stopping() {
        let _in_turn = crate::stop::ONE_STOP_AT_A_TIME.lock();
        let (told, sent) = crate::service::recording();
        told.install();

        let listener =
            std::net::TcpListener::bind(a_free_address()).expect("the loopback refused a listener");
        listening(&[Socket::Tcp(listener).named()], "app.nvs", &told);

        let (process, root, _scratch) = a_server_over("sd-notify", &told);
        std::fs::write(&root, "[limits]\nmemory = \"128M\"\n")
            .expect("the tree this case wrote saves again");
        process.noticed(std::slice::from_ref(&root));

        // The stop a terminating signal's thread ends in, over a drain of this
        // case's own: the process's bit is begun once for the life of a binary
        // and the case that owns it is the one above, while the manager told
        // here is the process's either way.
        crate::stop::deliver_to(&nvs_server::Draining::detached());

        // A copy, so the assertion runs without the lock on the sink every
        // later stop in this binary reports to.
        let sent = sent.lock().clone();
        assert_eq!(
            sent.as_slice(),
            ["READY=1", "RELOADING=1", "READY=1", "STOPPING=1"],
            "the states this process reported are not the ones a `Type=notify` unit is owed, in \
             the order a served life sends them"
        );
    }

    /// An entry declaring one route and linking to it with `member`, in a
    /// scratch directory of `case`'s own so that [`one_mount`] resolves a row
    /// off a real file rather than a struct literal pointing at nothing.
    ///
    /// Every call gets a directory of its own because the cases run in
    /// parallel: two sharing one path write the file while the other compiles
    /// it, and the compile reads it half-written. The case keeps the guard for
    /// as long as it reads the entry.
    ///
    /// The link is a *route's*, because that is the only kind there is: a name
    /// is resolved against the unit's own table while it compiles, so the entry
    /// has to declare the route it links to.
    fn an_entry_linking_with(case: &str, member: &str) -> (nvs_repo::Scratch, PathBuf) {
        let dir = nvs_repo::scratch(&format!("serve-origin-{case}-{member}"));
        let path = dir.join("app.nvs");
        std::fs::write(
            &path,
            format!(
                r#"<?nvs
class Docs {{
    #[Core\Route(path: "/here", method: Core\Http\Method::Get)]
    #[Core\Access(allow: Core\Audience::Public)]
    public function here(): string {{ return "here"; }}
}}

echo Core\Router::{member}(Docs::here);
"#
            ),
        )
        .expect("the entry is writable");
        (dir, path)
    }

    /// What the entry above writes when the door hands its isolate the row
    /// `mount` is — [`super::serve_on_worker`]'s handler with `hyper` and the
    /// accept loop left out, which is the unit off the compiler, the carrier
    /// the door built, and the mount's two crossings onto it.
    ///
    /// Both crossings, because the link is where they meet:
    /// `nvs_server::mount::carry` puts the prefix on the carrier and
    /// [`at_mount_origin`] puts the origin on the isolate, and a served
    /// absolute link is the origin, the prefix and the path in that order.
    fn served_under(compiler: &Compiler, mount: &Mounted) -> (bool, String) {
        let (program, _routes) = compiler
            .compiled(&mount.entry.to_string_lossy())
            .expect("the entry this case wrote compiles");
        let mut inbound = Inbound::new("GET", "/here", "");
        nvs_server::mount::carry(mount, &mut inbound);
        let isolate = at_mount_origin(
            Isolate::new(program, Value::null(), Output::Capture).answering(inbound),
            mount,
        );
        let mut ctx = Ctx::new(OutputSink::Buffer(Vec::new()));
        let done = isolate
            .run(&mut ctx)
            .expect("a null argument crosses into an isolate");
        (
            done.ok,
            String::from_utf8(done.output.into_bytes()).expect("a link is text"),
        )
    }

    /// Two modules on disk, `Blog` and `Shop`, under `dir`. `Shop`'s entry
    /// serves `Framework\Shop\View\Index::show` at `/item/{id}` and links to
    /// it, since only a unit that uses the router reads its roots for routes
    /// (`rule:routing/table-is-opt-in`). `Blog`'s
    /// entry declares `Shop/src` for links only and prints `member`'s link to
    /// that route. Where `shop_compiles` is `false`, `Shop`'s entry does not
    /// compile. Answers the directory and the two entries.
    fn two_modules(
        case: &str,
        member: &str,
        shop_compiles: bool,
    ) -> (nvs_repo::Scratch, PathBuf, PathBuf) {
        let dir = nvs_repo::scratch(&format!("serve-links-{case}"));
        let view = dir.join("Shop").join("src").join("View");
        std::fs::create_dir_all(&view).expect("the target's folder is writable");
        std::fs::write(
            view.join("Index.nvs"),
            "<?nvs\nnamespace Framework\\Shop\\View;\n\nclass Index\n{\n    \
             #[Core\\Route(path: '/item/{id}', method: Core\\Http\\Method::Get)]\n    \
             #[Core\\Access(allow: Core\\Audience::Public)]\n    \
             public static function show(int $id): string { return 'item'; }\n}\n",
        )
        .expect("the target is writable");
        let entry = |module: &str, source: &str| {
            let public = dir.join(module).join("public");
            std::fs::create_dir_all(&public).expect("the module's folder is writable");
            let path = public.join("index.nvs");
            std::fs::write(&path, source).expect("the entry is writable");
            path
        };
        let shop = entry(
            "Shop",
            if shop_compiles {
                "<?nvs\nautoload('../src', {prefix: 'Framework\\Shop', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n\n\
                 echo Core\\Router::url(Framework\\Shop\\View\\Index::show, ['id' => 1]);\n"
            } else {
                "<?nvs\nautoload('../src', {prefix: 'Framework\\Shop', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n\necho 'shop'\n"
            },
        );
        let blog = entry(
            "Blog",
            &format!(
                "<?nvs\nautoload('../../Shop/src', {{prefix: 'Framework\\Shop', links: true}});\n\n\
                 echo Core\\Router::{member}(Framework\\Shop\\View\\Index::show, ['id' => 3]);\n"
            ),
        );
        (dir, blog, shop)
    }

    /// One row of a table: `entry` at `prefix` on `host`, from block `block`.
    fn row(entry: &std::path::Path, prefix: &str, host: Option<&str>, block: usize) -> Mounted {
        let mut row = one_mount(entry).expect("the entry this case wrote is a file in a directory");
        row.prefix = prefix.to_owned();
        row.host = host.map(str::to_owned);
        row.block = block;
        row
    }

    /// [`super::link_rows`] over `rows`, each compiled first as the boot
    /// compiles it, and a row that does not compile serving nothing.
    fn linked(compiler: &Compiler, rows: &mut [Mounted]) -> Vec<super::Unlinked> {
        let routes: Vec<_> = rows
            .iter()
            .map(|row| {
                compiler
                    .compiled(&row.entry.to_string_lossy())
                    .ok()
                    .map(|(_program, routes)| routes)
            })
            .collect();
        super::link_rows(rows, &routes)
    }

    /// `rule:http-server/a-canonical-mount-breaks-a-tie`'s first step: the
    /// rows of the block the request came through win, so every row of one
    /// `scan` links inside that scan. A second block mounts `Shop` again on
    /// the same host, and the link does not take it.
    #[test]
    fn a_link_takes_the_mount_block_that_served_the_request() {
        let (_dir, blog, shop) = two_modules("block", "url", true);
        let compiler = Compiler::default();
        let mut rows = vec![
            row(&blog, "/base/blog", None, 0),
            row(&shop, "/other", None, 1),
            row(&shop, "/base/shop", None, 0),
        ];
        let unlinked = linked(&compiler, &mut rows);
        assert!(unlinked.is_empty(), "every link found a row: {unlinked:?}");
        assert_eq!(
            served_under(&compiler, &rows[0]),
            (true, "/base/shop/item/3".to_owned()),
            "the link left the block the request came through"
        );
    }

    /// The second step: with no row of its own block, a link takes a row on
    /// its own host and stays a path. A row on another host with an origin
    /// is not taken while one on this host serves the route.
    #[test]
    fn a_link_falls_back_to_a_mount_on_the_same_host() {
        let (_dir, blog, shop) = two_modules("host", "url", true);
        let compiler = Compiler::default();
        let mut elsewhere = row(&shop, "/", Some("shop.example.test"), 2);
        elsewhere.origin = Some("https://shop.example.test".to_owned());
        let mut rows = vec![
            row(&blog, "/blog", None, 0),
            elsewhere,
            row(&shop, "/shop", None, 1),
        ];
        let unlinked = linked(&compiler, &mut rows);
        assert!(unlinked.is_empty(), "every link found a row: {unlinked:?}");
        assert_eq!(
            served_under(&compiler, &rows[0]),
            (true, "/shop/item/3".to_owned()),
            "the link did not take the row on its own host"
        );
    }

    /// The third step: the one row that serves the route is on another host,
    /// so `url` writes an absolute link with that row's origin, and
    /// `urlAbsolute` writes the same link.
    #[test]
    fn a_link_to_another_host_is_absolute_with_its_origin() {
        for member in ["url", "urlAbsolute"] {
            let (_dir, blog, shop) = two_modules(&format!("origin-{member}"), member, true);
            let compiler = Compiler::default();
            let mut elsewhere = row(&shop, "/", Some("shop.example.test"), 1);
            elsewhere.origin = Some("https://shop.example.test/".to_owned());
            let mut here = row(&blog, "/", Some("blog.example.test"), 0);
            here.origin = Some("https://blog.example.test".to_owned());
            let mut rows = vec![here, elsewhere];
            let unlinked = linked(&compiler, &mut rows);
            assert!(unlinked.is_empty(), "every link found a row: {unlinked:?}");
            assert_eq!(
                served_under(&compiler, &rows[0]),
                (true, "https://shop.example.test/item/3".to_owned()),
                "`{member}` to a module on another host is not absolute with that host's origin"
            );
        }
    }

    /// Two rows of different blocks on the same host both serve the route.
    /// The one whose block sets `canonical = true` wins.
    #[test]
    fn canonical_breaks_a_tie() {
        let (_dir, blog, shop) = two_modules("canonical", "url", true);
        let compiler = Compiler::default();
        let mut main = row(&shop, "/shop", None, 2);
        main.canonical = true;
        let mut rows = vec![
            row(&blog, "/blog", None, 0),
            row(&shop, "/old-shop", None, 1),
            main,
        ];
        let unlinked = linked(&compiler, &mut rows);
        assert!(
            unlinked.is_empty(),
            "canonical did not break the tie: {unlinked:?}"
        );
        assert_eq!(
            served_under(&compiler, &rows[0]),
            (true, "/shop/item/3".to_owned()),
            "the link did not take the canonical block"
        );
    }

    /// The same tie with no `canonical` is a tie a link needs, and the boot
    /// fails on it. The sentence names both blocks and the handler.
    #[test]
    fn a_tie_a_link_needs_refuses_the_boot() {
        let (_dir, blog, shop) = two_modules("tie", "url", true);
        let compiler = Compiler::default();
        let mut rows = vec![
            row(&blog, "/blog", None, 0),
            row(&shop, "/old-shop", None, 1),
            row(&shop, "/shop", None, 2),
        ];
        let unlinked = linked(&compiler, &mut rows);
        let [tie] = unlinked.as_slice() else {
            panic!("the tie was not reported once: {unlinked:?}");
        };
        assert!(
            tie.tie && tie.row == 0,
            "the tie does not fail the boot: {tie:?}"
        );
        for named in [
            "/old-shop",
            "/shop",
            r"Framework\Shop\View\Index::show",
            "canonical",
        ] {
            assert!(
                tie.sentence.contains(named),
                "the boot error does not name `{named}`: {}",
                tie.sentence
            );
        }
    }

    /// Two mounts of one entry with no `canonical` start, while no link needs
    /// to choose between them. Existing tables keep starting.
    #[test]
    fn a_tie_no_link_needs_still_boots() {
        let (_dir, _blog, shop) = two_modules("no-link", "url", true);
        let compiler = Compiler::default();
        let mut rows = vec![
            row(&shop, "/old-shop", None, 0),
            row(&shop, "/shop", None, 1),
        ];
        let unlinked = linked(&compiler, &mut rows);
        assert!(
            unlinked.is_empty(),
            "a tie no link needs was reported: {unlinked:?}"
        );
        assert!(
            rows.iter().all(|row| row.links.is_none()),
            "a row that links to no other module was given a table"
        );
    }

    /// The target module does not compile, so it serves nothing. The start
    /// goes on: the link is logged, and it throws when it runs. Another row
    /// still serves its own requests.
    #[test]
    fn a_link_to_a_module_that_did_not_compile_throws_and_the_rest_serve() {
        let (_dir, blog, shop) = two_modules("broken", "url", false);
        let (_docs_dir, docs) = an_entry_linking_with("broken-target", "url");
        let compiler = Compiler::default();
        let mut rows = vec![
            row(&blog, "/blog", None, 0),
            row(&shop, "/shop", None, 1),
            row(&docs, "/docs", None, 2),
        ];
        let unlinked = linked(&compiler, &mut rows);
        let [unserved] = unlinked.as_slice() else {
            panic!("the link to the broken module was not logged once: {unlinked:?}");
        };
        assert!(
            !unserved.tie && unserved.sentence.contains("throws"),
            "a link to a module that did not compile fails the boot: {unserved:?}"
        );
        let (ok, wrote) = served_under(&compiler, &rows[0]);
        assert!(
            !ok && wrote.is_empty(),
            "the link to the broken module wrote `{wrote}`"
        );
        assert_eq!(
            served_under(&compiler, &rows[2]),
            (true, "/docs/here".to_owned()),
            "a row that does not link stopped serving"
        );
    }

    /// `rule:programs/program-id` under `nvs serve`: a served request reads
    /// the id of the unit the compiler handed the door, computed by the same
    /// formula `nvs run` uses. A spawned script runs through the same
    /// `program_over` seam, so this one path covers both.
    #[test]
    fn a_served_request_reads_its_programs_id() {
        let dir = nvs_repo::scratch("serve-program-id");
        let path = dir.join("app.nvs");
        let source = "<?nvs\necho Core\\Program::id();\n";
        std::fs::write(&path, source).expect("the entry is writable");
        let config = nvs_config::Config::default();
        let compiler = Compiler::new(&config);
        let (program, _routes) = compiler
            .compiled(&path.to_string_lossy())
            .expect("the entry compiles");
        let mut ctx = Ctx::new(OutputSink::Buffer(Vec::new()));
        let done = Isolate::new(program, Value::null(), Output::Capture)
            .answering(Inbound::new("GET", "/", ""))
            .run(&mut ctx)
            .expect("a null argument crosses into an isolate");
        drop(dir);
        let expected = nvs_config::cache::program_id(
            &[nvs_config::cache::content_hash(source.as_bytes())],
            nvs_config::cache::env_hash(&config, &nvs_config::grants::Grants::default()),
        )
        .to_string();
        assert!(done.ok, "the request ends without a throw");
        assert_eq!(
            String::from_utf8(done.output.into_bytes()).expect("an id is text"),
            expected
        );
    }

    /// `rule:routing/an-origin-is-per-mount-and-checked-at-boot` at the door:
    /// the mount a request selected is what decides the origin its program
    /// links from, and the process serving it has none of its own.
    ///
    /// **One entry, three mounts**, because the origin is a property of the row
    /// rather than of the unit: the same compiled program is run under each,
    /// so a build that read an origin off the snapshot, off the request or off
    /// the parent context answers all three the same way and fails here.
    ///
    /// The three are the ways the join can be wrong. A tenant mount is the
    /// whole answer — origin, prefix, path — and is the one a host-mounted
    /// deployment depends on. The root mount is the same request under the
    /// prefix that strips nothing, where a prefix written as `/` would double
    /// the separator. A mount with no origin is the fail-closed direction:
    /// `Core\Router::urlAbsolute` throws rather than linking to an authority
    /// somebody guessed, and nothing is written at all.
    #[test]
    fn a_served_request_receives_its_mounts_resolved_origin() {
        let (_dir, entry) = an_entry_linking_with("served", "urlAbsolute");
        let compiler = Compiler::default();
        let mut mount =
            one_mount(&entry).expect("the entry this case wrote is a file in a directory");
        mount.prefix = "/tenant".to_string();
        mount.origin = Some("https://tenant.example.test/".to_string());
        assert_eq!(
            served_under(&compiler, &mount),
            (true, "https://tenant.example.test/tenant/here".to_owned()),
            "a request served through a mount did not link from that mount's origin"
        );

        mount.prefix = "/".to_string();
        assert_eq!(
            served_under(&compiler, &mount),
            (true, "https://tenant.example.test/here".to_owned()),
            "the mount at the root stripped nothing, so nothing belongs between its origin and \
             the path"
        );

        mount.origin = None;
        let (ok, wrote) = served_under(&compiler, &mount);
        assert!(
            !ok && wrote.is_empty(),
            "a mount that resolved no origin answered `{wrote}` instead of refusing the link"
        );
    }

    /// `rule:http-server/a-mount-carries-no-policy`'s `name` at the door: one
    /// compiled entry served through two named mounts reads each mount's own
    /// name, and through a mount with no `name` reads `null`.
    ///
    /// The same unit runs under every row, so a build that read the name off
    /// the unit, the snapshot or the first row answers every row the same way
    /// and fails here.
    #[test]
    fn one_entry_through_two_named_mounts_reads_each_name() {
        let dir = nvs_repo::scratch("serve-mount-name");
        let entry = dir.join("app.nvs");
        std::fs::write(
            &entry,
            "<?nvs\n?string $name = Core\\Request::mount()->name();\necho $name ?? 'null';\n",
        )
        .expect("the entry is writable");
        let compiler = Compiler::default();
        let mut mount =
            one_mount(&entry).expect("the entry this case wrote is a file in a directory");
        let mut read = |prefix: &str, name: Option<&str>| {
            mount.prefix = prefix.to_owned();
            mount.name = name.map(str::to_owned);
            served_under(&compiler, &mount)
        };
        assert_eq!(read("/shop", Some("shop")), (true, "shop".to_owned()));
        assert_eq!(
            read("/admin", Some("shop_admin")),
            (true, "shop_admin".to_owned())
        );
        assert_eq!(read("/plain", None), (true, "null".to_owned()));
    }

    /// `rule:routing/an-origin-is-per-mount-and-checked-at-boot`'s last
    /// paragraph: the throw the case above pins is a *deploy-time* failure, so
    /// the start refuses rather than the request.
    ///
    /// **Three mounts over two entries**, which is the whole predicate: the
    /// check fires on a unit that links absolutely with no origin, is silent
    /// the moment that mount resolves one, and is silent for a unit that links
    /// only relatively — which is the half that decides whether this is a
    /// check or a rule against `#[Route]`. The refusal names the mount, since
    /// one scanned glob is many rows and an operator has to know which.
    ///
    /// The same entry under two mounts is also the reason this is asked per
    /// resolved row rather than per unit: one compiled program is a refusal
    /// under the first mount here and a start under the second.
    #[test]
    fn a_mount_whose_unit_calls_url_absolute_and_resolves_no_origin_refuses_the_boot() {
        let compiler = Compiler::default();
        let (_absolute_dir, absolute) = an_entry_linking_with("boot", "urlAbsolute");
        let mut mount =
            one_mount(&absolute).expect("the entry this case wrote is a file in a directory");
        mount.prefix = "/tenant".to_string();

        let Err(Unserved::Unreached(refusal)) = compiled_under(&compiler, &mount) else {
            panic!("a unit that links absolutely under a mount with no origin starts");
        };
        assert!(
            refusal.contains("/tenant") && refusal.contains("origin"),
            "the refusal names neither the mount it applies to nor what resolves an origin for \
             it: {refusal}"
        );

        mount.origin = Some("https://tenant.example.test".to_string());
        assert!(
            compiled_under(&compiler, &mount).is_ok(),
            "the mount resolved an origin, so there is nothing left for the check to refuse"
        );

        let (_relative_dir, relative) = an_entry_linking_with("boot", "url");
        let mut linking_relatively =
            one_mount(&relative).expect("the entry this case wrote is a file in a directory");
        linking_relatively.prefix = "/tenant".to_string();
        assert!(
            compiled_under(&compiler, &linking_relatively).is_ok(),
            "a unit that builds no absolute link needs no origin, and this start was refused one"
        );
    }

    /// `[app] origin` is the fallback, and it is folded into the row before
    /// anything reads one — so a tree that names its origin there boots, and
    /// its served links carry it.
    ///
    /// **The mount's own key still wins**, which is the half a fold can get
    /// wrong: a fallback applied over a row that wrote its own origin puts one
    /// tenant's authority in another's links, which is the failure
    /// `rule:routing/an-origin-is-per-mount-and-checked-at-boot` exists to
    /// stop.
    #[test]
    fn an_app_origin_is_the_fallback_for_a_mount_that_wrote_none() {
        let (_dir, entry) = an_entry_linking_with("fallback", "urlAbsolute");
        let compiler = Compiler::default();
        let mut mounts = vec![
            one_mount(&entry).expect("the entry this case wrote is a file in a directory"),
            one_mount(&entry).expect("the entry this case wrote is a file in a directory"),
        ];
        mounts[0].prefix = "/tenant".to_string();
        mounts[1].prefix = "/other".to_string();
        mounts[1].origin = Some("https://other.example.test".to_string());

        fall_back_to(&mut mounts, Some("https://app.example.test"));

        assert_eq!(
            mounts[0].origin.as_deref(),
            Some("https://app.example.test"),
            "a mount that wrote no origin did not take `[app] origin`"
        );
        assert_eq!(
            mounts[1].origin.as_deref(),
            Some("https://other.example.test"),
            "the fallback overwrote an origin the mount wrote for itself"
        );
        assert!(
            compiled_under(&compiler, &mounts[0]).is_ok(),
            "the tree resolved an origin for this mount, so the boot check has nothing to refuse"
        );
        assert_eq!(
            served_under(&compiler, &mounts[0]),
            (true, "https://app.example.test/tenant/here".to_owned()),
            "a request served through a mount that took the fallback did not link from it"
        );
    }

    /// `[metrics] listen` is bound at boot, and a collector connecting to it is
    /// answered with this process's series in the text exposition format.
    ///
    /// The socket half of stage 10 end to end: the address the tree wrote is
    /// resolved and bound by [`scrape_socket`], and what answers on it is the
    /// loop [`serve_on_worker`] spawns. The counted request is made on *this*
    /// thread, which is the core the loop runs on, because what this case is
    /// about is the endpoint — `nvs_server::metrics`'s own case is the one that
    /// proves a scrape crosses cores.
    ///
    /// `Connection: close` is what lets the body be read to the end without a
    /// framing parser here: the case is about what the server wrote, and a
    /// keep-alive connection would leave the client waiting out `keepalive` for
    /// bytes it already has.
    #[cfg(feature = "exporter")]
    #[test]
    fn serve_answers_a_scrape_at_the_metrics_listen_address() {
        let wanted = a_free_address();
        let config = config_of(&format!(
            "[metrics]\nexporter = \"prometheus\"\nlisten = \"{wanted}\"\n"
        ));
        let socket = scrape_socket(&config)
            .expect("a written address was refused")
            .expect("a `prometheus` exporter binds a scrape endpoint");
        let bound = socket.address();
        assert_eq!(bound, wanted, "the endpoint is the address the tree named");

        let client = std::thread::spawn(move || {
            let mut socket =
                std::net::TcpStream::connect(bound).expect("the endpoint refused a socket");
            socket
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            socket
                .write_all(b"GET /metrics HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .expect("the request could not be written");
            let mut answered = String::new();
            socket
                .read_to_string(&mut answered)
                .expect("the response could not be read");
            answered
        });

        nvs_server::metrics::meter_this_core(&config);
        nvs_server::metrics::count_request(
            "GET",
            200,
            Some("metrics.probe"),
            Duration::from_millis(5),
        );

        let mut listener = socket
            .accepting()
            .expect("the platform refused a parking listener");
        // The header wait is the client's own patience: a client thread a
        // loaded host leaves unscheduled between its connect and its write
        // must not find the connection closed before it has asked.
        let waits = nvs_config::server::Waits {
            header: CLIENT_PATIENCE,
            keepalive: KEPT_ALIVE_FOR,
            ..nvs_config::server::Waits::default()
        };
        // Detached, so that a case elsewhere in this binary delivering the
        // process's own stop does not end this loop before it has accepted.
        let draining = nvs_server::Draining::detached();
        let mut sched = nvs_host::Scheduler::new();
        let installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, move |_ctx| {
            nvs_server::serve_scrapes_on_this_core(
                &mut *listener,
                waits,
                &draining,
                |_note| {},
                // One scrape is the whole case, and the loop has no ending of
                // its own: a deployment's is the drain.
                || ControlFlow::Break(()),
            )
            .expect("the scrape loop failed");
        });
        loop {
            match nvs_host::run_until_idle(&mut sched) {
                Ok(report) if report.parked > 0 => {}
                Ok(_) => break,
                Err(error) => panic!("the scheduler stopped: {error}"),
            }
        }
        drop(installed);

        let answered = client.join().expect("the client thread panicked");
        assert!(
            answered.starts_with("HTTP/1.1 200 OK\r\n"),
            "the scrape was not answered: {answered}"
        );
        assert!(
            answered.contains("content-type: text/plain; version=0.0.4; charset=utf-8\r\n"),
            "the body was not sent as the text exposition format: {answered}"
        );
        assert!(
            answered.contains("# TYPE nvs_requests_total counter\r\n")
                || answered.contains("# TYPE nvs_requests_total counter\n"),
            "the exposition carried no declared family: {answered}"
        );
        assert!(
            answered.contains(
                r#"nvs_requests_total{method="GET",route="metrics.probe",status="200"} 1"#
            ),
            "the scrape did not carry this core's own count: {answered}"
        );
    }

    /// `[trace]`'s half of the same boot: a block naming a collector is read as
    /// one, an `otlp` exporter with nowhere to push is refused where it was
    /// written, and every way of asking for nothing resolves nothing.
    ///
    /// The refusal is the load-bearing half. An exporter with no endpoint that
    /// started anyway would produce a collector that never fills, which is the
    /// failure `rule:observability/metrics-and-trace-blocks-are-system` says is
    /// indistinguishable from a deployment with nothing to say.
    #[test]
    fn a_trace_block_naming_otlp_is_read_with_an_endpoint_and_refused_without_one() {
        let named = trace_collector(&config_of(
            "[trace]\nexporter = \"otlp\"\nendpoint = \"http://127.0.0.1:4318\"\n",
        ))
        .expect("a tree naming a collector is not a refusal");
        assert_eq!(named.as_deref(), Some("http://127.0.0.1:4318"));

        let refusal = trace_collector(&config_of("[trace]\nexporter = \"otlp\"\n"))
            .expect_err("an exporter with nowhere to push was accepted");
        assert!(
            refusal.contains("`[trace] endpoint`"),
            "the refusal did not name the key that is missing: {refusal}"
        );

        for written in [
            "[server]\nworkers = 1\n",
            "[trace]\nexporter = false\n",
            "[trace]\nsample = 1.0\n",
        ] {
            assert!(
                trace_collector(&config_of(written))
                    .expect("a tree asking for no exporter is not a refusal")
                    .is_none(),
                "a collector was resolved for `{written}`"
            );
        }
    }

    /// A tree whose `[metrics]` asks for nothing opens no port and builds no
    /// registry, which is the cheapest reading of `exporter = false` and the one
    /// `rule:observability/the-exporter-is-a-feature-and-core-metrics-is-not`
    /// asks for.
    ///
    /// The three trees are the three ways of not asking, and they are one case
    /// because saying them differently must not mean different things: a block
    /// that bounds a registry it never requested is still a tree that requested
    /// nothing.
    #[test]
    fn a_tree_whose_metrics_exporter_is_false_binds_nothing_and_builds_no_registry() {
        for written in [
            "[server]\nworkers = 1\n",
            "[metrics]\nexporter = false\n",
            "[metrics]\nmax_series = 64\n",
        ] {
            let config = config_of(written);
            assert!(
                scrape_socket(&config)
                    .expect("a tree asking for no exporter is not a refusal")
                    .is_none(),
                "a socket was bound for `{written}`"
            );
            assert!(
                nvs_server::Registry::of(&config).is_none(),
                "a registry was built for `{written}`"
            );
        }
    }

    /// A `prometheus` exporter with no address to answer at is a boot refusal,
    /// not a port this process picks for itself.
    ///
    /// The contrast that gives the case above its meaning: what binds nothing is
    /// a tree that asked for nothing, and a tree that asked for an exporter and
    /// forgot where gets told so rather than getting a default.
    ///
    /// A build without the `exporter` feature refuses this tree one step earlier
    /// and for a different reason, which is [`a_build_without_the_exporter_feature_refuses_every_protocol_but_false`]'s.
    #[cfg(feature = "exporter")]
    #[test]
    fn a_prometheus_exporter_with_no_listen_address_is_refused_at_boot() {
        let refusal = scrape_socket(&config_of("[metrics]\nexporter = \"prometheus\"\n"))
            .expect_err("an exporter with nowhere to answer was accepted");
        assert!(
            refusal.contains("`[metrics] listen`"),
            "the refusal did not name the key that is missing: {refusal}"
        );
    }

    /// A build carrying no exporter refuses either protocol at boot and names the
    /// feature, and a tree that asked for nothing is still no refusal at all.
    ///
    /// The half of
    /// `rule:observability/the-exporter-is-a-feature-and-core-metrics-is-not` that
    /// the gate alone cannot show: what a featureless `nvs` *says*. It is asserted
    /// through [`exporter_not_built`] with `built` written out rather than through
    /// `scrape_socket`, because the build this suite runs in is the one that has
    /// the feature — a case behind `#[cfg(not(feature = ...))]` would assert the
    /// sentence in the only build nobody tests.
    #[test]
    fn a_build_without_the_exporter_feature_refuses_every_protocol_but_false() {
        for asked in [nvs_config::Exporter::Prometheus, nvs_config::Exporter::Otlp] {
            for block in ["[metrics]", "[trace]"] {
                let refusal = exporter_not_built(asked, block, false)
                    .expect("a build with no exporter accepted a tree that configured one");
                assert!(
                    refusal.contains("`exporter` feature"),
                    "the refusal did not name the feature that is missing: {refusal}"
                );
                assert!(
                    refusal.contains("`exporter = false`"),
                    "the refusal did not say what to write instead: {refusal}"
                );
                assert!(
                    refusal.contains(block),
                    "the refusal did not name the block it was written in: {refusal}"
                );
                assert!(
                    exporter_not_built(asked, block, true).is_none(),
                    "a build carrying the exporter refused `{asked:?}`"
                );
            }
        }
        assert!(
            scrape_socket(&config_of("[metrics]\nexporter = false\n"))
                .expect("a tree asking for no exporter is not a refusal")
                .is_none(),
            "`exporter = false` reached the feature's refusal"
        );
    }

    /// The two entries a runaway case serves: the one that does not end on its
    /// own, and the one the same core answers afterwards.
    ///
    /// Beside each other in a directory of this case's own, because the handler
    /// below resolves a path per request exactly as the door does — what
    /// separates the two requests is the entry the path selected, and nothing
    /// else about how either one is run.
    fn a_runaway_beside_an_answer(
        case: &str,
        runaway: &str,
    ) -> (nvs_repo::Scratch, PathBuf, PathBuf) {
        let dir = nvs_repo::scratch(&format!("serve-{case}"));
        let spins = dir.join("runaway.nvs");
        std::fs::write(&spins, runaway).expect("the runaway entry is writable");
        let answers = dir.join("answers.nvs");
        std::fs::write(&answers, "<?nvs\necho \"answered\";\n")
            .expect("the answering entry is writable");
        (dir, spins, answers)
    }

    /// Begins the drain the accept loop below ends on, when the client is done
    /// with its connection however it is done.
    ///
    /// A `Drop` rather than a call at the end of the client's body, because the
    /// failure these cases are written against is a first request that is *not*
    /// stopped: the client then gives up on its read and panics, and a drain
    /// only the passing path begins would leave the accept loop parked and the
    /// test binary running for ever. A failure the suite reports is worth more
    /// than a binary that hangs on it.
    struct EndsTheServer(nvs_server::Draining);

    impl Drop for EndsTheServer {
        fn drop(&mut self) {
            self.0.begin();
        }
    }

    /// What one core answers two requests with, the first of them running
    /// `runaway` under the `[limits]` block `capped` writes: the status line of
    /// each, and the body of the second.
    ///
    /// **This is [`super::serve_on_worker`]'s own path rather than a stand-in
    /// for it.** `nvs_server::serve_on_this_core` is the accept loop, the
    /// handler is the door's two halves — a unit off the compiler, and an
    /// isolate carrying
    /// `rule:http-server/a-wedged-core-is-detected-by-its-deadline`'s
    /// registration exactly as the handler at [`super::serve_on_worker`] hands
    /// it over — and the ceiling reaches the request the one way a deployment's
    /// does, through the snapshot on [`nvs_server::Serving`] that the loop
    /// writes onto a connection's context before it starts anything.
    ///
    /// **Both requests go over one connection on one core**, which is the whole
    /// of "the core answers the next request": the second is served by the same
    /// accept loop, on the same thread, out of the same scheduler the first was
    /// stopped on. The drain is [`nvs_server::Draining::detached`], so a case
    /// here neither reads nor writes the process's bit.
    ///
    /// The waits are the deployment's own defaults, and that is load-bearing:
    /// every one of them bounds a connection that waits, and none bounds one
    /// that is working (`nvs_config::server::Waits`), so nothing in the `[server]`
    /// block can be what ends the request. The watchdog is the process's own
    /// type under a margin nothing reaches, for the same reason — it is here to
    /// be the registration the door hands every isolate over with, and a stall
    /// sink that fired would only be reporting the request this case is about.
    fn a_runaway_then_an_answer(
        case: &str,
        runaway: &str,
        capped: &str,
    ) -> (String, String, String) {
        let (_dir, spins, answers) = a_runaway_beside_an_answer(case, runaway);
        let listener =
            nvs_host::NvsListener::bind(a_free_address()).expect("the loopback refused a listener");
        let addr = listener
            .local_addr()
            .expect("a bound listener knows its own address");
        let draining = nvs_server::Draining::detached();

        // The client is a thread because this one is about to be the server.
        // Both requests go down one socket: the first is the runaway, and the
        // second says `Connection: close` because the close is what leaves the
        // accept loop with nothing but its own park to end on.
        let drained = draining.clone();
        let client = std::thread::spawn(move || {
            let _ends = EndsTheServer(drained);
            let mut socket =
                std::net::TcpStream::connect(addr).expect("the loopback refused a socket");
            socket
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            socket
                .write_all(b"GET /runaway HTTP/1.1\r\nHost: localhost\r\n\r\n")
                .expect("the first request could not be written");
            let first = head_from(&mut socket);
            socket
                .write_all(b"GET /answers HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .expect("the second request could not be written");
            let second = head_from(&mut socket);
            let mut body = Vec::new();
            socket
                .read_to_end(&mut body)
                .expect("the second response's body could not be read");
            (first, second, String::from_utf8_lossy(&body).into_owned())
        });

        serve_a_runaway_and_an_answer(listener, &draining, spins, answers, capped);
        client.join().expect("the client thread panicked")
    }

    /// The server half of [`a_runaway_then_an_answer`] and of the case that
    /// sends the two requests on two connections: one core serving `/runaway`
    /// from `spins` and every other path from `answers`, under the `[limits]`
    /// block `capped` writes, until `draining` begins.
    ///
    /// The slice clock is the process's own, handed to the watchdog before the
    /// core registers, as [`super::serve_on_worker`]'s boot does. So a request
    /// that holds the core for a slice gives it back here as it would there.
    fn serve_a_runaway_and_an_answer(
        mut listener: nvs_host::NvsListener,
        draining: &nvs_server::Draining,
        spins: PathBuf,
        answers: PathBuf,
        capped: &str,
    ) {
        let compiler = Arc::new(Compiler::default());
        let serving = nvs_server::Serving::new(
            Arc::new(nvs_server::Admission::new(&nvs_server::Ceiling::of(
                &nvs_config::server::Capacity {
                    configured: u64::MAX,
                    per_request: None,
                    budget: None,
                },
            ))),
            Arc::new(nvs_server::Secure::of(None)),
            Arc::new(nvs_server::Trusted::of(&[]).0),
            Arc::new(nvs_server::Cors::of(None)),
            Arc::new(tree_of(capped)),
        );
        let watchdog = nvs_host::Watchdog::with(
            Duration::from_secs(3600),
            Duration::from_millis(5),
            |_stall| {},
        );
        let slices = nvs_host::SliceClock::start();
        watchdog.slice_with(&slices);
        let mut sched = nvs_host::Scheduler::new();
        let installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        // Taken here for the reason [`super::serve_on_worker`] takes its own
        // here: this is the thread every request below runs on, and the clock a
        // ceiling is charged from is the one `register` reads on the thread
        // that calls it. A host that enumerates no CPU has no core to name a
        // stall against and registers the request half alone, which is the same
        // division that command makes.
        let watched = Rc::new(
            nvs_host::cpus()
                .first()
                .copied()
                .zip(nvs_host::reactor::with_current(|reactor| {
                    reactor.deadline_view()
                }))
                .map_or_else(
                    || watchdog.register_requests(),
                    |(cpu, view)| watchdog.register(cpu, view),
                ),
        );
        let handler = Rc::new({
            let compiler = Arc::clone(&compiler);
            let watched = Rc::clone(&watched);
            move |request: nvs_server::Request<nvs_server::Incoming>,
                  _origin: nvs_server::Origin,
                  _: &nvs_server::Record| {
                let file = if request.uri().path() == "/runaway" {
                    &spins
                } else {
                    &answers
                };
                let (program, _routes) = compiler
                    .compiled(&file.to_string_lossy())
                    .expect("the entries this case wrote compile");
                let inbound = Inbound::new(request.method().as_str(), request.uri().path(), "");
                nvs_server::Reply::Run(
                    Isolate::new(program, Value::null(), Output::Capture)
                        .answering(inbound)
                        .watched_by(Rc::clone(&watched)),
                    None,
                    None,
                )
            }
        });
        sched.spawn(Ctx::new(OutputSink::Sink), TaskRoot::Request, {
            let draining = draining.clone();
            move |_ctx| {
                nvs_server::serve_on_this_core(
                    &mut listener,
                    &handler,
                    nvs_config::server::Waits::default(),
                    &serving,
                    &draining,
                    |_note| {},
                    || ControlFlow::Continue(()),
                )
                .expect("the accept loop failed");
            }
        });
        // The same loop the drain case above turns, and for its reason: the
        // accept loop is a parked task for as long as it is serving.
        loop {
            match nvs_host::run_until_idle(&mut sched) {
                Ok(report) if report.parked > 0 => {}
                Ok(_) => break,
                Err(error) => panic!("the scheduler stopped: {error}"),
            }
        }
        drop(installed);
    }

    /// A request that never waits shares its core: on one worker, a second
    /// connection is answered while a `while (true)` on the first is still
    /// running.
    ///
    /// The runaway's `cpu_time` is five seconds, so it is still running when
    /// the second request arrives. The slice clock asks it to yield every slice,
    /// the yield goes behind readiness, and the reactor accepts and answers the
    /// second connection between two slices. A yield that did not reach the
    /// reactor would answer the second request only after the first had been
    /// stopped, and the order of the two answers is the assertion.
    ///
    /// Skipped where the platform offers no per-thread clock, for the sibling
    /// case's reason: a core with no clock publishes nothing, so it takes no
    /// seat in the slice clock and is never asked to yield.
    #[test]
    fn a_served_while_true_does_not_stall_a_second_connection_on_its_core() {
        if nvs_host::ThreadClock::current().is_none() {
            return;
        }
        let (_dir, spins, answers) = a_runaway_beside_an_answer(
            "slice-runaway",
            "<?nvs\nint $turns = 0;\nwhile (true) {\n    $turns = $turns + 1;\n}\necho $turns;\n",
        );
        let listener =
            nvs_host::NvsListener::bind(a_free_address()).expect("the loopback refused a listener");
        let addr = listener
            .local_addr()
            .expect("a bound listener knows its own address");
        let draining = nvs_server::Draining::detached();

        let drained = draining.clone();
        let client = std::thread::spawn(move || {
            let _ends = EndsTheServer(drained);
            let mut runaway =
                std::net::TcpStream::connect(addr).expect("the loopback refused a socket");
            runaway
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            runaway
                .write_all(b"GET /runaway HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .expect("the first request could not be written");
            // Long enough that the runaway is spinning when the second
            // connection opens, and far inside its five seconds.
            std::thread::sleep(Duration::from_millis(300));
            let mut neighbour =
                std::net::TcpStream::connect(addr).expect("the loopback refused a socket");
            neighbour
                .set_read_timeout(Some(CLIENT_PATIENCE))
                .expect("the socket refused a read timeout");
            neighbour
                .write_all(b"GET /answers HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .expect("the second request could not be written");
            let second = head_from(&mut neighbour);
            let mut body = Vec::new();
            neighbour
                .read_to_end(&mut body)
                .expect("the second response's body could not be read");
            // Read only once the second answer is in: a runaway that had
            // already been answered would have its head waiting here.
            runaway
                .set_nonblocking(true)
                .expect("the socket refused non-blocking mode");
            let mut byte = [0_u8; 1];
            let mut first = Vec::new();
            let first_was_waiting = match runaway.read(&mut byte) {
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => false,
                read => {
                    first.extend_from_slice(&byte[..read.unwrap_or(0)]);
                    true
                }
            };
            runaway
                .set_nonblocking(false)
                .expect("the socket refused blocking mode");
            // The runaway answers once it has spent five seconds of CPU, and
            // on a loaded machine that is many more seconds of wall time than
            // `CLIENT_PATIENCE`. A ceiling that never stops it still fails here.
            runaway
                .set_read_timeout(Some(CLIENT_PATIENCE * 6))
                .expect("the socket refused a read timeout");
            first.extend(head_from(&mut runaway).into_bytes());
            (
                first_was_waiting,
                String::from_utf8_lossy(&first).into_owned(),
                second,
                String::from_utf8_lossy(&body).into_owned(),
            )
        });

        serve_a_runaway_and_an_answer(
            listener,
            &draining,
            spins,
            answers,
            "[limits]\ncpu_time = \"5s\"\n",
        );
        let (first_was_waiting, first, second, body) =
            client.join().expect("the client thread panicked");

        assert!(
            !first_was_waiting,
            "the runaway was answered before its neighbour was: {first}"
        );
        assert!(
            second.starts_with("HTTP/1.1 200 OK\r\n"),
            "the neighbour of a spinning request was not answered: {second}"
        );
        assert_eq!(body, "answered");
        assert!(
            first.starts_with("HTTP/1.1 500 "),
            "the runaway was not stopped by its `cpu_time`: {first}"
        );
    }

    /// `rule:errors/on-limit`'s CPU ceiling on the served path: a request that
    /// spins past `[limits] cpu_time` is ended as a `FATAL`, and the core that
    /// ran it answers the next request down the same connection.
    ///
    /// **The second `200` is the assertion here, not the first `500`.** A CPU
    /// stop is made through both of the words a request tree is stopped by —
    /// the flag `nvs_host::watchdog` raises and the deadline it expires beside
    /// it — and neither can be lowered by the request they stopped. A tree held
    /// for the socket rather than for the request therefore answers this case
    /// `500` and then `500`, which is what `nvs_runtime::Ctx::reroot` in front
    /// of every served request is for.
    ///
    /// **A ceiling that fails to stop this one hangs the case rather than
    /// failing it**, which is the opposite trade from the bounded loop below
    /// and made for the same reason: a spin takes a core and gives it back,
    /// where an unbounded doubling takes the host's memory and does not. The
    /// runaway a `nvs serve` deployment has to survive is the unbounded one, so
    /// it is the one written here.
    ///
    /// Skipped where the platform offers no per-thread clock a stranger may
    /// read: a core on one publishes nothing and enforces no CPU ceiling at all
    /// (`nvs_host::cpuclock`), and that crate's own cases take the same return.
    #[test]
    fn a_served_while_true_is_ended_as_a_fatal_and_the_core_answers_the_next_request() {
        if nvs_host::ThreadClock::current().is_none() {
            return;
        }
        let (first, second, body) = a_runaway_then_an_answer(
            "cpu-runaway",
            // Allocating nothing and calling nothing, so the loop's own back
            // edge is the only poll in the program and the watchdog's flag is
            // the only thing that can be read at it. That is the request a CPU
            // ceiling exists for: every other ceiling on the list is reached by
            // a request that asks the runtime for something.
            "<?nvs\nint $turns = 0;\nwhile (true) {\n    $turns = $turns + 1;\n}\necho $turns;\n",
            // Short enough that the case costs a tenth of a second, and still
            // whole milliseconds above the interval the watchdog above sweeps
            // on, so what stops the request is the ceiling and not the
            // granularity of the sampler that reads it.
            "[limits]\ncpu_time = \"100ms\"\n",
        );

        assert!(
            first.starts_with("HTTP/1.1 500 "),
            "a request that spun past `[limits] cpu_time` was not answered as a failed one: {first}"
        );
        assert!(
            second.starts_with("HTTP/1.1 200 OK\r\n"),
            "the core that stopped a spinning request did not answer the one after it: {second}"
        );
        assert_eq!(
            body, "answered",
            "the request after the runaway was answered by something other than the entry it named"
        );
    }

    /// `rule:errors/on-limit`'s other ceiling on the same path: a request that
    /// grows a string past `[limits] memory` is ended as a `FATAL`, and the
    /// core that ran it answers the next request.
    ///
    /// **The loop is bounded, which is what makes the `500` an assertion.** A
    /// doubling that the ceiling never stopped would run its twenty-four turns
    /// and answer `200` carrying the length it grew to, so the status alone
    /// separates a request stopped inside the loop from one that ran to its
    /// end. It is written bounded rather than as `while (true)` for the reason
    /// the corpus case gives: an unbounded doubling is an attack on the machine
    /// running the suite as much as on the request, and a failing case must
    /// fail rather than take the host's memory with it.
    ///
    /// Unlike the CPU ceiling above this one needs no clock and no watchdog —
    /// the allocator raises it at the crossing and the loop's back edge is the
    /// safepoint that reads it — so there is no host this is skipped on.
    #[test]
    fn a_served_allocation_loop_is_ended_as_a_fatal_and_the_core_answers_the_next_request() {
        let (first, second, body) = a_runaway_then_an_answer(
            "memory-runaway",
            // `tests/conformance/error/a-loop-that-calls-nothing-is-stopped-by-the-memory-ceiling.nvst`'s
            // program: `$a .= $a` reaches no member, so nothing between two
            // doublings asks whether the request is still inside its ceiling
            // and the doubling itself is what has to be stopped. Twenty-four
            // doublings of five bytes is five times the ceiling below, so the
            // bound is past the point the request must already be over.
            "<?nvs\nstring $a = \"novis\";\nint $doublings = 0;\nwhile ($doublings < 24) {\n    $a \
             .= $a;\n    $doublings = $doublings + 1;\n}\necho Core\\Str::length($a);\n",
            "[limits]\nmemory = \"16M\"\n",
        );

        assert!(
            first.starts_with("HTTP/1.1 500 "),
            "a request that grew past `[limits] memory` was not answered as a failed one: {first}"
        );
        assert!(
            second.starts_with("HTTP/1.1 200 OK\r\n"),
            "the core that stopped an allocating request did not answer the one after it: {second}"
        );
        assert_eq!(
            body, "answered",
            "the request after the runaway was answered by something other than the entry it named"
        );
    }
}
