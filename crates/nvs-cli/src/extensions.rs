//! `rule:packaging/extension-loading-is-root-controlled` in `nvs serve`: every `[[extension]]`
//! entry loaded at boot and again at every reload, and the set that loaded kept as the live one.
//! And [`Calls`], the host a compiled call into an extension reaches in `nvs run`, and
//! [`Served`], which keeps one [`Calls`] per request in `nvs serve`.
//!
//! **One entry that does not load refuses the whole set.** A boot stops with that entry's
//! refusal, `E0652` at its line. A reload returns it before anything is swapped, so the running
//! configuration and the set loaded with it both stay. A reload reads and verifies every file
//! again, so a file that changed under its pin is refused even where its entry did not change.
//!
//! **The engine is made for the first entry.** A configuration with no `[[extension]]` creates no
//! engine, and its boot and reload pay one empty loop. The engine is the process's one
//! `nvs_ext::call::Host`'s, because a component runs only in the engine that compiled it. The host
//! links only the world's own imports. A guest holds the files and hosts its effective grant
//! names, and no other authority.
//!
//! **The host has room for the requests in flight, up to a cap.** Its pool of instances is sized
//! once, from the configuration of the first boot ([`size_pool`]): `max_in_flight` times the
//! classes one request can call, and at most `nvs_ext::call::MOST_PLACES`, because the table pool
//! commits memory for every place at the engine's start. Each place reserves address space for
//! its memory, and `nvs_ext::call::reservation` makes that reservation smaller when the pool
//! would pass half of the address space. A reload that raises
//! `max_in_flight` or adds a class cannot grow a pool that exists: past the boot's size, a call
//! that needs a new instance throws `ExtensionError`, and the next boot takes the new size. Only
//! `nvs serve` sizes the pool this way. `nvs run`, a program's tests and the shared test worker run
//! one request at a time and keep the small pool of [`ONE_REQUEST_SLOTS`].
//!
//! **A call** (`rule:packaging/extension-calls-are-statically-typed`). [`Calls`] implements
//! `nvs_runtime::extension::Extensions` over one `nvs_ext::call::Request`, made at the run's first
//! call. It copies each argument into an `nvs_ext::convert::Value` with no type in hand, and
//! `Request::call_values` converts it by the manifest. The call is a future polled on the calling
//! task: at each epoch tick the task gives the core up for one turn, so the other tasks on the core
//! run (`rule:packaging/a-guest-call-yields-on-its-core`). A failure throws the class
//! `Failure::outcome` names (`rule:packaging/a-guest-crash-throws`). A limit runs the request's
//! limit handler, then is a `FATAL` (`rule:errors/on-limit`).
//! Dropping a [`Calls`] runs `Request::end`, which `nvs run` does once the run's tasks are
//! finished.
//!
//! **In `nvs serve` a request's calls live in its request tree.** Every worker installs
//! [`Served`], which at a request's first call puts a [`Calls`] into
//! `nvs_runtime::TreeState::extensions` ([`InTree`]). Every task of the request reaches the same one, and
//! a child script with a narrower `grants:` calls through instances of its own in it. It is
//! dropped, and its instance with it, when the connection waits for its next request and nothing
//! else holds the tree, or else with the tree: when the request and its after-response work
//! have finished, even where a connection gave up on the request first. Its budget holds the
//! tree weakly ([`Spent`]), so nothing keeps a tree alive past its request. The tree is
//! normally dropped on the request's core. A tree whose last task finished on another core is
//! dropped there, and its resources' destructors run on that core.
//!
//! **A call reaches a component with the signature its unit was compiled against.** Compiled code
//! reads a result by its compiled type and tests nothing, so an answer of another component would
//! be memory of the wrong type. A unit that calls an `[[extension]]` class therefore keeps the set
//! it was typed against, and its contexts have that set (`nvs_runtime::Ctx::unit_extensions`). The
//! first call takes the live set where every class of the unit's set is still the same file in it
//! ([`in_force`]), so an entry's new `grants` and `memory` reach a unit that a reload kept. Where a
//! reload replaced or removed a file, a request on the old unit calls into the unit's own set until
//! it ends. An `[[extension]]` class that the unit's set does not declare throws `ExtensionError`.
//!
//! The request's budget is a [`Spent`] made at the first call
//! (`rule:packaging/a-guest-runs-under-the-requests-budget`). A guest's CPU time is the request's
//! own, counted from the request's start, and its linear memory is charged to the memory count the
//! runtime keeps for the request. A guest past either limit ends the request with the
//! resource-limit `FATAL`, after the request's limit handler. A guest's log lines are the request's log records, its wall clock and random bytes are the
//! request's, so a test's fixed clock and seed reach it, and `nvs:ext/settings` reads the
//! `[ext.<name>]` block of the request's snapshot. A shape argument crosses as its set fields by name
//! (`nvs_runtime::Value::shape_fields`). A returned record is converted by the manifest's declared
//! return type, and a shape in it is built as an instance of the class the compiled unit declared
//! for its label (`nvs_runtime::Ctx::new_shape`), which the lowering records for every shape in
//! an extension method's return type. A `Core` value class crosses as its record's fields, which
//! `nvs_stdlib::ext_record` reads from the instance and builds a fresh instance from, with the
//! checks the class's own constructor makes. An enum case is its number, which crosses as an
//! `int` and comes back by `nvs_ext::convert::case_number`. A resource comes back as an object of
//! its class holding the request's number for it, and crosses again as that number
//! (`nvs_types::ext_lib`'s module doc). Only the resource's short name crosses, and the request
//! refuses a number it does not keep for that name in the called extension's instance.
//!
//! **A compiled component is kept in the artifact cache a program's units are kept in**
//! (`rule:packaging/a-wasm-module-cache-reuses-the-artifact-cache`). [`Modules`] is
//! `nvs_ext::load::ModuleCache` over [`crate::cache::Cache`], placed where `[opcache]` places it,
//! so a component's entry has a unit's path layout, header, checksum, ownership check and
//! eviction, and a bad one is a miss. Its key is `artifact_key(content_hash(pin ‖ wasmtime's
//! environment), build environment)`, where the build environment is `env_hash` over an empty
//! `[[extension]]` array: a compiled component depends on the compiler build and on wasmtime, never
//! on which other extensions are loaded, so a reload that changes the set recompiles programs and
//! no component whose file did not change. A configuration with no file cache compiles every
//! component at every boot and reload.
//!
//! **The built-in components are always present** (`rule:packaging/the-first-party-components-are-built-in`).
//! [`with_built_in`] puts their manifests in front of the entries' at every compile, read once per
//! process without an engine. A call whose class no loaded entry declares reaches the built-in
//! component that declares it: the first such call makes the process's loader, placed in the
//! artifact cache of the configuration it runs under, and compiles that component, once per
//! process. A tree with no `[[extension]]` is an empty set, so `nvs run` and `nvs test` always
//! install a [`Calls`]. Before a call crosses, `nvs_ext::builtin::cap_pixels` clamps an image
//! call's sources and a PDF render's images to the `[image] max_pixels` of the request's snapshot
//! (`rule:core-classes/image-pixel-cap`), and `nvs_ext::builtin::cap_decompression` a spreadsheet
//! reader's or template's bound, and a PDF read's or merge's, to its `[limits]` (`rule:core-classes/decompression-bound`).
//!
//! What it spends: each loaded component's compiled code, once per process and shared by every
//! core, and during a reload the old set and the new one together until the swap. A replaced set
//! stays for as long as a unit compiled against it does, or a request on that unit. A reload that
//! changes a file drops those units, so then it is the requests in flight. On disk, one entry per
//! component file per build, under the cache's own size cap.
//!
//! # What it costs
//!
//! Reading the built-in manifests is a start's `built_in` phase: 5,726 allocations, 22.8% of a
//! one-line `nvs check`'s start, measured by `bun nv start-cost` from a directory with no
//! `nvs.toml`. Every compile pays it, whether or not the program names a built-in class.
//!
//! **The manifests are not parsed lazily, by namespace.** A program that names none of them would
//! skip that phase, and the latency it buys is under a millisecond. It is declined because the
//! list is walked whole in four places, and each would have to ask for a namespace instead:
//! `nvs_hir`'s resolver declares every class before it resolves a name, its member table declares
//! every class's members, and `nvs_types` seeds the signature table and the enum table from every
//! manifest. The checker would also need to learn which components the resolver reached.
//! **Simplicity** outranks **memory footprint** (`rule:programs/memory-priority`), so the parse
//! stays eager and once per process.

use std::collections::BTreeMap;
use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use nvs_config::cache::{Digest, artifact_key, content_hash, env_hash};
use nvs_config::resolve::Origin;
use nvs_config::tree::{Config, Extension};
use nvs_config::value::{Quantity, Unit};
use nvs_diagnostics::{Diagnostic, SourceMap};
use nvs_ext::call::{
    Answer, Budget, FileOpen, FileSlot, Host, Incoming, Lender, Lending, Level, Limit, Outbound,
    Outcome, Outgoing, Request, Unsent,
};
use nvs_ext::convert::{Key, Value as Crossed, fits};
use nvs_ext::grants::Caller;
use nvs_ext::load::{
    Builtin, CacheKey, Entry, Extension as Loaded, Lent, Loader, ModuleCache, Set,
};
use nvs_ext::manifest::Manifest;
use nvs_ext::types::{CORE_CLASSES, CoreRecord, Field, NovisType};
use nvs_runtime::{
    Ctx, Fault, HelperResult, NvsArray, NvsStr, SafepointFlags, SlotKey, Tag, ThrownClass, Value,
    WeakSafepointView,
};
use nvs_stdlib::ext_record::Part;
use parking_lot::Mutex;

use crate::cache::Cache;

/// The slots of a host in a process that runs one request at a time: `nvs run`, a program's tests,
/// the shared test worker, and `nvs ext build` checking what it packs. A few instances at once are
/// enough there. **What it spends:** the table pool commits about 20 MiB at the engine's start,
/// where a pool sized for the default `max_in_flight` commits 1.25 GiB, and many test processes
/// at once run out of the page file on Windows.
const ONE_REQUEST_SLOTS: u32 = 64;

/// How many slots [`host`] makes the pool with: [`ONE_REQUEST_SLOTS`] until [`size_pool`] reads a
/// served configuration.
static SLOTS: AtomicU32 = AtomicU32::new(ONE_REQUEST_SLOTS);

/// What a process loads its extensions for, which decides how large the host's pool is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Requests {
    /// `nvs serve` and its reload: room for every request `max_in_flight` admits ([`pool_size`]).
    Served,
    /// A process that runs one request at a time: [`ONE_REQUEST_SLOTS`].
    One,
}

/// The process's one host, made by the first [`loaded`] that has an entry to load, or by the first
/// call into a built-in component.
static HOST: OnceLock<Host> = OnceLock::new();

/// The process's one loader, compiling into [`HOST`]'s engine.
static LOADER: OnceLock<Loader> = OnceLock::new();

/// The set the configuration now serving loaded, which [`install`] replaces whole.
static LIVE: Mutex<Option<Arc<Set>>> = Mutex::new(None);

/// The built-in components' manifests, read on the first compile and shared by every list
/// [`with_built_in`] returns.
static BUILT_IN_MANIFESTS: OnceLock<Vec<Arc<Manifest>>> = OnceLock::new();

/// The built-in components, made on the first call into one, or why the engine did not start.
static BUILT_IN: OnceLock<Result<Vec<Builtin>, String>> = OnceLock::new();

/// The built-in components' manifests, then `manifests`: every class a program is typed against
/// (`rule:packaging/the-first-party-components-are-built-in`). An `[[extension]]` entry cannot
/// declare a `Novis\` class, so no class appears twice.
///
/// No manifest is copied. A built-in one is shared with the process's list, and each of
/// `manifests` is wrapped once. What it spends: one atomic count per manifest, and one count bump
/// per built-in entry at each call. Declined: borrowing `&'static Manifest` beside the program's
/// own list, which splits every reader into two iterators for the same saving.
pub(crate) fn with_built_in(manifests: Vec<Manifest>) -> Vec<Arc<Manifest>> {
    built_in_manifests()
        .iter()
        .cloned()
        .chain(manifests.into_iter().map(Arc::new))
        .collect()
}

/// The text of the Novis source file a component carries under `name`, the name the front end
/// gives it in a source map: the component's class, `:` and the file's path. The built-in
/// components are looked in first, then `extensions`, the `[[extension]]` set of the start that
/// asks. `None` for any other name. A carried file has no path on disk, so a program's manifest
/// names it by `name` (`crate::whole`), and a later start finds its text in the set that start
/// loaded: an edit to an extension's source, a removed extension or another pin finds other
/// text or none. No process-wide set is read, so two starts never share an answer.
///
/// Cost: the built-in manifests' read on the first call of the process, then one scan of the
/// source files of the built-in manifests and of `extensions`.
pub(crate) fn carried_source<M: std::borrow::Borrow<Manifest>>(
    name: &str,
    extensions: &[M],
) -> Option<Arc<str>> {
    let name = name.trim_start_matches('\\');
    built_in_manifests()
        .iter()
        .map(|manifest| &**manifest)
        .chain(extensions.iter().map(std::borrow::Borrow::borrow))
        .find_map(|manifest| {
            let class = manifest.class.trim_start_matches('\\');
            let path = name.strip_prefix(class)?.strip_prefix(':')?;
            manifest
                .source
                .iter()
                .find(|file| file.path == path)
                .map(|file| file.text.clone())
        })
}

/// The built-in components' manifests, read on the first call from the copies the binary stores.
fn built_in_manifests() -> &'static [Arc<Manifest>] {
    BUILT_IN_MANIFESTS.get_or_init(|| {
        nvs_ext::load::builtin_manifests()
            .unwrap_or_else(|refused| panic!("a built-in component does not read: {refused}"))
            .into_iter()
            .map(Arc::new)
            .collect()
    })
}

/// The built-in component declaring `class`, compiled on the first call into it. `config` places
/// the compiled form in the artifact cache, when the first call has one. `None` when no built-in
/// component declares `class`.
///
/// The first call is made inside a request, and what it compiles is the process's for as long as
/// it runs, so the compile runs inside a [`Detached`](nvs_runtime::budget::Detached) bracket. A
/// fresh compile allocates on the engine's worker threads and frees on this one, so without the
/// bracket the request's balance fell by those frees, and its ceiling bought it the difference.
fn built_in(class: &str, config: Option<&Config>) -> Option<Result<&'static Loaded, String>> {
    let _process = nvs_runtime::budget::Detached::begin();
    let built_in = BUILT_IN.get_or_init(|| {
        let loader = loader()?.clone();
        let loader = match config.and_then(Modules::placed) {
            Some(modules) => loader.with_cache(Arc::new(modules)),
            None => loader,
        };
        loader.builtins().map_err(|refused| refused.reason)
    });
    let built_in = match built_in {
        Ok(built_in) => built_in,
        Err(reason) => return Some(Err(reason.clone())),
    };
    let builtin = built_in
        .iter()
        .find(|builtin| builtin.manifest().class == class)?;
    Some(
        builtin
            .extension()
            .map_err(|refused| refused.reason.clone()),
    )
}

/// The built-in components declaring a class of `classes`, each compiled or read from the
/// artifact cache now, in the order of `classes`. `nvs serve` calls it before it accepts, with
/// the classes its compiled units call, so no request pays the load. A class no built-in
/// component declares is skipped. Returns each component that loaded, and why each that did not.
/// One that did not load fails again on its first call, which throws as it does without this.
///
/// **What it spends at start:** nothing for no classes. Otherwise one cache read per component,
/// or one expand and compile on a cold cache, once per binary. The compiled form is held for the
/// process, as the first call would hold it.
pub(crate) fn load_built_in<'a>(
    classes: impl IntoIterator<Item = &'a str>,
    config: &Config,
) -> Vec<Result<&'static str, String>> {
    classes
        .into_iter()
        .filter_map(|class| built_in(class, Some(config)))
        .map(|loaded| loaded.map(|extension| extension.manifest.builtin.as_deref().unwrap_or("")))
        .collect()
}

/// Every entry of `config`'s `[[extension]]` array, loaded into one set. A [`Requests::Served`]
/// load sizes the host's pool from `config`, and a [`Requests::One`] load keeps the small pool.
///
/// `origins` and `sources` are the resolved tree's, so a refusal points at the entry's line.
///
/// # Errors
///
/// `E0652` for the first entry whose file does not load, whose class an earlier entry
/// declares, or whose `[ext.<name>]` block its manifest's settings refuse, and for an engine
/// that cannot be made. `E0601` for an `[ext.<name>]` block no loaded extension declares.
/// Nothing is installed.
pub(crate) fn loaded(
    config: &Config,
    origins: &BTreeMap<String, Origin>,
    sources: &SourceMap,
    requests: Requests,
) -> Result<Set, Diagnostic> {
    if requests == Requests::Served {
        size_pool(config);
    }
    let mut set = Set::default();
    let mut cached: Option<Loader> = None;
    for (index, written) in config.extension.iter().enumerate() {
        let entry = entry(index, written, origins);
        let refuse = |reason: &str| {
            nvs_config::extension::not_loaded(
                index,
                &entry.path.to_string_lossy(),
                reason,
                origins,
                sources,
            )
        };
        if cached.is_none() {
            let loader = loader().map_err(|reason| refuse(&reason))?.clone();
            cached = Some(match Modules::placed(config) {
                Some(modules) => loader.with_cache(Arc::new(modules)),
                None => loader,
            });
        }
        let loader = cached.as_ref().expect("the loader is made above");
        let extension = match crate::bundle::extension_file(&entry.path) {
            Some(bytes) => loader.load_bytes(&entry, bytes),
            None => loader.load(&entry),
        }
        .map_err(|refused| refuse(&refused.reason))?;
        if let Some(settings) = &extension.manifest.settings
            && let Some(block) = config.ext.get(&settings.name)
        {
            let block = match serde_json::to_value(block) {
                Ok(serde_json::Value::Object(block)) => block,
                _ => return Err(refuse(&format!("`[ext.{}]` is not a table", settings.name))),
            };
            settings.check(&block).map_err(|reason| refuse(&reason))?;
        }
        set.insert(extension)
            .map_err(|refused| refuse(&refused.reason))?;
    }
    let declared: Vec<&str> = set
        .extensions()
        .iter()
        .filter_map(|extension| extension.manifest.settings.as_ref())
        .map(|settings| settings.name.as_str())
        .collect();
    if let Some(name) = config
        .ext
        .keys()
        .find(|name| !declared.contains(&name.as_str()))
    {
        return Err(nvs_config::extension::undeclared_settings(
            name, &declared, origins,
        ));
    }
    Ok(set)
}

/// Sizes the host's pool from `config`, where no host exists yet, with [`pool_size`]. The module
/// doc's *the host has room for every request in flight*.
fn size_pool(config: &Config) {
    if HOST.get().is_some() {
        return;
    }
    SLOTS.store(pool_size(config), Ordering::Relaxed);
}

/// The places a pool needs for `config`: `max_in_flight` times the classes one request can call,
/// the built-in components and each `[[extension]]` entry, and at most
/// `nvs_ext::call::MOST_PLACES`, which bounds the memory the table pool commits.
fn pool_size(config: &Config) -> u32 {
    let in_flight = config
        .server
        .as_ref()
        .and_then(|server| server.max_in_flight)
        .unwrap_or(nvs_config::defaults::SERVER_MAX_IN_FLIGHT);
    let classes = built_in_manifests().len() + config.extension.len();
    let slots = in_flight
        .saturating_mul(u64::try_from(classes.max(1)).unwrap_or(u64::MAX))
        .min(u64::from(nvs_ext::call::MOST_PLACES));
    u32::try_from(slots).unwrap_or(nvs_ext::call::MOST_PLACES)
}

/// The manifests of `config`'s `[[extension]]` entries, read without compiling a component: what
/// the compiler types an extension call against (`rule:packaging/extension-calls-are-statically-typed`).
///
/// # Errors
///
/// `E0652` at the first entry whose file, pin or manifest does not read, or whose class an
/// earlier entry declares.
pub(crate) fn manifests(
    config: &Config,
    origins: &BTreeMap<String, Origin>,
    sources: &SourceMap,
) -> Result<Vec<nvs_ext::manifest::Manifest>, Diagnostic> {
    let entries: Vec<Entry> = config
        .extension
        .iter()
        .enumerate()
        .map(|(index, written)| entry(index, written, origins))
        .collect();
    nvs_ext::load::read_manifests_with(&entries, |entry| {
        crate::bundle::extension_file(&entry.path)
            .map_or_else(|| std::fs::read(&entry.path), |bytes| Ok(bytes.to_vec()))
    })
    .map_err(|(index, refused)| {
        nvs_config::extension::not_loaded(
            index,
            &entries[index].path.to_string_lossy(),
            &refused.reason,
            origins,
            sources,
        )
    })
}

/// Makes `set` the live one, replacing the set the previous configuration loaded.
pub(crate) fn install(set: Set) {
    *LIVE.lock() = Some(Arc::new(set));
}

/// The loader, made on the first call. `nvs ext build` checks what it packs with this one, so a
/// file it writes passed the checks boot makes.
pub(crate) fn loader() -> Result<&'static Loader, String> {
    if let Some(loader) = LOADER.get() {
        return Ok(loader);
    }
    let host = host()?;
    Ok(LOADER.get_or_init(|| Loader::new(host.engine())))
}

/// The host, made on the first call.
fn host() -> Result<&'static Host, String> {
    if let Some(host) = HOST.get() {
        return Ok(host);
    }
    let host = Host::new(SLOTS.load(Ordering::Relaxed), |_| Ok(()))
        .map_err(|err| format!("the WebAssembly engine did not start: {err:#}"))?;
    Ok(HOST.get_or_init(|| host))
}

/// The set the configuration now serving loaded, or `None` before the first boot.
pub(crate) fn live() -> Option<Arc<Set>> {
    LIVE.lock().clone()
}

/// `set` where it declares a class of `called`, the extension classes a unit typed against it
/// calls: what the unit keeps. `None` for a unit that calls the built-in components alone, which no
/// reload replaces.
pub(crate) fn kept_for(set: Option<Arc<Set>>, called: &[String]) -> Option<Arc<Set>> {
    set.filter(|set| called.iter().any(|class| declares(set, class)))
}

/// Whether an extension of `set` declares `class`.
fn declares(set: &Set, class: &str) -> bool {
    set.extensions()
        .iter()
        .any(|extension| extension.manifest.class == class)
}

/// The set the calls of a unit typed against `typed` run in: `live` where it has each class of
/// `typed` from a file with the same SHA-256, and `typed` otherwise. A signature is part of the
/// file, so the two then differ in `grants` and `memory` at most, and the operator's newest win.
fn in_force(typed: &Arc<Set>, live: Option<Arc<Set>>) -> Arc<Set> {
    live.filter(|live| {
        typed.extensions().iter().all(|wanted| {
            live.extensions().iter().any(|extension| {
                extension.manifest.class == wanted.manifest.class
                    && extension.sha256 == wanted.sha256
            })
        })
    })
    .unwrap_or_else(|| Arc::clone(typed))
}

/// The manifests of `set`, the live one ([`live`]), which `nvs serve` types a program against
/// (`rule:packaging/extension-calls-are-statically-typed`). Empty before the first boot and for
/// a configuration with no `[[extension]]`.
///
/// Each carries its extension's source files in [`Manifest::source`], as
/// [`nvs_ext::load::read_manifests`] fills them for `nvs run`, so a class under the extension's
/// namespace resolves with no `autoload` line
/// (`rule:packaging/an-extension-package-carries-two-payloads`). The loader keeps those files on
/// the [`nvs_ext::load::Extension`] and not in its manifest.
pub(crate) fn manifests_of(set: Option<&Set>) -> Vec<Manifest> {
    set.map_or_else(Vec::new, |set| {
        set.extensions()
            .iter()
            .map(|extension| Manifest {
                source: extension.source.files.clone(),
                ..extension.manifest.clone()
            })
            .collect()
    })
}

/// The host `nvs serve` installs on every worker: each request's calls run in a [`Calls`] kept
/// in that request's tree (`nvs_runtime::TreeState::extensions`), so the request's resources
/// are dropped when the tree is.
pub(crate) struct Served;

impl nvs_runtime::extension::Extensions for Served {
    fn call(&self, ctx: &mut Ctx, class: &str, method: &str, args: &[Value]) -> HelperResult {
        // The unit's own set. A class it does not declare is a built-in component's, or is not
        // loaded, and its calls run over no set at all.
        let typed = ctx
            .unit_extensions()
            .and_then(|set| Arc::clone(set).downcast::<Set>().ok())
            .filter(|set| declares(set, class));
        in_tree(ctx, class, method, args, typed.as_ref(), |typed| {
            in_force(typed, live())
        })
    }
}

/// The host `nvs test` installs on the suite's thread, on each core it starts and on the
/// `--shared-worker` thread (`crate::shared`): as [`Served`], but over the one set the suite
/// loaded. Each test or case runs under a parent context of its own, so its calls run in a
/// [`Calls`] of its own, under its own budget, and its instances end with it. A [`Calls`] that
/// outlived the tree it was made in would read that tree's spent CPU as all of it.
pub(crate) struct Tested(pub(crate) Arc<Set>);

impl nvs_runtime::extension::Extensions for Tested {
    fn call(&self, ctx: &mut Ctx, class: &str, method: &str, args: &[Value]) -> HelperResult {
        in_tree(ctx, class, method, args, Some(&self.0), Arc::clone)
    }
}

/// What a request tree keeps of its extension calls: one [`Calls`] per set a unit in the tree was
/// typed against, each under that set, and the one of the built-in components under `None`. A
/// child script is a unit of its own, so after a reload it may have another set than its parent.
/// Two units whose calls run in one set share its [`Calls`].
///
/// What it spends: one entry per such set, for the request, and one lock per call.
#[derive(Default)]
struct InTree(Mutex<Vec<Kept>>);

/// One entry of an [`InTree`]: the set its units were typed against, and their calls.
type Kept = (Option<Arc<Set>>, Arc<Calls>);

impl InTree {
    /// The [`Calls`] of units typed against `typed`, made over the set `chosen` gives at their
    /// first call. A later call finds the same one, so a request's resources stay in reach across a
    /// reload.
    fn calls(
        &self,
        typed: Option<&Arc<Set>>,
        chosen: impl FnOnce(&Arc<Set>) -> Arc<Set>,
    ) -> Arc<Calls> {
        let mut kept = self.0.lock();
        let known = kept.iter().find(|(of, _)| match (of, typed) {
            (Some(of), Some(typed)) => Arc::ptr_eq(of, typed),
            (None, None) => true,
            _ => false,
        });
        if let Some((_, calls)) = known {
            return Arc::clone(calls);
        }
        let set = typed.map_or_else(Arc::default, chosen);
        let calls = kept
            .iter()
            .find(|(_, calls)| Arc::ptr_eq(&calls.set, &set))
            .map_or_else(
                || Arc::new(Calls::serving(Arc::clone(&set))),
                |(_, calls)| Arc::clone(calls),
            );
        kept.push((typed.cloned(), Arc::clone(&calls)));
        calls
    }
}

/// Calls `class::method` through the [`Calls`] that `ctx`'s request tree keeps for `typed`, the
/// set the calling unit was typed against ([`InTree::calls`]).
fn in_tree(
    ctx: &mut Ctx,
    class: &str,
    method: &str,
    args: &[Value],
    typed: Option<&Arc<Set>>,
    chosen: impl FnOnce(&Arc<Set>) -> Arc<Set>,
) -> HelperResult {
    let host = ctx.tree_handle().extensions(|| {
        Ok::<_, Fault>(Arc::new(InTree::default()) as Arc<dyn std::any::Any + Send + Sync>)
    })?;
    let calls = host
        .downcast_ref::<InTree>()
        .expect("only these hosts set a tree's extensions, and one set them above")
        .calls(typed, chosen);
    nvs_runtime::extension::Extensions::call(&*calls, ctx, class, method, args)
}

/// The extensions a run loaded, and the requests their calls run in. Dropping it ends the
/// requests: every resource a guest returned is dropped in its guest. A failure of a destructor
/// is the extension's, and the request has already finished, so it is not reported.
///
/// **One request per `grants:` narrowing in the tree**
/// (`rule:security/extension-grants-are-an-intersection`). An instance's preopens are fixed
/// when it is made, from its caller's grants. A child script whose `grants:` is narrower than its
/// parent's therefore calls through a request of its own, made at its first call, and never
/// reaches an instance the parent made. Children with the same narrowing share one. So a tree
/// holds an instance of a class per distinct narrowing that called it, each taking its own place
/// in the host's pool.
pub(crate) struct Calls {
    set: Arc<Set>,
    /// The host the requests are made on: the process's one, or a test's own.
    on: Option<&'static Host>,
    requests: Mutex<Vec<Arc<Held>>>,
}

/// One request of a [`Calls`] and the budget its instances are charged to.
type Held = (Request, Arc<Spent>);

impl Calls {
    /// The host of calls into `set`.
    pub(crate) fn new(set: Set) -> Self {
        Self::serving(Arc::new(set))
    }

    /// The host of one request's calls into `set`, which other requests share.
    fn serving(set: Arc<Set>) -> Self {
        Self {
            set,
            on: None,
            requests: Mutex::new(Vec::new()),
        }
    }

    /// The request and its budget for `ctx`'s `grants:` narrowing, made at the first call from
    /// a context of `ctx`'s request tree that has that narrowing, with that context's
    /// configuration.
    fn request(&self, ctx: &Ctx) -> Result<Arc<Held>, Fault> {
        let mut requests = self.requests.lock();
        let narrowed = ctx.grant_filter();
        if let Some(request) = requests
            .iter()
            .find(|request| request.1.narrowed.as_deref() == narrowed)
        {
            return Ok(Arc::clone(request));
        }
        let host = match self.on {
            Some(host) => host,
            None => host().map_err(|reason| Fault::thrown_as(ThrownClass::Extension, reason))?,
        };
        let spent = Arc::new(Spent::of(ctx));
        let request = Arc::new((host.request(spent.clone()), spent));
        requests.push(Arc::clone(&request));
        Ok(request)
    }
}

impl Drop for Calls {
    /// A request a running call still holds ends when that call drops it, without
    /// [`Request::end`]; no call runs once the tree that keeps this has ended.
    ///
    /// The end drive runs the guests' destructors with no request to work for
    /// (`rule:packaging/a-fresh-instance-per-request`). An outbound request or a read a
    /// destructor makes is dropped unsent, so its guest gets the refusal [`nvs_ext::call::Answer`]
    /// gives. The drive stops at [`Spent::end_by`], and the instances are dropped there with
    /// whatever their destructors had not finished.
    fn drop(&mut self) {
        let requests = std::mem::take(self.requests.get_mut());
        for request in requests {
            if let Ok((request, spent)) = Arc::try_unwrap(request) {
                let at = spent.end_by(Instant::now());
                drop(ended(request.end(), &spent, at));
            }
        }
    }
}

/// Drives `end`, a request's end, on the calling task until `at`, refusing every outbound
/// request and read it queues on `spent`. `None` means `at` passed, and `end` is dropped.
fn ended<T>(end: impl Future<Output = T>, spent: &Spent, at: Instant) -> Option<T> {
    nvs_host::block_on::block_on_until(end, at, || spent.refuse_queued())
}

/// The answer to a guest's send or read made once its request is over its memory ceiling.
const OVER: &str = "the request is over its memory limit";

/// A request's budget for its guests: the request's own CPU deadline and memory count, and its
/// own log, clock, generator and configuration.
///
/// The CPU deadline is the request tree's: a guest's time is spent when the tree's safepoint word
/// carries `CPU_LIMIT`, which the watchdog raises against everything the request has run since it
/// started, the guest's turns on its core included. A guest's linear memory is charged to the
/// memory count the runtime keeps for the running request (`nvs_runtime::budget`), so it meets
/// the one `[limits] memory` ceiling the program's own values meet. Memory a tree gives back on
/// another core leaves that core's count, as every other block the tree frees there does.
///
/// A guest runs while the request's context is borrowed by the call, so this keeps what it needs
/// of the context beside it. [`Spent::enter`] copies the context's fixed clock and seed in
/// before each call, and [`Spent::leave`] writes the advanced seed back and the guest's log lines
/// out after it. A test's `#[Test(at: …)]` and `#[Test(seed: …)]` therefore reach a guest, and one
/// seed fixes the draws `Core\Random` and a guest make together. Lines a guest writes while its
/// resources are dropped at the request's end have no context left to write to, and are dropped.
///
/// A guest's outbound HTTP request waits in [`Spent`] until the call that runs the guest polls
/// it, and [`Spent::sends`] sends it from there with the calling task's context, through
/// `nvs_stdlib::extension_send`. The task parks on the socket as a `Core\Http\Client` call does,
/// so the other tasks on its core run while the guest waits.
///
/// A guest's read of a lent source waits in [`Spent`] the same way, and [`Spent::reads`] serves
/// it from the call's own arguments (`rule:core-classes/spreadsheet-reads-as-a-stream`): a range
/// of a `bytes` argument is copied from the runtime's string, and a range of an open
/// `Core\IO\File`, a part or a body stream is read through `nvs_stdlib::extension_source_range`.
/// So a source is never copied whole as it crosses, and only the ranges the guest reads leave the
/// program's memory. A part or a body is held whole on the request by its first range, under
/// `[limits] request_body`.
///
/// What it spends: one copy of the request's configuration, which is an `Arc` of its snapshot and
/// the few keys the request set for itself, the `grants:` list of the isolate that
/// made the request, each logged line until the call that wrote it returns, each outbound
/// request until it is sent, and each read until it is served.
///
/// A request over its memory ceiling gets no more host work for its guests. A send or a read
/// asked after the crossing is answered with [`OVER`] and does nothing, and the answer wakes the
/// guest, so the next epoch tick ends the call as the memory limit.
pub(crate) struct Spent {
    /// Weak, because the tree keeps this budget: a strong view would be a cycle, and the tree
    /// and its instance would never be dropped. A tree that has ended reads as spent.
    tree: WeakSafepointView,
    started: Instant,
    config: Option<nvs_config::Request>,
    narrowed: Option<Vec<nvs_config::capability::Cap>>,
    /// The tree's wall deadline as the last call found it, for the end drive of a tree that has
    /// ended. `None` for a request with no `wall_time`.
    wall: Mutex<Option<Instant>>,
    clock: Mutex<Option<i128>>,
    seed: Mutex<Option<u64>>,
    lines: Mutex<Vec<(Level, String, String)>>,
    outbound: Mutex<Vec<(Outgoing, Answer)>>,
    reads: Mutex<Vec<(u64, u64, u64, Lender)>>,
}

impl Spent {
    /// The budget of the request `ctx` runs: its tree, its snapshot and its grants.
    fn of(ctx: &Ctx) -> Self {
        Self {
            tree: ctx.safepoint_view().downgrade(),
            started: Instant::now(),
            config: ctx.config().cloned(),
            narrowed: ctx.grant_filter().map(<[_]>::to_vec),
            wall: Mutex::new(ctx.safepoint_view().wall_deadline()),
            clock: Mutex::new(None),
            seed: Mutex::new(None),
            lines: Mutex::new(Vec::new()),
            outbound: Mutex::new(Vec::new()),
            reads: Mutex::new(Vec::new()),
        }
    }

    /// Copies `ctx`'s fixed clock and seed in, and its wall deadline, before a call.
    fn enter(&self, ctx: &Ctx) {
        *self.wall.lock() = ctx.safepoint_view().wall_deadline();
        *self.clock.lock() = ctx.fixed_clock();
        *self.seed.lock() = ctx.random_state();
    }

    /// Writes the advanced seed back to `ctx`, and the lines the guest logged to its log, after a
    /// call.
    ///
    /// A configured log target that fails to write is not reported: the line is the guest's, and
    /// the program did not ask for it.
    fn leave(&self, ctx: &mut Ctx) {
        if let Some(state) = *self.seed.lock() {
            ctx.set_random_state(state);
        }
        let lines = std::mem::take(&mut *self.lines.lock());
        for (level, channel, message) in lines {
            let level = match level {
                Level::Debug => nvs_render::Level::Debug,
                Level::Info => nvs_render::Level::Info,
                Level::Warn => nvs_render::Level::Warn,
                Level::Error => nvs_render::Level::Error,
                Level::Critical => nvs_render::Level::Critical,
            };
            drop(nvs_stdlib::extension_line(ctx, level, &channel, &message));
        }
    }

    /// The instant the end drive stops, for a drive that starts at `now`
    /// (`rule:errors/on-limit`, `rule:http-server/a-request-outlives-a-client-that-goes-away`).
    ///
    /// Under a `wall_time` it is the tree's wall deadline, and never sooner than `[limits]
    /// fatal_reserve_time` after `now`, so a request stopped at its deadline still drops its
    /// resources. With no `wall_time` it is `[limits] disconnect_grace` after `now`. A tree that
    /// has ended gives the deadline the last call found.
    fn end_by(&self, now: Instant) -> Instant {
        let wall = self.tree.wall_deadline().unwrap_or_else(|| {
            // The tree has ended, so the deadline is the one the last call found.
            *self.wall.lock()
        });
        match wall {
            Some(deadline) => deadline.max(
                now + self.duration(
                    "fatal_reserve_time",
                    nvs_config::defaults::LIMITS_FATAL_RESERVE_TIME,
                ),
            ),
            None => now + self.duration("disconnect_grace", nvs_config::app::DISCONNECT_GRACE),
        }
    }

    /// The `[limits]` duration `leaf` of the request's configuration, or `default` where it
    /// states none.
    fn duration(&self, leaf: &str, default: Duration) -> Duration {
        match self
            .config
            .as_ref()
            .map(|config| config.limit(leaf, Unit::Duration))
        {
            Some(nvs_config::Reading::Read(Quantity::Nanos(nanos))) if nanos > 0 => {
                Duration::from_nanos(nanos)
            }
            _ => default,
        }
    }

    /// Drops every outbound request and read a guest has queued, so each gives its guest the
    /// refusal its `Answer` or `Lender` gives when dropped. Returns whether there was one, so the
    /// end drive polls again at once.
    fn refuse_queued(&self) -> bool {
        let sends = std::mem::take(&mut *self.outbound.lock());
        let reads = std::mem::take(&mut *self.reads.lock());
        !sends.is_empty() || !reads.is_empty()
    }

    /// Sends every outbound request a guest has made since the last poll, with `ctx`, and gives
    /// each its response. Returns whether there was one, so the call is polled again at once.
    fn sends(&self, ctx: &mut Ctx) -> bool {
        let queued = std::mem::take(&mut *self.outbound.lock());
        let any = !queued.is_empty();
        for (request, answer) in queued {
            answer.fill(if self.memory_spent() {
                Err(Unsent::Refused(OVER.to_owned()))
            } else {
                sent(ctx, request)
            });
        }
        any
    }

    /// Serves every read a guest has made of a source in `lent` since the last poll, with `ctx`.
    /// Returns whether there was one, so the call is polled again at once.
    fn reads(&self, ctx: &mut Ctx, lent: &[Value]) -> bool {
        let queued = std::mem::take(&mut *self.reads.lock());
        let any = !queued.is_empty();
        for (id, offset, length, lender) in queued {
            let source = usize::try_from(id)
                .ok()
                .and_then(|id| lent.get(id).copied());
            if self.memory_spent() {
                lender.fill(Err(OVER.to_owned()));
                continue;
            }
            lender.fill(match source {
                None => Err(format!("no source was lent to this call as {id}")),
                Some(source) => match source.as_bytes() {
                    Some(bytes) => {
                        let start =
                            usize::try_from(offset).map_or(bytes.len(), |at| at.min(bytes.len()));
                        let take = usize::try_from(length).unwrap_or(usize::MAX);
                        Ok(bytes[start..start.saturating_add(take).min(bytes.len())].to_vec())
                    }
                    None => nvs_stdlib::extension_source_range(ctx, source, offset, length)
                        .map_err(fault_text),
                },
            });
        }
        any
    }
}

/// `request` sent through `Core\Http\Client`'s transport, under `ctx`'s grants, following a
/// redirect only to a host the extension may connect to.
fn sent(ctx: &mut Ctx, request: Outgoing) -> Result<Incoming, Unsent> {
    let Outgoing {
        method,
        url,
        headers,
        body,
        connect,
    } = request;
    match nvs_stdlib::extension_send(ctx, &method, &url, headers, body, &connect) {
        Ok(reply) => Ok(Incoming {
            status: u16::try_from(reply.status).unwrap_or(u16::MAX),
            headers: reply.headers,
            body: reply.body,
        }),
        Err(
            Fault::Thrown(ThrownClass::Timeout, message)
            | Fault::ThrownWithSlots(ThrownClass::Timeout, message, _),
        ) => Err(Unsent::Timeout(message.into_owned())),
        Err(
            Fault::Thrown(ThrownClass::Io, message)
            | Fault::ThrownWithSlots(ThrownClass::Io, message, _),
        ) => Err(Unsent::Connection(message.into_owned())),
        Err(
            Fault::Thrown(_, message)
            | Fault::ThrownWithSlots(_, message, _)
            | Fault::Fatal(message),
        ) => Err(Unsent::Refused(message.into_owned())),
        Err(_) => Err(Unsent::Refused(format!("`{method} {url}` was not sent"))),
    }
}

impl Budget for Spent {
    fn cpu_spent(&self) -> bool {
        self.tree
            .flags()
            .is_none_or(|flags| flags.contains(SafepointFlags::CPU_LIMIT))
    }

    /// The verdict behind the `MEMORY_LIMIT` flag the allocator raises at the crossing: the
    /// running request holds more than its ceiling, or an allocation of it was refused. It reads
    /// the counters rather than the flag, because a collection may bring the request back under
    /// before the flag is cleared. A guest runs on its request's own thread, so these are the
    /// request's counters.
    fn memory_spent(&self) -> bool {
        nvs_runtime::budget::over_ceiling() || nvs_runtime::budget::refused()
    }

    /// A growth the request cannot afford charges nothing and records no refusal of its own, so
    /// the `FATAL` is the call's.
    fn charge(&self, bytes: i64) -> bool {
        let delta =
            isize::try_from(bytes).unwrap_or(if bytes > 0 { isize::MAX } else { isize::MIN });
        if delta > 0 && self.left().is_some_and(|left| bytes.unsigned_abs() > left) {
            return false;
        }
        nvs_runtime::budget::carry(delta);
        true
    }

    fn left(&self) -> Option<u64> {
        nvs_runtime::budget::headroom().map(|bytes| u64::try_from(bytes).unwrap_or(u64::MAX))
    }

    /// A line the request has no room for is not kept. The refusal is recorded, so the next epoch
    /// tick ends the guest's call as the memory limit.
    fn log(&self, level: Level, channel: &str, message: &str) {
        let mut lines = self.lines.lock();
        // A full list moves to a block of twice its size.
        let list = if lines.len() == lines.capacity() {
            lines.capacity().max(4) * 2 * size_of::<(Level, String, String)>()
        } else {
            0
        };
        if nvs_runtime::budget::affords(list + channel.len() + message.len()) {
            lines.push((level, channel.to_owned(), message.to_owned()));
        }
    }

    fn wall_clock(&self) -> Duration {
        match *self.clock.lock() {
            Some(nanos) => u64::try_from(nanos).map_or(Duration::ZERO, Duration::from_nanos),
            None => SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default(),
        }
    }

    /// The time since the budget was made: a monotonic reading measures an interval that really
    /// elapsed, so a fixed clock does not fix it, as it does not fix `Core\Time::monotonic`.
    fn monotonic_clock(&self) -> u64 {
        u64::try_from(self.started.elapsed().as_nanos()).unwrap_or(u64::MAX)
    }

    fn random(&self, out: &mut [u8]) {
        match &mut *self.seed.lock() {
            Some(state) => nvs_stdlib::random::fill_seeded(state, out),
            None => rand::Rng::fill_bytes(&mut rand::rng(), out),
        }
    }

    /// Queued for [`Spent::sends`], which the call that runs the guest reaches at its next poll.
    fn send(&self, request: Outgoing) -> Outbound {
        let (outbound, answer) = Outbound::pair();
        self.outbound.lock().push((request, answer));
        outbound
    }

    /// Queues the read for [`Spent::reads`], which the call that runs the guest serves.
    fn read(&self, id: u64, offset: u64, length: u64) -> Lending {
        let (lending, lender) = Lending::pair();
        self.reads.lock().push((id, offset, length, lender));
        lending
    }

    /// One place of the share that the program's own files count in
    /// ([`Ctx::room_for_handle`]). A CLI program and a test have no share.
    fn claim_file(&self) -> Option<FileSlot> {
        let served = self
            .config
            .as_ref()
            .is_some_and(nvs_config::Request::serves);
        self.tree.claim_handle(served).map(FileSlot::new)
    }

    /// Opened beneath a handle, as a `Core\IO` write door opens one
    /// (`rule:security/writes-open-beneath-a-handle`).
    fn open_file(&self, path: &Path, how: FileOpen) -> io::Result<File> {
        let how = nvs_runtime::guest_files::Open {
            read: how.read,
            write: how.write,
            append: false,
            create: how.create,
            exclusive: how.exclusive,
            truncate: how.truncate,
            attributes: false,
        };
        nvs_runtime::guest_files::open_with(path, how)
    }

    /// Created beneath a handle, as [`Budget::open_file`] opens a file.
    fn create_dir(&self, path: &Path) -> io::Result<()> {
        nvs_runtime::guest_files::create_dir(path)
    }

    /// Renamed between two folder handles, as [`Budget::open_file`] opens a file.
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        nvs_runtime::guest_files::rename(from, to)
    }

    /// Removed from its folder's handle, as [`Budget::open_file`] opens a file.
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        nvs_runtime::guest_files::remove_file(path)
    }

    /// Removed from its folder's handle, as [`Budget::open_file`] opens a file.
    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        nvs_runtime::guest_files::remove_dir(path)
    }

    /// Read from a handle opened beneath its folder, as [`Budget::open_file`] opens a file.
    fn metadata(&self, path: &Path, follow: bool) -> io::Result<std::fs::Metadata> {
        if follow {
            nvs_runtime::guest_files::metadata(path)
        } else {
            nvs_runtime::guest_files::entry_metadata(path)
        }
    }

    /// Listed from the walked folder's handle, as [`Budget::open_file`] opens a file.
    fn read_dir(&self, path: &Path) -> io::Result<Vec<nvs_ext::call::Listed>> {
        use nvs_ext::call::ListedKind;
        use nvs_runtime::guest_files::Kind;
        Ok(nvs_runtime::guest_files::list(path, &|| self.cpu_spent())?
            .into_iter()
            .map(|entry| nvs_ext::call::Listed {
                name: entry.name,
                kind: match entry.kind {
                    Kind::Dir => ListedKind::Dir,
                    Kind::File => ListedKind::File,
                    Kind::Link => ListedKind::Link,
                    Kind::Other => ListedKind::Other,
                },
            })
            .collect())
    }

    /// The value at `ext.<block>.<key>` in the request's snapshot, as JSON.
    fn setting(&self, block: &str, key: &str) -> Option<serde_json::Value> {
        let value = self
            .config
            .as_ref()?
            .snapshot()
            .table
            .get("ext")?
            .get(block)?
            .get(key)?;
        serde_json::to_value(value).ok()
    }

    /// The `[capabilities]` of the request's snapshot, narrowed by the `grants:` list of the
    /// isolate whose context made the request.
    fn caller(&self) -> Caller<'_> {
        Caller {
            authority: self.config.as_ref().map(nvs_config::Request::authority),
            narrowed: self.narrowed.as_deref(),
        }
    }
}

impl nvs_runtime::extension::Extensions for Calls {
    fn call(&self, ctx: &mut Ctx, class: &str, method: &str, args: &[Value]) -> HelperResult {
        let refused = |reason: String| {
            Fault::thrown_as(
                ThrownClass::Extension,
                format!("`{class}::{method}`: {reason}"),
            )
        };
        let extension = match self
            .set
            .extensions()
            .iter()
            .find(|extension| extension.manifest.class == class)
        {
            Some(extension) => extension,
            None => built_in(class, ctx.config().map(|config| &config.snapshot().config))
                .ok_or_else(|| refused("the extension is not loaded".to_owned()))?
                .map_err(refused)?,
        };
        let manifest = &extension.manifest;
        let declared = manifest
            .methods
            .iter()
            .find(|declared| declared.name == method);
        let mut lent = Vec::new();
        let mut crossing = Vec::with_capacity(args.len());
        for (at, arg) in args.iter().enumerate() {
            // A `mixed` argument, and a third-party export's `bytes` argument, are lent by
            // number, so the guest reads the program's own copy.
            let lends = declared
                .and_then(|declared| declared.params.get(at))
                .is_some_and(|param| match manifest.novis_type(&param.ty) {
                    Ok(NovisType::Mixed) => true,
                    Ok(NovisType::Bytes) => manifest.builtin.is_none(),
                    _ => false,
                });
            // A built-in's `Core\Bytes::Source` is read whole here, at the call.
            let sourced = declared
                .and_then(|declared| declared.params.get(at))
                .and_then(|param| manifest.novis_type(&param.ty).ok())
                .filter(has_source);
            if let Some(ty) = sourced {
                crossing.push(read_sources(ctx, *arg, &ty, &refused)?);
                continue;
            }
            let lending = if lends {
                lent_source(ctx, *arg, &mut lent)
            } else {
                None
            };
            crossing.push(match lending {
                Some(lent) => lent.map_err(refused)?,
                None => crossed(*arg, &refused)?,
            });
        }
        // The guest's form of each list is made beside the list here, before the call asks again.
        nvs_runtime::affordable(Some(crossing.iter().map(lowered).sum()), CROSSING)?;
        let mut args = crossing;
        let in_force = ctx
            .config()
            .map_or(nvs_config::image::DEFAULT, nvs_config::image::in_force);
        nvs_ext::builtin::cap_pixels(class, method, &mut args, in_force);
        let (bytes, ratio) = nvs_stdlib::decompression_ceiling(ctx);
        let (streamed, _) = nvs_stdlib::streamed_decompression_ceiling(ctx);
        let bound = nvs_ext::builtin::Decompression {
            bytes,
            streamed,
            ratio,
        };
        nvs_ext::builtin::cap_decompression(class, method, &mut args, bound);
        let held = self.request(ctx)?;
        let (request, spent) = &*held;
        spent.enter(ctx);
        let called = drive(request.call_values(extension, method, args), || {
            let sent = spent.sends(ctx);
            spent.reads(ctx, &lent) || sent
        });
        spent.leave(ctx);
        // The task was cancelled, or stopped at its wall deadline, and the call was dropped.
        let Some(called) = called else {
            return Err(ctx.cancel());
        };
        match called {
            Ok(None) => Ok(Value::null()),
            Ok(Some(result)) => {
                let manifest = &extension.manifest;
                let ty = manifest
                    .methods
                    .iter()
                    .find(|declared| declared.name == method)
                    .map_or(Ok(NovisType::Mixed), |declared| {
                        manifest.novis_type(&declared.returns)
                    })
                    .map_err(refused)?;
                runtime(ctx, manifest, &ty, result).map_err(refused)
            }
            Err(failure) => Err(match failure.outcome() {
                Outcome::Throw(class, message) => {
                    let thrown = ThrownClass::ALL
                        .iter()
                        .copied()
                        .find(|thrown| thrown.name() == class.name())
                        .unwrap_or(ThrownClass::Extension);
                    Fault::thrown_as(thrown, message)
                }
                Outcome::Fatal(limit, message) => past(ctx, limit, message),
            }),
        }
    }
}

/// The request's end for a guest past `limit`: runs the request's limit handler, then is the
/// resource-limit `FATAL` with `message` (`rule:errors/on-limit`).
fn past(ctx: &mut Ctx, limit: Limit, message: String) -> Fault {
    ctx.run_limit_handler(match limit {
        Limit::Cpu => nvs_runtime::Limit::CpuTime,
        Limit::Memory => nvs_runtime::Limit::Memory,
    });
    Fault::fatal(message)
}

/// Runs `call` to the end on the calling task, with `nvs_host::block_on::block_on_yielding`.
/// Between two polls it runs `between`, and polls again at once when that did some work. At each
/// epoch tick the guest wakes its own call, and the task gives the core up for one turn, behind
/// the core's other ready tasks, with no deadline armed. A pending import parks the task until the
/// import's wake, which reaches the core from any thread. `None` is a cancellation, such as the
/// wall deadline's, and the call is dropped with its instance.
///
/// Every cancellation ends the drive, not only the wall time's. Telling them apart would need a
/// second read of the tree's flags here, and a group's cancellation of the task would otherwise
/// poll the guest in a loop until it returned. Dropping the future runs no Novis code, and the
/// next call makes a fresh instance. The end drive keeps the last wall deadline a call saw in
/// `Spent`, because the tree is usually gone when `Calls` is dropped. That costs one word and one
/// lock per call.
fn drive<T>(call: impl Future<Output = T>, between: impl FnMut() -> bool) -> Option<T> {
    nvs_host::block_on::block_on_yielding(call, between)
}

/// `value` lent to a guest by its number in `lent`, when it is a source the guest reads a range at
/// a time: a `bytes` value, an open `Core\IO\File`, a `Core\Request\Part` or a
/// `Core\Request\BodyStream` (`rule:core-classes/spreadsheet-reads-as-a-stream`).
/// `None` for any other value, which crosses as [`crossed`] gives it.
fn lent_source(
    ctx: &mut Ctx,
    value: Value,
    lent: &mut Vec<Value>,
) -> Option<Result<Crossed, String>> {
    let size = match value.as_bytes() {
        Some(bytes) => Ok(u64::try_from(bytes.len()).unwrap_or(u64::MAX)),
        None => nvs_stdlib::extension_source_size(ctx, value)?.map_err(fault_text),
    };
    Some(size.map(|size| {
        let id = u64::try_from(lent.len()).unwrap_or(u64::MAX);
        lent.push(value);
        Crossed::Lent { id, size }
    }))
}

/// Whether a value of `ty` has a `Core\Bytes::Source` in it.
fn has_source(ty: &NovisType) -> bool {
    match ty {
        NovisType::Source => true,
        NovisType::List(item) | NovisType::Optional(item) => has_source(item),
        NovisType::Keyed(_, value) => has_source(value),
        NovisType::Shape(fields) => fields.iter().any(|(_, _, ty)| has_source(ty)),
        NovisType::Union { cases, .. } => cases
            .iter()
            .any(|(_, fields)| fields.iter().any(|(_, _, ty)| has_source(ty))),
        _ => false,
    }
}

/// `value` as it crosses where the manifest's type is `ty`, with each `Core\Bytes::Source` in it
/// read whole (`rule:core-api/a-member-takes-the-source-the-program-holds`). A built-in component
/// parses one whole buffer, so a file, a part or a body stream crosses as the `bytes` it holds.
/// A file is read from its start and keeps its position. A part or a body stream is held on the
/// request until the walk advances. The read and each copy stop at the request's memory limit.
/// Every value with no source in its type crosses as [`crossed`] gives it.
///
/// **What it spends:** the source's size twice while the call runs, once in the copy that crosses
/// and once in the guest; a part or a body stream also holds its own bytes until the walk advances.
fn read_sources(
    ctx: &mut Ctx,
    value: Value,
    ty: &NovisType,
    refused: &dyn Fn(String) -> Fault,
) -> Result<Crossed, Fault> {
    if !has_source(ty) || value.tag() == Some(Tag::Null) {
        return crossed(value, refused);
    }
    match ty {
        NovisType::Source => {
            // The copy that crosses and the guest's own copy are both alive while the call
            // runs, so the request must afford the size twice before anything is read.
            let afford_twice = |size: u64| {
                nvs_runtime::affordable(
                    size.checked_mul(2)
                        .and_then(|twice| usize::try_from(twice).ok()),
                    "a component reading a `Core\\Bytes::Source`",
                )
            };
            if let Some(bytes) = value.as_bytes() {
                afford_twice(u64::try_from(bytes.len()).unwrap_or(u64::MAX))?;
                return Ok(Crossed::Bytes(bytes.to_vec()));
            }
            let Some(size) = nvs_stdlib::extension_source_size(ctx, value) else {
                return Err(refused(
                    "a source is `bytes`, an open `Core\\IO\\File`, a `Core\\Request\\Part` or a `Core\\Request\\BodyStream`".to_owned(),
                ));
            };
            let size = size?;
            afford_twice(size)?;
            Ok(Crossed::Bytes(nvs_stdlib::extension_source_range(
                ctx, value, 0, size,
            )?))
        }
        NovisType::Optional(inner) => read_sources(ctx, value, inner, refused),
        NovisType::List(item) | NovisType::Keyed(_, item) => {
            let array = value
                .as_array()
                .ok_or_else(|| refused("a list that is not an array".to_owned()))?;
            let mut entries = room_for(array.count())?;
            let mut from = 0;
            while let Some(slot) = array.next_slot(from) {
                let key = match array.slot_key(slot) {
                    Some(SlotKey::Index(index)) => Key::Int(index),
                    Some(SlotKey::Str(key)) => key_of(key.as_bytes(), refused)?,
                    None => return Err(refused("an array entry with no key".to_owned())),
                };
                let element = array
                    .value_at(slot)
                    .ok_or_else(|| refused("an array entry with no value".to_owned()))?;
                entries.push((key, read_sources(ctx, element, item, refused)?));
                from = slot + 1;
            }
            Ok(Crossed::Array(entries))
        }
        NovisType::Shape(_) | NovisType::Union { .. } => {
            let fields = value
                .shape_fields()
                .ok_or_else(|| refused("a shape that is not an object".to_owned()))?;
            let mut entries = Vec::with_capacity(fields.len());
            for (name, field) in fields {
                let field_ty = field_type(ty, &name);
                let crossed_field = match field_ty {
                    Some(field_ty) => read_sources(ctx, field, field_ty, refused)?,
                    None => crossed(field, refused)?,
                };
                entries.push((Key::String(name), crossed_field));
            }
            Ok(Crossed::Array(entries))
        }
        _ => crossed(value, refused),
    }
}

/// The type of the field `name` in the shape `ty`, or in the first case of the union `ty` that
/// has a field of that name.
fn field_type<'a>(ty: &'a NovisType, name: &str) -> Option<&'a NovisType> {
    let find = |fields: &'a [Field]| {
        fields
            .iter()
            .find(|(field, _, _)| field == name)
            .map(|(_, _, ty)| ty)
    };
    match ty {
        NovisType::Shape(fields) => find(fields),
        NovisType::Union { cases, .. } => cases.iter().find_map(|(_, fields)| find(fields)),
        _ => None,
    }
}

/// The message of `fault`, for a guest that is told why a read of its source failed.
fn fault_text(fault: Fault) -> String {
    match fault {
        Fault::Thrown(_, message) => message.into_owned(),
        other => format!("{other:?}"),
    }
}

/// What asks the request's memory limit for a copy that crosses.
const CROSSING: &str = "a value that crosses into an extension";

/// An empty list with room for `count` entries that cross, asked of the request's memory limit.
fn room_for(count: usize) -> Result<Vec<(Key, Crossed)>, Fault> {
    nvs_runtime::affordable(count.checked_mul(size_of::<(Key, Crossed)>()), CROSSING)?;
    Ok(Vec::with_capacity(count))
}

/// The most bytes the lists of `value` take in the form a guest is given, beside `value` itself.
/// An entry with a key is a pair of two values in a list of its own, so it is three values. The
/// texts move and take nothing.
fn lowered(value: &Crossed) -> usize {
    let Crossed::Array(entries) = value else {
        return 0;
    };
    let own = entries
        .len()
        .saturating_mul(3 * size_of::<wasmtime::component::Val>());
    entries
        .iter()
        .fold(own, |sum, (_, entry)| sum.saturating_add(lowered(entry)))
}

/// `value` as it crosses into a guest, with each copy asked of the request's memory limit before
/// it is made. One text in many entries is one copy per entry. A value that does not cross is the
/// fault `refused` makes of the reason.
///
/// An object's fields are small copies its class makes, so the limit is asked after each object.
fn crossed(value: Value, refused: &dyn Fn(String) -> Fault) -> Result<Crossed, Fault> {
    Ok(match value.tag() {
        Some(Tag::Null) => Crossed::Null,
        Some(Tag::Bool) => Crossed::Bool(value.as_bool().unwrap_or_default()),
        Some(Tag::Int) => Crossed::Int(value.as_int().unwrap_or_default()),
        Some(Tag::Uint) => Crossed::Uint(value.as_uint().unwrap_or_default()),
        Some(Tag::Float) => Crossed::Float(value.as_float().unwrap_or_default()),
        Some(Tag::Str) => {
            let text = value.as_text().unwrap_or_default();
            nvs_runtime::affordable(Some(text.len()), CROSSING)?;
            Crossed::String(text.to_owned())
        }
        Some(Tag::Bytes) => {
            let bytes = value.as_bytes().unwrap_or_default();
            nvs_runtime::affordable(Some(bytes.len()), CROSSING)?;
            Crossed::Bytes(bytes.to_vec())
        }
        Some(Tag::Array) => {
            let array = value
                .as_array()
                .ok_or_else(|| refused("an array with no array in it".to_owned()))?;
            let mut entries = room_for(array.count())?;
            let mut from = 0;
            while let Some(slot) = array.next_slot(from) {
                let key = match array.slot_key(slot) {
                    Some(SlotKey::Index(index)) => Key::Int(index),
                    Some(SlotKey::Str(key)) => key_of(key.as_bytes(), refused)?,
                    None => return Err(refused("an array entry with no key".to_owned())),
                };
                let element = array
                    .value_at(slot)
                    .ok_or_else(|| refused("an array entry with no value".to_owned()))?;
                entries.push((key, crossed(element, refused)?));
                from = slot + 1;
            }
            Crossed::Array(entries)
        }
        Some(Tag::Object) if let Some((class, id)) = nvs_stdlib::ext_record::resource_of(value) => {
            Crossed::Resource {
                name: class.rsplit('\\').next().unwrap_or_default().to_owned(),
                id,
            }
        }
        Some(Tag::Object) => {
            let copy = match (value.shape_fields(), nvs_stdlib::ext_record::parts(value)) {
                (Some(fields), _) => Crossed::Array(
                    fields
                        .into_iter()
                        .map(|(name, field)| Ok((Key::String(name), crossed(field, refused)?)))
                        .collect::<Result<_, Fault>>()?,
                ),
                (None, Some(read)) => {
                    let (class, parts) = read.map_err(refused)?;
                    let fields = core_record(class)
                        .map_err(refused)?
                        .fields
                        .iter()
                        .zip(parts)
                        .map(|((name, _), part)| ((*name).to_owned(), crossed_part(part)))
                        .collect();
                    Crossed::Core {
                        class: class.to_owned(),
                        fields,
                    }
                }
                (None, None) => Crossed::Object(value.class_name().unwrap_or_default()),
            };
            nvs_runtime::affordable(Some(0), CROSSING)?;
            copy
        }
        // A class value is an address that is valid only inside this compiled
        // unit, so the guest gets nothing it could read (`rule:types/class-reference`).
        Some(Tag::Class) => {
            return Err(refused(
                "a class does not cross into an extension. Convert it with `as string`".to_owned(),
            ));
        }
        Some(tag) => {
            return Err(refused(format!(
                "a `{}` does not cross into an extension",
                tag.describe()
            )));
        }
        None => {
            return Err(refused(
                "a value with no type does not cross into an extension".to_owned(),
            ));
        }
    })
}

/// A hashed array's key: an `int` where the runtime would have stored the text as one. The copy
/// of a text is asked of the request's memory limit.
fn key_of(bytes: &[u8], refused: &dyn Fn(String) -> Fault) -> Result<Key, Fault> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| refused("an array key that is not text".to_owned()))?;
    Ok(match text.parse::<i64>() {
        Ok(number) if number.to_string() == text => Key::Int(number),
        _ => {
            nvs_runtime::affordable(Some(text.len()), CROSSING)?;
            Key::String(text.to_owned())
        }
    })
}

/// `value`, returned by a guest where `manifest` declares `ty`, as a runtime value the caller
/// owns. A shape is an instance of the class the compiled unit declared for it, which `ctx` finds
/// by its label; every other array is an array. A resource is an instance of its class in the
/// namespace of `manifest`'s class (`nvs_stdlib::ext_record::resource`).
fn runtime(
    ctx: &Ctx,
    manifest: &Manifest,
    ty: &NovisType,
    value: Crossed,
) -> Result<Value, String> {
    Ok(match value {
        Crossed::Null => Value::null(),
        Crossed::Bool(flag) => Value::bool(flag),
        Crossed::Int(number) => Value::int(number),
        Crossed::Uint(number) => Value::uint(number),
        Crossed::Float(number) => Value::float(number),
        Crossed::String(text) => Value::text(&text),
        Crossed::Bytes(octets) => Value::bytes(NvsStr::new(&octets)),
        Crossed::Array(entries) => match ty {
            NovisType::Optional(inner) => {
                return runtime(ctx, manifest, inner, Crossed::Array(entries));
            }
            NovisType::Shape(fields) => return shape(ctx, manifest, fields, entries),
            NovisType::Union { name, cases } => {
                let (_, fields) = cases
                    .iter()
                    .find(|(_, fields)| fits(fields, &entries))
                    .ok_or_else(|| format!("the guest returned no case of `{name}`"))?;
                return shape(ctx, manifest, fields, entries);
            }
            _ => {
                let element = match ty {
                    NovisType::List(element) | NovisType::Keyed(_, element) => element,
                    _ => &NovisType::Mixed,
                };
                let mut array = NvsArray::new();
                for (key, entry) in entries {
                    let entry = runtime(ctx, manifest, element, entry)?;
                    match key {
                        Key::Int(index) => array.set_index(index, entry),
                        Key::String(key) => array.set(NvsStr::new(key.as_bytes()), entry),
                    }
                }
                Value::array(array)
            }
        },
        // A manifest's enum is `int`-backed (`nvs_types::ext_lib`), so a case is written under
        // `Tag::EnumInt`: in a list, a map or a shape the tag is all a reader has
        // (`rule:enums/representation`).
        Crossed::Case(name) => Value::enum_int(nvs_ext::convert::case_number(ty, &name)?),
        Crossed::Core { class, mut fields } => {
            let record = core_record(&class)?;
            let parts = record
                .fields
                .iter()
                .map(|(name, _)| {
                    let at = fields
                        .iter()
                        .position(|(field, _)| field == name)
                        .ok_or_else(|| format!("a `{class}` with no `{name}`"))?;
                    part(fields.swap_remove(at).1)
                })
                .collect::<Result<_, _>>()?;
            return nvs_stdlib::ext_record::built(&class, parts);
        }
        Crossed::Object(class) => return Err(format!("a `{class}` object does not cross back")),
        Crossed::Lent { .. } => return Err("a lent source does not cross back".to_owned()),
        Crossed::Resource { name, id } => {
            return nvs_stdlib::ext_record::resource(
                &nvs_types::ext_lib::declared_name(manifest, &name).to_string(),
                id,
            );
        }
    })
}

/// The record the `Core` value class `class` crosses as.
fn core_record(class: &str) -> Result<&'static CoreRecord, String> {
    CORE_CLASSES
        .iter()
        .find(|record| record.class == class)
        .ok_or_else(|| format!("a `{class}` does not cross"))
}

/// One field of a `Core` value class's record, as it crosses into a guest.
fn crossed_part(part: Part) -> Crossed {
    match part {
        Part::Bool(flag) => Crossed::Bool(flag),
        Part::Int(number) => Crossed::Int(number),
        Part::Uint(number) => Crossed::Uint(number),
        Part::String(text) => Crossed::String(text),
        Part::Bytes(octets) => Crossed::Bytes(octets),
    }
}

/// One field of a `Core` value class's record, as a guest returned it.
fn part(value: Crossed) -> Result<Part, String> {
    Ok(match value {
        Crossed::Bool(flag) => Part::Bool(flag),
        Crossed::Int(number) => Part::Int(number),
        Crossed::Uint(number) => Part::Uint(number),
        Crossed::String(text) => Part::String(text),
        Crossed::Bytes(octets) => Part::Bytes(octets),
        _ => return Err("a record field of no record type".to_owned()),
    })
}

/// The anonymous object of the shape `fields` whose fields a guest returned as `entries`.
fn shape(
    ctx: &Ctx,
    manifest: &Manifest,
    fields: &[Field],
    entries: Vec<(Key, Crossed)>,
) -> Result<Value, String> {
    let mut names: Vec<String> = fields.iter().map(|(name, ..)| name.clone()).collect();
    names.sort_unstable();
    let label = nvs_types::derive::shape_class_label(&names);
    let mut written = Vec::with_capacity(entries.len());
    for (key, entry) in entries {
        let declared = match &key {
            Key::String(name) => fields.iter().find(|(field, ..)| field == name),
            Key::Int(_) => None,
        };
        let converted = match declared {
            Some((_, _, ty)) => runtime(ctx, manifest, ty, entry),
            None => Err(format!("the shape `{label}` has no field {key:?}")),
        };
        match (key, converted) {
            (Key::String(name), Ok(value)) => written.push((name, value)),
            (_, Err(reason)) => {
                // A label that names no class releases what was already converted.
                let _ = ctx.new_shape("", written);
                return Err(reason);
            }
            (Key::Int(_), Ok(_)) => unreachable!("an `int` key names no field"),
        }
    }
    ctx.new_shape(&label, written)
        .ok_or_else(|| format!("the program declares no class for the shape `{label}`"))
}

/// The artifact cache, holding compiled components.
struct Modules {
    cache: Cache,
}

impl Modules {
    /// The cache `config`'s `[opcache]` places, keyed by the build alone. A refused
    /// `file_cache_dir` is no cache here, and the program path is the one that reports it.
    fn placed(config: &Config) -> Option<Self> {
        let mut cache = crate::cache::placed(config).ok().flatten()?;
        cache.rekey(env_hash(
            &Config::default(),
            &nvs_config::grants::Grants::default(),
        ));
        Some(Self { cache })
    }

    /// The artifact key `key` is stored under.
    fn key(&self, key: &CacheKey) -> Digest {
        let content = content_hash(format!("{}{}", key.pin, key.environment).as_bytes());
        artifact_key(content, self.cache.env())
    }
}

#[expect(
    unsafe_code,
    reason = "the loader runs the bytes a cache lends as machine code"
)]
// SAFETY: `Cache::load` lends an entry only after its checksum over the whole payload matched, from
// a folder whose owner and access were checked, and the buffer it lends is private to this process.
// The artifact key is a digest over both halves of `key`, so an entry stored under another key is
// never read.
unsafe impl ModuleCache for Modules {
    fn get(&self, key: &CacheKey) -> Option<Lent> {
        Some(Box::new(self.cache.load(self.key(key))?))
    }

    /// One module's compile writes one file, so the roll for eviction follows it.
    fn put(&self, key: &CacheKey, bytes: &[u8]) {
        drop(self.cache.store(self.key(key), bytes));
        self.cache.roll();
    }
}

/// The loader's entry for the written `[[extension]]` block `index`, its path resolved against
/// the file that wrote it. `nvs_config::extension::validate` has already refused one with no
/// `path`, no pin or a `memory` that is not a size.
pub(crate) fn entry(
    index: usize,
    written: &Extension,
    origins: &BTreeMap<String, Origin>,
) -> Entry {
    let memory = written.memory.as_ref().and_then(|memory| {
        match Quantity::parse("extension.memory", Unit::Bytes, memory) {
            Ok(Quantity::Bytes(bytes)) => Some(bytes),
            _ => None,
        }
    });
    Entry {
        path: nvs_config::extension::file(
            index,
            written.path.as_deref().unwrap_or_default(),
            origins,
        ),
        sha256: written.sha256.clone().unwrap_or_default(),
        memory,
        grants: nvs_config::extension::grants(index, &written.grants, origins),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use nvs_runtime::OwnedValue;

    use super::*;

    /// The key of a component pinned `pin`, compiled by `environment`.
    fn key(pin: &str, environment: &str) -> CacheKey {
        CacheKey {
            pin: pin.to_owned(),
            environment: environment.to_owned(),
        }
    }

    /// A compiled component is one artifact under the build's environment, read back under its
    /// pin and wasmtime's environment together. A checksum that does not match is a miss, and the
    /// entry is deleted.
    #[test]
    fn a_compiled_component_is_an_artifact_keyed_by_its_pin_and_the_engine() {
        let dir = nvs_repo::scratch_private("ext-modules");
        let cache = Cache::new(
            dir.path(),
            env_hash(&Config::default(), &nvs_config::grants::Grants::default()),
        )
        .expect("a scratch directory of this test's own");
        let modules = Modules { cache };
        let pin = "a".repeat(64);
        modules.put(&key(&pin, "engine"), b"compiled");

        let read = |pin: &str, environment: &str| {
            modules
                .get(&key(pin, environment))
                .map(|lent| (*lent).as_ref().to_vec())
        };
        assert_eq!(
            read(&pin, "engine").as_deref(),
            Some(b"compiled".as_slice())
        );
        assert_eq!(read(&pin, "another engine"), None);
        assert_eq!(read(&"b".repeat(64), "engine"), None);

        let path = modules.cache.path(modules.key(&key(&pin, "engine")));
        let mut bytes = fs::read(&path).expect("the entry is on disk");
        *bytes.last_mut().expect("a payload") ^= 1;
        fs::write(&path, bytes).expect("the entry is writable");
        assert!(modules.get(&key(&pin, "engine")).is_none());
        assert!(!path.exists(), "a corrupt entry is deleted");
    }

    /// The WASI layer checks a path and then gives it to one of these calls. A folder that became a
    /// link in between is followed by none of them, and nothing behind it is read or changed.
    #[test]
    fn no_file_call_of_a_guest_follows_a_link_planted_after_its_check() {
        let dir = nvs_repo::scratch("ext-guest-links");
        let base = nvs_config::trust::canonical(dir.path()).expect("the scratch folder");
        let (granted, outside) = (base.join("granted"), base.join("outside"));
        fs::create_dir(&granted).expect("a folder");
        fs::create_dir_all(outside.join("empty")).expect("a folder");
        fs::write(outside.join("secret.txt"), b"secret").expect("a file");
        fs::write(granted.join("own.txt"), b"own").expect("a file");
        let swapped = granted.join("docs");
        nvs_repo::link_dir(&outside, &swapped);

        let ctx = Ctx::buffered();
        let spent = Spent::of(&ctx);
        let secret = swapped.join("secret.txt");
        let read = FileOpen {
            read: true,
            ..FileOpen::default()
        };
        let create = FileOpen {
            write: true,
            create: true,
            truncate: true,
            ..FileOpen::default()
        };
        let calls = [
            ("read", spent.open_file(&secret, read).map(drop)),
            ("empty", spent.open_file(&secret, create).map(drop)),
            (
                "create",
                spent.open_file(&swapped.join("new"), create).map(drop),
            ),
            ("create_dir", spent.create_dir(&swapped.join("made"))),
            (
                "rename in",
                spent.rename(&granted.join("own.txt"), &swapped.join("own.txt")),
            ),
            ("rename out", spent.rename(&secret, &granted.join("taken"))),
            ("remove_file", spent.remove_file(&secret)),
            ("remove_dir", spent.remove_dir(&swapped.join("empty"))),
            ("metadata", spent.metadata(&secret, true).map(drop)),
            ("entry", spent.metadata(&secret, false).map(drop)),
            ("read_dir", spent.read_dir(&swapped).map(drop)),
        ];
        nvs_repo::unlink_dir(&swapped);

        for (call, answer) in calls {
            let refused = answer.expect_err(call).to_string();
            assert!(refused.contains("replaced by a link"), "{call}: {refused}");
        }
        let mut left: Vec<_> = fs::read_dir(&outside)
            .expect("the folder outside")
            .map(|entry| entry.expect("an entry").file_name())
            .collect();
        left.sort();
        assert_eq!(left, ["empty", "secret.txt"]);
        assert_eq!(
            fs::read(outside.join("secret.txt")).expect("the file outside"),
            b"secret"
        );
        assert!(granted.join("own.txt").exists());
    }

    /// A preopen that covers the compile cache does not reach it: no call reads, writes, lists,
    /// moves or removes anything in it, and none moves the folder above it.
    // covers: tools:config/extension-grants-what-a-component-may-reach
    #[test]
    fn no_file_call_of_a_guest_reaches_the_compile_cache() {
        let dir = nvs_repo::scratch("ext-guest-cache");
        let base = nvs_config::trust::canonical(dir.path()).expect("the scratch folder");
        let above = base.join("state");
        let cache = above.join("compiled");
        fs::create_dir_all(cache.join("empty")).expect("a folder");
        let entry = cache.join("entry");
        fs::write(&entry, b"code").expect("a file");
        let own = above.join("own.txt");
        fs::write(&own, b"own").expect("a file");
        nvs_runtime::capability::reserve_compile_cache(&cache);

        let ctx = Ctx::buffered();
        let spent = Spent::of(&ctx);
        let read = FileOpen {
            read: true,
            ..FileOpen::default()
        };
        let create = FileOpen {
            write: true,
            create: true,
            truncate: true,
            ..FileOpen::default()
        };
        let calls = [
            ("read", spent.open_file(&entry, read).map(drop)),
            ("empty", spent.open_file(&entry, create).map(drop)),
            (
                "create",
                spent.open_file(&cache.join("new"), create).map(drop),
            ),
            ("create_dir", spent.create_dir(&cache.join("made"))),
            ("rename in", spent.rename(&own, &cache.join("own.txt"))),
            ("rename out", spent.rename(&entry, &above.join("taken"))),
            ("rename it", spent.rename(&cache, &above.join("away"))),
            ("rename above", spent.rename(&above, &base.join("away"))),
            ("remove_file", spent.remove_file(&entry)),
            ("remove_dir", spent.remove_dir(&cache.join("empty"))),
            ("metadata", spent.metadata(&entry, true).map(drop)),
            ("entry", spent.metadata(&entry, false).map(drop)),
            ("read_dir", spent.read_dir(&cache).map(drop)),
        ];
        for (call, answer) in calls {
            let refused = answer.expect_err(call);
            assert_eq!(
                refused.kind(),
                io::ErrorKind::PermissionDenied,
                "{call}: {refused}"
            );
        }
        let listed: Vec<_> = spent
            .read_dir(&above)
            .expect("the folder above is listed")
            .into_iter()
            .map(|entry| entry.name)
            .collect();
        assert_eq!(listed, ["own.txt"]);
        assert_eq!(fs::read(&entry).expect("the entry is there"), b"code");
        spent
            .rename(&own, &above.join("mine.txt"))
            .expect("a file beside the cache moves");
    }

    /// The files that a guest opens count in the same share as the program's own, so a request
    /// that opens both stops at one number, and a closed one gives its place back.
    // covers: tools:config/extension-grants-what-a-component-may-reach
    #[test]
    fn the_files_of_a_guest_count_in_the_share_of_its_request() {
        const ONE_TOO_MANY: usize = 4096;

        let dir = nvs_repo::scratch("ext-guest-share");
        let path = dir.path().join("a.txt");
        fs::write(&path, b"a").expect("a file");
        let mut ctx = Ctx::buffered();
        ctx.set_config(Arc::new(nvs_config::Snapshot::default()));
        ctx.set_run_kind(nvs_runtime::RunKind::Job);
        let spent = Spent::of(&ctx);

        let own = ctx.hold_open_file(File::open(&path).expect("the file opens"));
        let mut slots = Vec::new();
        while let Some(slot) = spent.claim_file() {
            slots.push(slot);
            assert!(slots.len() < ONE_TOO_MANY, "the share stops the guest");
        }
        ctx.room_for_handle("a member")
            .expect_err("the program has no place left either");

        ctx.close_open_file(own).expect("the file was open");
        let last = spent.claim_file().expect("a closed file gives its place");
        assert!(spent.claim_file().is_none(), "and one place only");
        drop(last);
        drop(slots);
        ctx.room_for_handle("a member")
            .expect("the places of the guest are back");
    }

    /// A request's budget takes its context's fixed clock, seed, log and snapshot: a guest's
    /// draws continue the seeded sequence and advance it in the context, its wall clock is the
    /// fixed one, its log line is a record of the request with the extension as its channel, and
    /// a setting is read from the snapshot's `[ext.<name>]` block.
    #[test]
    fn a_request_budget_is_its_contexts_clock_seed_log_and_settings() {
        let mut ctx = Ctx::buffered();
        ctx.set_diagnostic_sink(nvs_runtime::OutputSink::Buffer(Vec::new()));
        ctx.set_config(Arc::new(nvs_config::Snapshot {
            table: toml::from_str("[ext.geo]\nzoom = 3\n").expect("a table"),
            ..nvs_config::Snapshot::default()
        }));
        ctx.set_fixed_clock(1_500_000_000);
        ctx.set_random_state(7);
        let spent = Spent::of(&ctx);

        spent.enter(&ctx);
        let mut drawn = [0; 12];
        spent.random(&mut drawn);
        spent.log(Level::Info, "geo", "tile loaded");
        assert_eq!(spent.wall_clock(), Duration::from_millis(1500));
        assert_eq!(spent.setting("geo", "zoom"), Some(serde_json::json!(3)));
        assert_eq!(spent.setting("geo", "missing"), None);
        assert_eq!(spent.setting("shop", "zoom"), None);
        spent.leave(&mut ctx);

        let mut state = 7;
        let mut expected = [0; 12];
        nvs_stdlib::random::fill_seeded(&mut state, &mut expected);
        assert_eq!(drawn, expected);
        assert_eq!(ctx.random_state(), Some(state));
        assert_eq!(
            ctx.take_buffered_output().unwrap_or_default(),
            b"",
            "a guest's log line with no `[log] target` stays out of the program's output"
        );
        let output = String::from_utf8(ctx.take_buffered_diagnostic().expect("a buffer"))
            .expect("a log line is text");
        assert!(output.contains("tile loaded"), "{output}");
        assert!(output.contains("geo"), "{output}");
    }

    /// An enum case a guest returns is written under `Tag::EnumInt` as a scalar, a list element
    /// and a keyed-map value, so a reader that checks the tag finds a case, and the first case is
    /// `0` (`rule:enums/representation`). A shape field is converted by the same arm.
    #[test]
    fn a_returned_enum_case_carries_the_enum_tag_in_every_position() {
        let ctx = Ctx::buffered();
        let manifest = Manifest::parse(
            br#"{"manifest": 1, "world": "1.0.0", "class": "Shop\\Plural", "interface": "shop:plural/api"}"#,
        )
        .expect("a manifest");
        let category = NovisType::Enum {
            name: "Category".to_owned(),
            cases: vec!["Zero".to_owned(), "One".to_owned()],
        };
        let case = |name: &str| Crossed::Case(name.to_owned());

        let scalar = runtime(&ctx, &manifest, &category, case("Zero")).expect("a case");
        assert_eq!(scalar.exact_tag(), Some(Tag::EnumInt));
        assert_eq!(scalar.as_int(), Some(0));

        let list = NovisType::List(Box::new(category.clone()));
        let entries = vec![(Key::Int(0), case("Zero")), (Key::Int(1), case("One"))];
        let list = runtime(&ctx, &manifest, &list, Crossed::Array(entries)).expect("a list");
        let list = list.as_array().expect("an array");
        let element = list.get_index(1).expect("an element");
        assert_eq!(element.exact_tag(), Some(Tag::EnumInt));
        assert_eq!(element.as_int(), Some(1));

        let keyed = NovisType::Keyed(Box::new(NovisType::String), Box::new(category));
        let entries = vec![(Key::String("first".to_owned()), case("Zero"))];
        let keyed = runtime(&ctx, &manifest, &keyed, Crossed::Array(entries)).expect("a map");
        let keyed = keyed.as_array().expect("an array");
        let value = keyed.get(b"first").expect("a value");
        assert_eq!(value.exact_tag(), Some(Tag::EnumInt));
        assert_eq!(value.as_int(), Some(0));
    }

    /// A guest's outbound request waits until the call polls it, and is then sent under the
    /// calling context's grants: a context with no `net.connect` grant gets no response.
    #[test]
    fn a_guest_request_is_sent_at_the_next_poll_under_the_contexts_grants() {
        let mut ctx = Ctx::buffered();
        let spent = Spent::of(&ctx);
        let outbound = spent.send(Outgoing {
            method: "GET".to_owned(),
            url: "http://example.com/".to_owned(),
            headers: Vec::new(),
            body: None,
            connect: vec!["example.com".to_owned()],
        });

        assert!(spent.sends(&mut ctx));
        assert!(!spent.sends(&mut ctx));
        let answer = drive(outbound, || false).expect("the drive is not cancelled");
        assert!(
            matches!(&answer, Err(Unsent::Refused(message)) if message.contains("example.com")),
            "{answer:?}"
        );
    }

    /// A guest's CPU time is the request's, counted from the request's start: a request whose
    /// time was spent before its first call into an extension gives its guest none. The flag is
    /// the one the watchdog raises when the request passes its `[limits] cpu_time`.
    #[test]
    fn a_guest_spends_the_requests_own_cpu_deadline() {
        let mut ctx = Ctx::buffered();
        ctx.set_cpu_limit(1_000_000);
        let fresh = Spent::of(&ctx);
        assert!(!fresh.cpu_spent());

        ctx.safepoint_view().request(SafepointFlags::CPU_LIMIT);
        assert!(
            fresh.cpu_spent(),
            "a budget made earlier reads the same deadline"
        );
        let late = Spent::of(&ctx);
        assert!(
            late.cpu_spent(),
            "a first call after the deadline has no time left"
        );
    }

    /// A guest that logs without end holds its lines on the request until the call returns, so
    /// the lines are the request's memory. Once they pass the ceiling the budget reports it, which
    /// is what the next epoch tick ends the call on, and a send asked after that is not sent.
    #[test]
    fn a_guest_that_logs_without_end_is_stopped_at_the_memory_ceiling() {
        const MOST: usize = 64;
        let mut ctx = Ctx::buffered();
        ctx.set_memory_limit(16 << 20);
        let spent = Spent::of(&ctx);
        assert!(!spent.memory_spent());

        let line = "x".repeat(1 << 20);
        let mut logged = 0;
        while !spent.memory_spent() && logged < MOST {
            spent.log(Level::Debug, "Shop\\Loop", &line);
            logged += 1;
        }
        assert!(spent.memory_spent(), "{logged} lines of 1 MiB were held");
        assert!(logged < MOST, "{logged}");

        let outbound = spent.send(Outgoing {
            method: "GET".to_owned(),
            url: "http://example.com/".to_owned(),
            headers: Vec::new(),
            body: None,
            connect: vec!["example.com".to_owned()],
        });
        assert!(spent.sends(&mut ctx));
        let answer = drive(outbound, || false).expect("the drive is not cancelled");
        assert!(
            matches!(&answer, Err(Unsent::Refused(message)) if message == OVER),
            "{answer:?}"
        );
        drop(spent);
        ctx.clear_memory_ceiling();
    }

    /// The bytes of the string `RETURNS_BIG` returns.
    const BIG: usize = 4 << 20;

    /// The pages of `RETURNS_BIG`'s memory: one for the pointer and the length, and the string.
    const BIG_PAGES: usize = 1 + BIG / 65536;

    /// A component whose one method returns a string of `BIG` zero bytes from its own memory.
    const RETURNS_BIG: &str = r#"(component
  (core module $m
    (memory (export "memory") 65)
    (func (export "big") (result i32)
      (i32.store (i32.const 0) (i32.const 65536))
      (i32.store (i32.const 4) (i32.const 4194304))
      (i32.const 0)))
  (core instance $i (instantiate $m))
  (func $big (result string) (canon lift (core func $i "big") (memory (core memory $i "memory"))))
  (instance $api (export "big" (func $big)))
  (export "shop:big/api" (instance $api)))"#;

    /// A call's result is counted once, by the request's allocator. The request's peak over the
    /// call is the guest's memory and the result, and no second copy of the result's size.
    #[test]
    fn a_crossing_value_is_charged_to_its_request_once() {
        let host = Host::new(2, |_| Ok(())).expect("the host starts");
        let bytes = wat::parse_str(RETURNS_BIG).expect("the test component compiles");
        let manifest = r#"{"manifest": 1, "world": "1.0.0", "class": "Shop\\Big", "interface": "shop:big/api", "methods": [{"name": "big", "params": [], "returns": "string"}]}"#;
        let extension = Loaded {
            path: "big.nvsx".into(),
            sha256: String::new(),
            memory: None,
            grants: nvs_config::extension::Granted::default(),
            prepared: nvs_ext::call::Prepared::default(),
            wide_text: false,
            component: wasmtime::component::Component::new(host.engine(), &bytes)
                .expect("the component compiles"),
            manifest: Manifest::parse(manifest.as_bytes()).expect("the manifest reads"),
            source: nvs_ext::source::Source {
                source: nvs_ext::source::FORMAT,
                files: Vec::new(),
            },
        };

        let mut ctx = Ctx::buffered();
        ctx.set_memory_limit(256 << 20);
        let request = host.request(Arc::new(Spent::of(&ctx)));
        let start = ctx.memory_used();
        let out = drive(request.call(&extension, "big", &[]), || false)
            .expect("the drive is not cancelled")
            .expect("the call returns");
        let held = ctx.memory_used() - start;
        let peak = ctx.memory_peak() - start;
        assert!(
            matches!(out.as_slice(), [wasmtime::component::Val::String(s)] if s.len() == BIG),
            "the call returned the string"
        );
        let guest = BIG_PAGES * 65536;
        assert!(held >= guest + BIG, "{held} bytes are held after the call");
        assert!(
            peak < guest + BIG + BIG / 2,
            "the request peaked at {peak} bytes for {guest} of guest memory and {BIG} of result"
        );
        drop(out);
        drop(request);
        ctx.clear_memory_ceiling();
    }

    /// A pool has a place for each request `max_in_flight` admits, for each built-in class, up to
    /// `MOST_PLACES`. The default configuration passes the cap, and every capped place keeps the
    /// full reservation. A pool past the full reservation's share gets a smaller one, and stays
    /// within half of the address space.
    #[test]
    fn the_pool_has_a_place_for_every_request_in_flight_times_every_class_up_to_the_cap() {
        let classes = with_built_in(Vec::new()).len();
        assert!(classes > 0, "the build carries built-in components");
        let few = Config {
            server: Some(nvs_config::tree::Server {
                max_in_flight: Some(8),
                ..nvs_config::tree::Server::default()
            }),
            ..Config::default()
        };
        assert_eq!(u64::from(pool_size(&few)), 8 * classes as u64);
        let most = nvs_ext::call::MOST_PLACES;
        assert!(nvs_config::defaults::SERVER_MAX_IN_FLIGHT * classes as u64 > u64::from(most));
        assert_eq!(pool_size(&Config::default()), most);
        assert_eq!(
            nvs_ext::call::reservation(most),
            nvs_ext::call::FULL_RESERVATION,
            "a capped pool keeps the full reservation"
        );
        let slots = 40_000;
        let reserved = nvs_ext::call::reservation(slots);
        assert!(reserved < nvs_ext::call::FULL_RESERVATION, "{reserved}");
        assert!(
            u64::from(slots) * (reserved + nvs_ext::call::GUARD) <= nvs_ext::call::POOL_SPACE,
            "{slots} places of {reserved} bytes"
        );
        assert_eq!(
            nvs_ext::call::reservation(64),
            nvs_ext::call::FULL_RESERVATION,
            "a small pool keeps the full reservation"
        );
    }

    /// A guest's growth is charged to the memory count the runtime keeps for the request, and
    /// given back to it. A growth past the request's `[limits] memory` charges nothing.
    #[test]
    fn a_guest_growth_is_charged_to_the_requests_memory_count() {
        const PAGE: i64 = 65536;
        let mut ctx = Ctx::buffered();
        ctx.set_memory_limit(64 << 20);
        let spent = Spent::of(&ctx);

        let before = ctx.memory_used();
        let left = spent
            .left()
            .expect("a request with a memory limit has a remainder");
        assert!(spent.charge(PAGE));
        assert_eq!(ctx.memory_used(), before + 65536);
        assert_eq!(spent.left(), Some(left - 65536));
        assert!(spent.charge(-PAGE));
        assert_eq!(ctx.memory_used(), before);

        let past = i64::try_from(left).expect("a remainder under 64 MiB") + PAGE;
        assert!(!spent.charge(past));
        assert_eq!(
            ctx.memory_used(),
            before,
            "a refused growth charges nothing"
        );
    }

    /// A guest past either of the request's limits runs the request's limit handler and ends the
    /// request with a resource-limit `FATAL`, which no `catch` sees.
    #[test]
    fn a_guest_past_the_requests_limit_ends_it_with_a_resource_limit_fatal() {
        for (limit, reached) in [
            (Limit::Cpu, nvs_runtime::Limit::CpuTime),
            (Limit::Memory, nvs_runtime::Limit::Memory),
        ] {
            let mut ctx = Ctx::buffered();
            let fault = past(&mut ctx, limit, "the extension ran out".to_owned());
            assert!(
                matches!(&fault, Fault::Fatal(message) if message == "the extension ran out"),
                "{fault:?}"
            );
            assert_eq!(ctx.limit_reached(), Some(reached));
        }
    }

    /// A component with one resource, `ticket`. `open(spins)` returns a ticket, and the ticket's
    /// destructor loops forever when `spins` is not `0`. `spin` loops forever.
    const TICKETS: &str = r#"(component
  (import "nvs:ext/types@1.0.0" (instance $types
    (type $e (variant (case "invalid" string) (case "parse" string) (case "runtime" string)))
    (export "error" (type (eq $e)))))
  (alias export $types "error" (type $error))
  (core module $memory
    (memory (export "memory") 1)
    (global $bump (mut i32) (i32.const 1024))
    (func (export "realloc") (param i32 i32 i32 i32) (result i32) (local $at i32)
      (local.set $at
        (i32.and
          (i32.add (global.get $bump) (i32.sub (local.get 2) (i32.const 1)))
          (i32.sub (i32.const 0) (local.get 2))))
      (global.set $bump (i32.add (local.get $at) (local.get 3)))
      (local.get $at)))
  (core instance $mi (instantiate $memory))
  (alias core export $mi "memory" (core memory $mem))
  (alias core export $mi "realloc" (core func $realloc))
  (core module $dtor
    (func (export "dtor") (param $rep i32)
      (if (local.get $rep) (then (loop $again (br $again))))))
  (core instance $di (instantiate $dtor))
  (alias core export $di "dtor" (core func $dtor-fn))
  (type $ticket-def (resource (rep i32) (dtor (core func $dtor-fn))))
  (export $ticket "ticket" (type $ticket-def))
  (core func $new (canon resource.new $ticket))
  (core module $m
    (import "host" "memory" (memory 1))
    (import "host" "new" (func $new (param i32) (result i32)))
    (func (export "open") (param $spins i64) (result i32)
      (i32.store8 (i32.const 16) (i32.const 0))
      (i32.store (i32.const 20) (call $new (i32.wrap_i64 (local.get $spins))))
      (i32.const 16))
    (func (export "spin") (result i32)
      (loop $again (br $again))
      (i32.const 16)))
  (core instance $i (instantiate $m
    (with "host" (instance
      (export "memory" (memory $mem))
      (export "new" (func $new))))))
  (func $open (param "spins" s64) (result (result (own $ticket) (error $error)))
    (canon lift (core func $i "open") (memory $mem) (realloc $realloc)))
  (func $spin (result (result s64 (error $error)))
    (canon lift (core func $i "spin") (memory $mem) (realloc $realloc)))
  (instance $api
    (export "ticket" (type $ticket))
    (export "open" (func $open))
    (export "spin" (func $spin)))
  (export "shop:tickets/api" (instance $api)))"#;

    /// The `TICKETS` component as an extension of `host`.
    fn tickets(host: &Host) -> Loaded {
        let manifest = r#"{"manifest": 1, "world": "1.0.0", "class": "Shop\\Tickets", "interface": "shop:tickets/api",
  "resources": [{"name": "Ticket"}],
  "methods": [
    {"name": "open", "params": [{"name": "spins", "type": "int"}], "returns": "Ticket"},
    {"name": "spin", "params": [], "returns": "int"}]}"#;
        component(host, TICKETS, manifest)
    }

    /// The component `text` with `manifest`, as an extension of `host`.
    fn component(host: &Host, text: &str, manifest: &str) -> Loaded {
        let bytes = wat::parse_str(text).expect("the test component compiles");
        Loaded {
            path: "test.nvsx".into(),
            sha256: String::new(),
            memory: None,
            grants: nvs_config::extension::Granted::default(),
            prepared: nvs_ext::call::Prepared::default(),
            wide_text: nvs_ext::section::has_wide_text(&bytes),
            component: wasmtime::component::Component::new(host.engine(), &bytes)
                .expect("the component compiles"),
            manifest: Manifest::parse(manifest.as_bytes()).expect("the manifest reads"),
            source: nvs_ext::source::Source {
                source: nvs_ext::source::FORMAT,
                files: Vec::new(),
            },
        }
    }

    /// A ticket of `request`'s instance of `extension`, whose destructor loops forever when
    /// `spins` is not `0`.
    fn a_ticket(request: &Request, extension: &Loaded, spins: i64) {
        let ticket = drive(
            request.call_values(extension, "open", vec![Crossed::Int(spins)]),
            || false,
        )
        .expect("the drive is not cancelled")
        .expect("the guest opens a ticket");
        assert!(
            matches!(&ticket, Some(Crossed::Resource { name, .. }) if name == "Ticket"),
            "{ticket:?}"
        );
    }

    /// `rule:packaging/a-fresh-instance-per-request`: an outbound request made while the request
    /// ends is dropped unsent, so the guest gets the refusal. The request's resources are then
    /// dropped, and its instance place is free again. With no `wall_time`, the end drive's bound
    /// is `disconnect_grace`.
    #[test]
    fn a_destructor_that_sends_at_request_end_is_refused_and_the_request_ends() {
        let host = Host::new(2, |_| Ok(())).expect("the host starts");
        let extension = tickets(&host);
        let ctx = Ctx::buffered();
        let spent = Arc::new(Spent::of(&ctx));
        let now = Instant::now();
        assert_eq!(
            spent.end_by(now),
            now + nvs_config::app::DISCONNECT_GRACE,
            "a request with no `wall_time` ends its resources within `disconnect_grace`"
        );
        let request = host.request(Arc::clone(&spent) as Arc<dyn Budget>);
        a_ticket(&request, &extension, 0);
        assert_eq!(host.live_instances(), 1);

        let outbound = spent.send(Outgoing {
            method: "POST".to_owned(),
            url: "http://example.com/closed".to_owned(),
            headers: Vec::new(),
            body: None,
            connect: vec!["example.com".to_owned()],
        });
        let end = async {
            let answer = outbound.await;
            request.end().await.map(|()| answer)
        };
        let answer = ended(end, &spent, now + Duration::from_secs(600))
            .expect("the end drive ends before its bound")
            .expect("the ticket's destructor runs");
        assert!(
            matches!(&answer, Err(Unsent::Refused(_))),
            "an outbound request at request end was answered: {answer:?}"
        );
        assert_eq!(host.live_instances(), 0, "the instance place is free again");
    }

    /// `rule:errors/on-limit`: a destructor that never returns is dropped at the end drive's
    /// bound, with its instance. The bound here has passed, so the drive stops at its first wait.
    #[test]
    fn a_destructor_that_waits_at_request_end_is_dropped_at_its_bound() {
        let host = Host::new(2, |_| Ok(())).expect("the host starts");
        let extension = tickets(&host);
        let ctx = Ctx::buffered();
        let spent = Arc::new(Spent::of(&ctx));
        let request = host.request(Arc::clone(&spent) as Arc<dyn Budget>);
        a_ticket(&request, &extension, 1);
        assert_eq!(host.live_instances(), 1);

        let end = ended(request.end(), &spent, Instant::now());
        assert!(end.is_none(), "the end drive ran past its bound: {end:?}");
        assert_eq!(host.live_instances(), 0, "the instance place is free again");
    }

    /// Two requests that call one extension of the process each have an instance of their own, so
    /// a number one of them left in the guest is not in the other one.
    #[test]
    fn two_requests_never_share_the_globals_of_an_extension() {
        const COUNTER: &str = r#"(component
  (core module $m
    (global $n (mut i64) (i64.const 0))
    (func (export "bump") (result i64)
      (global.set $n (i64.add (global.get $n) (i64.const 1)))
      (global.get $n)))
  (core instance $i (instantiate $m))
  (func $bump (result s64) (canon lift (core func $i "bump")))
  (instance $api (export "bump" (func $bump)))
  (export "shop:counter/api" (instance $api)))"#;
        let manifest = r#"{"manifest": 1, "world": "1.0.0", "class": "Shop\\Counter",
  "interface": "shop:counter/api",
  "methods": [{"name": "bump", "params": [], "returns": "int"}]}"#;
        let process = super::host().expect("the process's host starts");
        let mut set = Set::default();
        set.insert(component(process, COUNTER, manifest))
            .expect("the set takes the extension");
        let served = Tested(Arc::new(set));
        let bump = |ctx: &mut Ctx| {
            nvs_runtime::extension::Extensions::call(&served, ctx, "Shop\\Counter", "bump", &[])
                .expect("the guest counts")
                .as_int()
        };
        let (mut first, mut second) = (Ctx::buffered(), Ctx::buffered());
        assert_eq!(bump(&mut first), Some(1));
        assert_eq!(bump(&mut first), Some(2), "one request keeps its instance");
        assert_eq!(bump(&mut second), Some(1), "the global of another request");
    }

    /// The most bytes `work` holds past its memory limit, over limits from 1 to 16 MiB. What it
    /// reads was made outside of them and counts against none.
    fn most_past_the_limit(work: impl Fn(&mut Ctx)) -> usize {
        let past = |limit: usize| {
            let mut ctx = Ctx::buffered();
            ctx.set_memory_limit(limit);
            work(&mut ctx);
            let past = ctx.memory_peak().saturating_sub(limit);
            ctx.clear_memory_ceiling();
            past
        };
        (1..=16).map(|step| past(step << 20)).max().unwrap_or(0)
    }

    /// `rule:packaging/a-guest-runs-under-the-requests-budget`: each line a guest logs waits in
    /// the budget until the call returns, so its copy asks the request's memory limit first.
    #[test]
    fn the_lines_a_guest_logs_stop_at_the_memory_limit() {
        let long = "a".repeat(1 << 20);
        for (message, count) in [(long.as_str(), 64), ("", 400_000)] {
            let past = most_past_the_limit(|ctx| {
                let spent = Spent::of(ctx);
                for _ in 0..count {
                    spent.log(super::Level::Debug, "Shop\\Lists", message);
                }
                assert!(spent.memory_spent(), "the next tick ends the guest's call");
            });
            assert!(past < 64 << 10, "{past} bytes past the memory limit");
        }
    }

    /// `rule:packaging/a-guest-runs-under-the-requests-budget`: every copy of an argument that
    /// crosses is asked of the request's memory limit before it is made. One long text in many
    /// entries is one text for the program and one copy per entry for the guest.
    #[test]
    fn an_argument_that_crosses_stops_at_the_memory_limit() {
        const LISTS: &str = r#"(component
  (core module $m
    (memory (export "memory") 1)
    (func (export "realloc") (param i32 i32 i32 i32) (result i32) (unreachable))
    (func (export "text") (param i32 i32) (result i64) (i64.const 0))
    (func (export "texts") (param i32 i32) (result i64) (i64.const 0))
    (func (export "numbers") (param i32 i32) (result i64) (i64.const 0))
    (func (export "pairs") (param i32 i32) (result i64) (i64.const 0)))
  (core instance $i (instantiate $m))
  (alias core export $i "realloc" (core func $realloc))
  (func $text (param "of" string) (result s64)
    (canon lift (core func $i "text") (memory (core memory $i "memory")) (realloc $realloc)))
  (func $texts (param "of" (list string)) (result s64)
    (canon lift (core func $i "texts") (memory (core memory $i "memory")) (realloc $realloc)))
  (func $numbers (param "of" (list s64)) (result s64)
    (canon lift (core func $i "numbers") (memory (core memory $i "memory")) (realloc $realloc)))
  (func $pairs (param "of" (list (tuple string s64))) (result s64)
    (canon lift (core func $i "pairs") (memory (core memory $i "memory")) (realloc $realloc)))
  (instance $api
    (export "text" (func $text))
    (export "texts" (func $texts))
    (export "numbers" (func $numbers))
    (export "pairs" (func $pairs)))
  (export "shop:lists/api" (instance $api)))"#;
        let manifest = r#"{"manifest": 1, "world": "1.0.0", "class": "Shop\\Lists",
  "interface": "shop:lists/api",
  "methods": [
    {"name": "text", "params": [{"name": "of", "type": "string"}], "returns": "int"},
    {"name": "texts", "params": [{"name": "of", "type": "array<string>"}], "returns": "int"},
    {"name": "numbers", "params": [{"name": "of", "type": "array<int>"}], "returns": "int"},
    {"name": "pairs", "params": [{"name": "of", "type": "array<string, int>"}], "returns": "int"}]}"#;
        let process = super::host().expect("the process's host starts");
        let mut set = Set::default();
        set.insert(component(process, LISTS, manifest))
            .expect("the set takes the extension");
        let served = Tested(Arc::new(set));

        // 1. The arguments: a long text, that text in many entries, many numbers, and many keys.
        let long = OwnedValue::text(&"a".repeat(4 << 20));
        let shared = |value: &OwnedValue| {
            let mut list = NvsArray::new();
            for _ in 0..64 {
                list.append(value.clone().into_raw());
            }
            OwnedValue::from(list)
        };
        let texts = shared(&OwnedValue::text(&"a".repeat(512 << 10)));
        let mut numbers = NvsArray::new();
        let mut pairs = NvsArray::new();
        for value in 0..200_000_i64 {
            numbers.append(Value::int(value));
            pairs.set(
                NvsStr::new(format!("k{value}").as_bytes()),
                Value::int(value),
            );
        }
        let (numbers, pairs) = (OwnedValue::from(numbers), OwnedValue::from(pairs));

        // 2. Each call of a guest.
        let mut most = Vec::new();
        for (method, argument) in [
            ("text", &long),
            ("texts", &texts),
            ("numbers", &numbers),
            ("pairs", &pairs),
        ] {
            let past = most_past_the_limit(|ctx| {
                let called = nvs_runtime::extension::Extensions::call(
                    &served,
                    ctx,
                    "Shop\\Lists",
                    method,
                    &[argument.get()],
                );
                assert!(called.is_err(), "the guest has no room for `{method}`");
            });
            most.push((method, past));
        }

        // 3. The sources of a built-in component, which cross as a copy.
        let octets = OwnedValue::bytes(NvsStr::new(&vec![7; 4 << 20]));
        let sources = shared(&OwnedValue::bytes(NvsStr::new(&vec![7; 512 << 10])));
        let refused = |reason: String| Fault::thrown_as(ThrownClass::Extension, reason);
        for (name, ty, argument) in [
            ("a source", NovisType::Source, &octets),
            (
                "many sources",
                NovisType::List(Box::new(NovisType::Source)),
                &sources,
            ),
        ] {
            let past = most_past_the_limit(|ctx| {
                drop(read_sources(ctx, argument.get(), &ty, &refused));
            });
            most.push((name, past));
        }
        assert!(
            most.iter().all(|(_, past)| *past < 1 << 20),
            "bytes past the limit: {most:?}"
        );
    }

    /// `rule:packaging/a-guest-runs-under-the-requests-budget`: a result is converted beside the
    /// value the guest returned, so each list of it is asked of the request's memory limit first.
    /// The message of a guest's error is moved and never copied.
    #[test]
    fn a_result_that_crosses_stops_at_the_memory_limit() {
        // 1. Four lists over the same zeros, and an error with a text of 4 MiB of them. The list
        //    `odd` is one entry past a power of two, where the host's list has the most free room.
        //    `wide` is a text in UTF-16 whose units are two bytes there and three in the host.
        const RESULTS: &str = r#"(component
  (core module $m
    (memory (export "memory") 66)
    (data (i32.const 0) "\00\01\00\00\00\00\02\00")
    (data (i32.const 32) "\01\00\00\00\00\00\00\00\02\00\00\00\00\01\00\00\00\00\40\00")
    (data (i32.const 64) "\00\01\00\00\00\00\01\00")
    (data (i32.const 96) "\00\01\00\00\01\00\01\00")
    (data (i32.const 128) "\00\01\00\00\00\00\10\00")
    (func (export "numbers") (result i32) (i32.const 0))
    (func (export "points") (result i32) (i32.const 64))
    (func (export "odd") (result i32) (i32.const 96))
    (func (export "wide") (result i32)
      (memory.fill (i32.const 256) (i32.const 10) (i32.const 0x200000))
      (i32.const 128))
    (func (export "fails") (result i32) (i32.const 32)))
  (core instance $i (instantiate $m))
  (alias core export $i "memory" (core memory $mem))
  (type $level' (enum "low" "high"))
  (export $level "level" (type $level'))
  (type $error' (variant (case "invalid" string) (case "parse" string) (case "runtime" string)))
  (export $error "error" (type $error'))
  (func $numbers (result (list s64)) (canon lift (core func $i "numbers") (memory $mem)))
  (func $levels (result (list $level)) (canon lift (core func $i "numbers") (memory $mem)))
  (type $point' (record (field "x" s64) (field "y" s64)))
  (export $point "point" (type $point'))
  (func $points (result (list $point)) (canon lift (core func $i "points") (memory $mem)))
  (func $odd (result (list s64)) (canon lift (core func $i "odd") (memory $mem)))
  (func $wide (result string)
    (canon lift (core func $i "wide") (memory $mem) string-encoding=utf16))
  (func $fails (result (result s64 (error $error)))
    (canon lift (core func $i "fails") (memory $mem)))
  (instance $api
    (export "numbers" (func $numbers))
    (export "levels" (func $levels))
    (export "points" (func $points))
    (export "odd" (func $odd))
    (export "wide" (func $wide))
    (export "fails" (func $fails)))
  (export "shop:results/api" (instance $api)))"#;
        let manifest = r#"{"manifest": 1, "world": "1.0.0", "class": "Shop\\Results",
  "interface": "shop:results/api", "enums": [{"name": "Level", "cases": ["Low", "High"]}],
  "methods": [
    {"name": "numbers", "returns": "array<int>"},
    {"name": "levels", "returns": "array<Level>"},
    {"name": "points", "returns": "array<{x: int, y: int}>"},
    {"name": "odd", "returns": "array<int>"},
    {"name": "wide", "returns": "string"},
    {"name": "fails", "returns": "int"}]}"#;
        let process = super::host().expect("the process's host starts");
        let mut set = Set::default();
        set.insert(component(process, RESULTS, manifest))
            .expect("the set takes the extension");
        let served = Tested(Arc::new(set));

        // 2. Each call of the guest, under each of the limits.
        let mut most = Vec::new();
        for method in ["numbers", "levels", "points", "odd", "wide", "fails"] {
            let past = most_past_the_limit(|ctx| {
                let called = nvs_runtime::extension::Extensions::call(
                    &served,
                    ctx,
                    "Shop\\Results",
                    method,
                    &[],
                );
                if let Ok(result) = called {
                    NvsArray::new().append(result);
                }
            });
            most.push((method, past));
        }
        assert!(
            most.iter().all(|(_, past)| *past < 256 << 10),
            "bytes past the limit: {most:?}"
        );
    }

    /// `rule:errors/on-limit`: a guest call that waits past the request's wall deadline is dropped
    /// with its instance, and the request ends with the wall-time `FATAL`, which no `catch` sees.
    #[test]
    fn a_guest_call_parked_past_the_wall_deadline_ends_with_the_wall_time_fatal() {
        use nvs_runtime::extension::Extensions as _;

        // A test's own host, which lives as long as the process, as `nvs serve`'s does.
        let host: &'static Host =
            Box::leak(Box::new(Host::new(2, |_| Ok(())).expect("the host starts")));
        let mut set = Set::default();
        set.insert(tickets(host))
            .expect("the set takes the extension");
        let calls = Calls {
            set: Arc::new(set),
            on: Some(host),
            requests: Mutex::new(Vec::new()),
        };

        let mut sched = nvs_host::Scheduler::new();
        let _installed =
            nvs_host::reactor::install(nvs_host::Reactor::new().expect("the OS refused a poll"));
        let ended = std::rc::Rc::new(std::cell::RefCell::new(None));
        let seen = std::rc::Rc::clone(&ended);
        sched.spawn(
            Ctx::buffered(),
            nvs_runtime::TaskRoot::Request,
            move |ctx| {
                // 1. The request's `wall_time` moves to one nanosecond, so its deadline has
                //    passed before the call.
                let table: toml::Table = "[limits]\nwall_time = \"1ns\"\n"
                    .parse()
                    .expect("the case writes valid TOML");
                ctx.set_config(Arc::new(nvs_config::Snapshot {
                    config: table
                        .clone()
                        .try_into()
                        .expect("the case writes a block this tree has"),
                    table,
                    ..nvs_config::Snapshot::default()
                }));
                let at = ctx
                    .safepoint_view()
                    .wall_deadline()
                    .expect("a request with a `wall_time` has a deadline");
                while Instant::now() < at {
                    std::hint::spin_loop();
                }

                // 2. The guest's `spin` never returns, so the call waits at its first epoch tick.
                let fault = calls.call(ctx, "Shop\\Tickets", "spin", &[]).err();
                let message = ctx.pending().map(|text| text.into_owned());
                drop(calls);
                *seen.borrow_mut() = Some((fault, message));
            },
        );

        nvs_host::run_until_idle(&mut sched).expect("the loop failed");
        let (fault, message) = ended
            .borrow_mut()
            .take()
            .expect("the request's task never ran to its end");
        assert!(
            matches!(fault, Some(Fault::Pending(nvs_runtime::FATAL))),
            "a guest call past the wall deadline ended in something a `catch` sees: {fault:?}"
        );
        let message = message.expect("a FATAL carries a message");
        assert!(message.starts_with(Ctx::WALL_TIME_EXCEEDED), "{message}");
        assert_eq!(host.live_instances(), 0, "the instance place is free again");
    }
}
