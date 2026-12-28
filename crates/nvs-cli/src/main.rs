//! The `nvs` binary.
//!
//! The subcommands:
//!
//! * `nvs ast` — dump what the parser produced, as Rust's `Debug` for a
//!   person or as `rule:ide/ast-json-schema-is-frozen`'s JSON for the AST
//!   panel that shells out to it. Resilient by default, since the file a panel
//!   is opened for is the one that does not compile; see [`ast`].
//! * `nvs check` — parse, resolve, type-check, report every diagnostic.
//!   `--autoload-map` prints the resolved `autoload` map in place of the
//!   success line, which is
//!   `rule:programs/autoload`'s last sentence; the shape is `nvs_hir::autoload`'s module doc.
//!   `--json` prints those same diagnostics as
//!   `rule:ide/check-json-is-the-diagnostic-record-as-a-document`'s document
//!   instead of rendering them for a terminal, for CI and for the agents that
//!   drive this compiler; see [`check`].
//! * `nvs run` — all of the above, then compile and execute. Its dump
//!   flags stop one stage earlier and print instead of running:
//!   `--dump-ir` after lowering, `--dump-asm` after code generation.
//! * `nvs test` — run a tree of `.nvst` conformance cases, or a program's
//!   own `#[Test]` methods. `rule:testing/nvst-is-separate` keeps the two formats apart and puts
//!   them under one subcommand; which is meant is read off the path. The
//!   `.nvst` format, and every decision behind it, is [`nvs_test`]'s own
//!   module doc, and this crate contributes only the argument parsing and the
//!   exit code; the `#[Test]` half is [`runner`].
//! * `nvs build --openapi` — the OpenAPI 3.1 document
//!   `rule:routing/api-document-is-generated-from-the-route-table`
//!   generates from the compile-time route table, on standard output. A build
//!   artifact and never a runtime feature; see [`openapi`] for what the table
//!   supplies and what it does not yet.
//! * `nvs build --compile` —
//!   `rule:packaging/nvs-build-compile-appends-the-program-to-a-copy-of-the-host`'s
//!   portable single-file executable: the program's `require` graph as plain
//!   source, appended to a copy of this binary. Also the one subcommand this
//!   binary can *be*: a copy carrying that payload runs it instead of parsing
//!   arguments at all; see [`bundle`].
//! * `nvs api diff <old.json> <new.json>` — `rule:routing/api-diff-fails-a-breaking-change`'s
//!   gate over two finished documents: breaking, additive or cosmetic per change, non-zero
//!   exit on a breaking one. It compiles nothing, because the old side of a
//!   diff is a released artifact rather than a program; see [`api_diff`].
//! * `nvs pkg api <dir>` — a package's public API as JSON, read from the
//!   checked program and never by running it
//!   (`rule:packaging/only-a-major-may-break-the-api`), and `nvs pkg diff <old> <new>`, every
//!   change between two versions as breaking or additive, non-zero on a break; see [`package`].
//! * `nvs registry log append|verify` — a registry service's transparency log
//!   (`rule:packaging/the-registry-keeps-an-append-only-log`), hidden from the command list; see
//!   [`registry`].
//! * `nvs config check` — resolve the configuration tree and report what
//!   it holds, exiting non-zero on any refusal.
//!   `rule:config/check-and-dump-audit-the-tree-offline`
//!   's offline audit, which exists because `rule:config/later-wins-and-every-override-is-recorded`'s later-wins precedence is
//!   only safe while it is auditable. It compiles nothing and needs no server;
//!   see [`config`], which also holds the reader `run` resolves that tree
//!   through. `nvs config host-key <host>` prints an SFTP server's host-key
//!   fingerprints and the `host_key` line that pins them, signing in to
//!   nothing; see [`host_key`].
//! * `nvs info` — build, host and third-party licensing facts, `php -i` in
//!   shape and in purpose but not in spelling:
//!   `rule:packaging/the-cli-surface-is-novis-own` leaves it a subcommand and
//!   no short flag; see [`info`].
//! * `nvs meta --json [entry]` — the `Core` registry as JSON: every class,
//!   every member, and each documented member's reference card, which is
//!   `rule:tooling/meta-json`
//!   's contract. Given an entry point it prints that program's own
//!   declarations beside the registry
//!   (`rule:tooling/meta-json-takes-a-program`), which is the one input every
//!   documentation renderer reads. A build-time consumer's input, never a
//!   runtime feature; see [`meta`].
//! * `nvs doc <entry>` — that same document rendered as one Markdown page per
//!   class (`rule:tooling/nvs-doc-renders-and-decides-nothing`). A renderer
//!   with no source of truth of its own, shipped for a project that has no
//!   documentation pipeline; see [`doc`].
//! * `nvs tmp clean` —
//!   `rule:core-classes/temporary-directory-orphan-sweep`'s orphan sweep, run by hand: every entry under the owned temporary
//!   root whose owning process is gone, removed. Keyed on liveness and never on
//!   age, with `--dry-run` and deliberately no force flag; see [`tmp`], and
//!   [`serve`] for the other half of that rule, which is the same walk at boot.
//! * `nvs cache gc|clear` —
//!   `rule:packaging/nvs-cache-gc-and-clear-are-the-deterministic-escape`'s two commands over the
//!   artifact cache a run reads: the eviction walk of
//!   `rule:packaging/eviction-rides-the-cold-miss-at-a-probability` without its roll, and every
//!   entry removed; see [`cache_cmd`].
//! * `nvs reload` — `rule:config/a-reload-command-checks-now-and-waits`: every running
//!   `nvs serve` of the data folder checks its configuration and loaded programs now, and the
//!   command prints each server's reply; see [`reload_cmd`].
//! * `nvs update-check` — `rule:tooling/update-check-states-the-whole-picture`: this version and
//!   the latest release GitHub lists, one line per step or `--json`, exit `0` always; see
//!   [`update_check`], and [`endpoints`] for the URL it reads.
//! * `nvs serve [<file>]` — one worker per core, every socket `[server] listen`
//!   names, every request running the entry file as its own isolate; see
//!   [`serve`].
//! * `nvs queue migrate` — `rule:core-classes/queue-storage-is-a-table`'s
//!   two tables, created by the operator's explicit command; see [`queue`],
//!   and [`worker`] for the in-process worker `[queue] workers` starts.
//! * `nvs schema plan|apply|dump` — `rule:core-classes/schema-converges`'s
//!   convergence as a command: the difference between a schema value and a live
//!   database, printed with every step's grade and SQL, applied, or read back
//!   out of the database; see [`schema`].
//! * `nvs service` — `rule:packaging/a-service-is-one-stored-argv`'s
//!   operator surface: the one argv a service manager stores; see [`service`].
//! * `nvs fmt <path>...` — the one canonical layout, written back into each
//!   file. `--check`, `--diff` and `--stdin` are I/O modes around the same
//!   call and no flag changes a byte of the output
//!   (`rule:tooling/fmt-is-one-canonical-style`); no other subcommand runs it
//!   and an unformatted file is never a diagnostic
//!   (`rule:tooling/fmt-is-never-a-diagnostic`); see [`fmt`].
//! * `nvs dap` — the debug adapter on stdio, which launches a program in its own process and
//!   never attaches (`rule:ide/the-debug-adapter-does-not-wait-for-an-editor`); see [`dap`].
//! * `nvs debug` — the debug service for one data folder, which ingests the spool a run with
//!   `[debug] store` on wrote into `debug/index.sqlite`
//!   (`rule:testing/nvs-debug-is-the-service-and-a-development-server-starts-it`); see [`debug`].
//!
//! `run` **checks first**: on any diagnostic it reports and exits non-zero
//! exactly as `check` does, rather than running a program the front end
//! rejected.
//!
//! ## What `run` executes
//!
//! The whole file, through `nvs_ir::lower::lower_file`: every class method
//! with a body, plus one synthesized frame for the file's own top-level
//! statements — `rule:statements/storage-that-outlives-a-call`'s
//! "the script body is a function, so its variables are locals". That frame is
//! the entry point; the methods are reachable from it by name.
//!
//! It runs **inside a task**, on a [`nvs_host::Scheduler`] of its own with a
//! reactor installed over it, rather than on the main thread's stack. That is
//! not about concurrency at the top level — there is one task — but about what
//! is beneath it: `rule:concurrency/a-child-belongs-to-the-calling-task`
//! 's children are children *of the calling task*, and a `Core\Task::all`
//! in a CLI program has nowhere to put them if the program is not one. The
//! root is `TaskRoot::Request`, so a panic that reaches it fails this run
//! rather than retiring anything
//! (`rule:http-server/containment-does-not-end-at-the-helper`
//! ).
//!
//! ## What it costs
//!
//! One start, measured by `bun nv start-cost` on Windows over a one-line program, from a
//! directory with no `nvs.toml` of its own. The release medians of 25 interleaved runs, on a
//! shared data folder and then on a fresh one:
//!
//! | command | shared | fresh |
//! |---|---:|---:|
//! | `--version` | 14.3 ms | 16.3 ms |
//! | `ast` | 14.8 ms | 17.5 ms |
//! | `check` | 22.0 ms | 29.8 ms |
//! | `run` | 26.0 ms | 39.2 ms |
//!
//! The debug `nvs check --count`, by start phase ([`phases`]); `run --count` differs only by seven
//! configuration allocations. No phase reads a source file after the entry.
//!
//! | phase | allocations | bytes | settings | resolved | share |
//! |---|---:|---:|---:|---:|---:|
//! | configuration | 418 | 925,997 | 1 | 2 | 1.8% |
//! | built_in | 5,726 | 1,017,315 | 0 | 0 | 25.0% |
//! | grants | 25 | 1,229 | 0 | 0 | 0.1% |
//! | core | 6,099 | 602,460 | 0 | 0 | 26.6% |
//! | collection | 1,166 | 134,480 | 0 | 1 | 5.1% |
//! | check | 9,508 | 692,507 | 0 | 0 | 41.4% |
//!
//! That is 22,942 allocations in all. The configuration is parsed once, the built-in manifests
//! once and shared without a copy, the `Core` pre-pass parses each named type once, and only the
//! `Core` classes a program names are lowered. A run that never spawns starts
//! neither the revalidation thread nor the slice thread. The milliseconds are a note: two runs of
//! one shape differ by about 4 ms here, and the counts are what a change is judged by.
//!
//! **The floor**, what a start costs before and around `main`, is measured on Linux by
//! `bun nv start-cost --floor`: a release build in WSL, 25 interleaved runs, the kernel's page
//! fault counts and the median clock. The comparison is `nvs-serve-probe --help`, the workspace's
//! smallest release binary, which links `std` and `clap` and does the same parse, print and exit.
//!
//! | binary | size | minor faults | major faults | clock |
//! |---|---:|---:|---:|---:|
//! | `nvs --version` | 348.0 MB | 1,234 | 0 | 9.97 ms |
//! | `nvs-serve-probe --help` | 5.3 MB | 109 | 0 | 5.38 ms |
//!
//! Of `nvs`'s 1,125 more faults, about 787 are the binary's size: it is a PIE with 158,070
//! relative relocations, and the dynamic loader writes each into the 3.2 MB `.data.rel.ro`, one
//! copy-on-write fault per 4 KiB page, at every start. The loader takes 1.63 M cycles for `nvs`
//! and 0.12 M for the probe (`LD_DEBUG=statistics`), about 0.4 ms. The other 338 faults and the
//! rest of the 4.6 ms are `main`'s own work and the code it touches; the figures do not split them. Line tables, most of the 348 MB, are never mapped at a
//! start. Declined: a non-PIE build, which removes the relocations and gives up ASLR, and
//! **security** outranks **latency**.
//!
//! Of the 146,596 relocations in `.data.rel.ro`, about 26,000 are panic locations' file names,
//! 16,000 are function pointers, mostly libraries' vtables, and the rest are `&str` and slice
//! pointers. The `Core` registry's rows and reference cards are 16,000 to 25,000 of them.
//!
//! Declined: making the `Core` registry pointer-free, its rows as offsets into one string. It
//! would save about 90 to 130 faults, about 0.06 ms of a CLI start, and nothing on a request,
//! since a server relocates once. It needs a generator that gathers rows written in about 100
//! files, and an accessor for every field read; **simplicity** outranks that saving.
//!
//! Not built yet: `-z pack-relative-relocs`, which shrinks the 3.8 MB `.rela.dyn` to a few KiB
//! but leaves the writes; it needs glibc 2.36 on every Linux target a release supports.
//!
//! A change to a start is built only where this table gives its phase at least 5% of the
//! allocations, one file read of 16 KiB or more, or one thread. What stays, and why:
//!
//! * `built_in` is nearly all the one parse of the built-in manifests' JSON.
//!   `extensions::with_built_in` shares each `Manifest` as an `Arc` and copies none. Parsing a
//!   component only when a program names its namespace is declined: it changes four walks of the
//!   extension list, not one lookup, and `extensions.rs`'s `# What it costs` has the figure.
//! * Most of `core` is the `Core` type pre-pass in `nvs_types::core_lib`. Each named `Core` type
//!   is parsed once, and a repeat is a hit in the interner's `CoreName` table
//!   (`nvs_types::ty`). What is left is the first lowering of each distinct type.
//! * The watchdog thread starts with every run, because it enforces the CPU limit, and an
//!   enforcement thread is not traded for a thread spawn.
//! * Declined: a fast path past the full argument parser for `run`. Two parsers drift, and the
//!   saving was never measured. Declined too: making the reactor on its first park
//!   (`rule:concurrency/the-parking-contract`).

#![allow(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "this crate's whole job is user-facing terminal output"
)]

use std::path::PathBuf;
use std::process::ExitCode;

use clap::builder::styling::{Effects, Style};
use clap::{Parser as ClapParser, Subcommand};
use nvs_diagnostics::{Diagnostics, Renderer, SourceMap};
use nvs_syntax::{check_declarations, parse_file};

/// The standard macro, except that a line that cannot be written is lost and does not panic.
///
/// It takes the standard one's name so that every module below uses it. A server outlives the
/// reader of its standard error, and a client can make it write a line, so a panic there would let
/// that client end an accept loop. `println!` stays the standard one: a command must not hide that
/// its output was lost. A running server uses `announce!`.
macro_rules! eprintln {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), $($arg)*);
    }};
}

/// `println!` for what a server says after its start, where a line that cannot be written is lost
/// and does not panic. A server outlives the reader of its standard output, and a panic would end
/// the task that follows the configuration.
macro_rules! announce {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stdout(), $($arg)*);
    }};
}

mod agent;
mod api_diff;
mod ast;
mod back_end;
mod build;
mod bundle;
mod cache;
mod cache_cmd;
mod check;
mod code;
mod config;
mod coverage;
mod dap;
mod debug;
#[cfg_attr(
    all(not(test), not(windows)),
    expect(
        dead_code,
        reason = "the status machine is a value on every platform so its cases run everywhere; \
                  only Windows has a manager to drive it"
    )
)]
mod dispatch;
mod doc;
mod elevate;
mod endpoints;
mod events;
mod ext;
mod extensions;
mod fmt;
mod host_key;
mod in_place;
mod info;
mod init;
mod kept_walk;
mod lsp;
mod lsp_test;
mod meta;
mod openapi;
mod package;
mod peer;
mod phases;
mod profile;
mod queue;
mod registry;
mod reload;
mod reload_cmd;
mod reload_endpoint;
mod run;
mod runner;
mod schedule_snapshot;
mod schema;
mod script;
mod serve;
mod server_log;
mod service;
mod shared;
mod steps;
mod stop;
mod stubs;
#[cfg(test)]
mod testing;
mod tmp;
mod update_check;
mod viewer;
mod wall;
mod watcher;
mod whole;
mod worker;

/// The two lines every `nvs --help` opens with: what this program is, then
/// exactly which build is answering.
///
/// The date is the commit's own rather than the build's, for the reason
/// `rule:packaging/a-build-records-no-timestamp` gives — two builds of one
/// commit print the same banner and stay byte-identical. The underline is an
/// `anstyle` sequence, which clap writes through `anstream`, so a redirected
/// or piped `--help` gets plain text and `NO_COLOR` is honoured without this
/// function testing for either.
fn header() -> String {
    let name = Style::new().effects(Effects::UNDERLINE);
    format!(
        "{}Novis-Lang{}\nversion: {} · commit: {} · {}",
        name.render(),
        name.render_reset(),
        env!("NVS_VERSION"),
        env!("NVS_COMMIT"),
        env!("NVS_COMMIT_DATE"),
    )
}

/// What `nvs --version` prints after the name: the version, `+dev` after it on a
/// build that is not a release, then the commit and its date as [`header`] prints
/// them, because a bug report and an upgrade check both need the commit and
/// `--version` is where people look for it.
const VERSION: &str = concat!(
    env!("NVS_VERSION"),
    " (commit ",
    env!("NVS_COMMIT"),
    ", ",
    env!("NVS_COMMIT_DATE"),
    ")"
);

/// The variable that sets Cranelift's optimisation level for every unit of this process, `none` or
/// `speed`. `nvs test --opt-level` sets it for each process a `.nvst` case starts
/// (`rule:testing/probes-on-is-a-tested-configuration`).
pub(crate) const OPT_LEVEL: &str = "NOVIS_OPT_LEVEL";

/// The variable that compiles every unit of this process with a type test after each typed read
/// (`nvs_codegen::compile_checked_types`). It works on presence, as `NOVIS_NO_FILE_CACHE` does.
const CHECK_TYPES: &str = "NOVIS_CHECK_TYPES";

/// The variable that turns every probe site of this process on and records nothing
/// (`nvs_runtime::probe_every_site`). It works on presence, and `nvs test --probes` sets it for
/// each process a `.nvst` case starts (`rule:testing/probes-on-is-a-tested-configuration`).
const PROBES: &str = "NOVIS_PROBES";

/// The variable that places every unit of this process per source file, with its calls through a
/// call table, as a development server does under `[opcache] incremental`
/// (`crate::cache::place_every_unit_per_file`). It works on presence, and one conformance pass sets
/// it (`rule:testing/probes-on-is-a-tested-configuration`).
const PLACE_PER_FILE: &str = "NOVIS_PLACE_PER_FILE";

/// The variable that makes a debug `nvs` print one `work:` line on standard error when its
/// command ends: the files every thread of the process read, listed, parsed and type-checked
/// (`nvs_diagnostics::work::totals`). It works on presence, and a release build ignores it. It
/// counts a command that has no `--count`, and `tests/start_cost.rs` bounds each command by it.
const COUNT_WORK: &str = "NOVIS_COUNT_WORK";

/// The variable that makes this process parse its command line and exit 0, running nothing. It
/// works on presence. A command line clap does not accept still exits with clap's error, so a
/// website check (`bun nv site --check code`) can test each `nvs` line a page shows without
/// installing a service or starting a server. It is read after the bundle footer, so a bundled
/// application's own arguments are never parsed as `nvs`'s.
const PARSE_ONLY: &str = "NOVIS_PARSE_ONLY";

/// The environment variables `nvs` reads, which `nvs --help` lists below the options.
const ENVIRONMENT: &str = "\
Environment:
  NOVIS_NO_INIT        Do not create `nvs.toml` in the data folder, as `--no-init` does.
  NOVIS_NO_FILE_CACHE  Read and write no compiled artifact, so every program is compiled again.
  NOVIS_OPT_LEVEL      The optimisation level: `none` or `speed`. The default is `speed`.
                       `nvs test --opt-level` sets it for the programs a `.nvst` case runs.
  NOVIS_CHECK_TYPES    Test each value a program reads against its declared type, and stop with
                       an error at the first value that does not match. A value like that is a
                       bug in Novis. Reads and writes no compiled artifact.
  NOVIS_PROBES         Run every debug probe of a program, and record nothing.
                       `nvs test --probes` sets it for the programs a `.nvst` case runs.
  NOVIS_PLACE_PER_FILE Compile each source file of a program into its own block of memory, as a
                       development server does. Used to test that layout.
  NOVIS_PARSE_ONLY     Check the command line and exit with 0 if it is valid. Nothing runs.
  NVS_UPDATE_URL       The address `nvs update-check` reads the latest release from. The default
                       is the GitHub Releases API of the Novis repository.
  NVS_FOOTPRINT_LOG    Append each `Core` class looked up, file read, directory listed and path
                       tested to this file, one line each. Used to record what a test run needs.";

#[derive(ClapParser)]
#[command(
    name = "nvs",
    version = VERSION,
    about = header(),
    after_long_help = ENVIRONMENT,
    arg_required_else_help = true
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,

    /// Reads this configuration file. Repeat the option to read several files,
    /// in order.
    ///
    /// Without this option, `nvs` reads `./nvs.toml`. If there is no
    /// `./nvs.toml`, it reads `nvs.toml` in the data folder (see `--data`). If
    /// there is neither, it uses the default settings.
    ///
    /// When you name a file, `nvs` does not read either `nvs.toml`. A relative
    /// path starts at the current folder. A file that does not exist is an
    /// error.
    ///
    /// Every subcommand accepts this option.
    // Every `///` line above is printed under each subcommand's `--help`, so it
    // is written as `AGENTS.md` § *Text an end user reads* asks. Naming any file
    // disables the search, so a named tree is never merged with whatever is in
    // the working directory or the data folder. It is global because it selects
    // the tree rather than the command: `run` resolves the snapshot its request
    // reads, and `config check`/`config dump` audit the same files without
    // running anything.
    // `rule:config/the-root-is-config-else-nvs-toml-else-the-shipped-defaults`
    // step 1, and `rule:config/a-relative-path-resolves-against-the-file-it-is-written-in` is the resolution against the working directory.
    #[arg(long, value_name = "PATH", global = true)]
    config: Vec<PathBuf>,

    /// Does not create `nvs.toml` in the data folder.
    ///
    /// Without this option, `run`, `serve`, `test`, `build`, `check` and `dap`
    /// create `nvs.toml` in the data folder when they find no configuration
    /// file. The
    /// file contains the default settings. With this option, no file is
    /// created, and the command uses the same default settings. Setting
    /// `NOVIS_NO_INIT` in the environment does the same.
    // `rule:config/the-root-is-config-else-nvs-toml-else-the-shipped-defaults`
    // step 4's write; see [`config::init_gate`]. It skips the file only: the
    // data folder itself is still created.
    #[arg(long, global = true)]
    no_init: bool,

    /// The folder where Novis keeps its own files: the default `nvs.toml`, the
    /// compile cache, temporary files and editor files. The default is
    /// `.nvsdata` beside the `nvs` program.
    ///
    /// A relative path starts at the current folder. If `nvs` cannot use the
    /// folder, it prints a warning and runs without it.
    ///
    /// Every subcommand accepts this option.
    // Read once, by [`set_data_folder`], before any command runs: the data
    // folder is one value per process (`nvs_config::data`).
    #[arg(long, value_name = "PATH", global = true)]
    data: Option<PathBuf>,

    /// Does not ask for administrator rights.
    ///
    /// `nvs service install`, `uninstall`, `start` and `stop` need these
    /// rights. So does `nvs init` when it changes a folder that your account
    /// may not change. Without the rights, these commands ask for them. With
    /// this option, they print the command to run as an administrator and
    /// exit with status 1.
    // `rule:packaging/a-command-that-needs-admin-rights-asks-for-them`; see [`elevate`].
    #[arg(long, global = true)]
    no_elevate: bool,

    // Hidden: the process that asked for admin rights adds it, with its own
    // process id, and nobody types it. See [`elevate`].
    #[arg(long, value_name = "PID", global = true, hide = true)]
    elevated_for: Option<u32>,
}

/// Names this process's data folder from `--data`, before anything reads it.
///
/// A relative path resolves against the working directory, like every other
/// path on the command line. With no flag the folder is `.nvsdata` beside the
/// binary, and a binary whose own path cannot be read sets nothing, which
/// leaves `nvs_config::data::current` to report that it has none.
fn set_data_folder(flag: Option<&std::path::Path>) {
    let cwd = std::env::current_dir().unwrap_or_default();
    if let Ok(folder) = nvs_config::data::Folder::locate(flag, &cwd) {
        // `false` only when the folder was already set or read, and this runs
        // before either can happen.
        let _ = nvs_config::data::set(folder);
    }
}

/// The commands that use the data folder, and so create it on startup: the
/// project commands in [`initializes`], `init`, which sets it up, `lsp`, which
/// keeps its editor files there, and `debug`, which keeps its index there.
/// Every other command only reads what is already there, so an audit or a
/// status query never creates a folder. Each of them creates it through the
/// same `nvs_config::data::prepare`, so the folder is the same whichever
/// runs first.
fn prepares(command: &Command) -> bool {
    initializes(command)
        || matches!(
            command,
            Command::Init(_) | Command::Lsp(_) | Command::Debug(_)
        )
}

/// Creates the data folder for a command in [`prepares`], or prints the one
/// warning that says why it cannot be used. Never stops the command: without
/// the folder it runs with no compile cache and on the shipped defaults.
fn prepare_data_folder() {
    if let Err(unusable) = nvs_config::data::prepare() {
        eprintln!("{}", unusable.warning());
    }
}

/// Makes the data folder's `logs/nvs.log` the `[log] target` of every tree this
/// process resolves that sets none — the default for a service.
///
/// With no usable data folder the target stays `stderr`, and
/// [`prepare_data_folder`] has already printed the one warning that says why.
/// A target written in the configuration always wins: `nvs_config::log`'s
/// module doc owns that check.
fn log_like_a_service() {
    if let Some(folder) = nvs_config::data::current() {
        // `false` only when a default was already set, and this runs once.
        let _ = nvs_config::log::serve_into(&folder.service_log());
    }
}

/// Whether a service manager started this process: systemd's `$NOTIFY_SOCKET`
/// on Unix, which is also where `service::Notify::from_env` reports, and the
/// SCM on Windows, known only once `dispatch::serving` runs the server. That
/// function is compiled on Windows alone, so the name is not a doc link: on
/// every other target it would have nothing to resolve to.
fn started_by_a_manager() -> bool {
    #[cfg(unix)]
    {
        std::env::var_os("NOTIFY_SOCKET").is_some_and(|socket| !socket.is_empty())
    }
    #[cfg(windows)]
    {
        dispatch::hosted()
    }
    #[cfg(not(any(unix, windows)))]
    {
        false
    }
}

/// The project commands, which are the ones that write the shipped default file into the data
/// folder when they resolve no tree: the commands that read a configuration **in order to execute
/// something**.
///
/// Everything else writes no configuration file. An audit that creates the file it is auditing
/// reports on its own output, and `nvs lsp` resolves a tree per document only to type extension
/// calls. This table is the whole of that decision, so a sixth command joins it here with a
/// sentence rather than by threading a flag through an arm.
///
/// `nvs build` resolves no tree today and so reaches nothing to write; it is named because the
/// answer for it is decided, not because it currently does anything. `nvs dap` is here because
/// the program it launches resolves its tree as `nvs run` would.
fn initializes(command: &Command) -> bool {
    matches!(
        command,
        Command::Run(_)
            | Command::Serve(_)
            | Command::Test(_)
            | Command::Build(_)
            | Command::Check(_)
            | Command::Dap(_)
    )
}

#[derive(Subcommand)]
enum Command {
    Ast(ast::Args),
    Check(check::Args),
    Run(run::Args),
    Serve(serve::Args),
    Test(runner::Args),
    Build(build::Args),
    Api(api_diff::Args),
    Pkg(package::Args),
    // Hidden: only a registry's server runs it.
    #[command(hide = true)]
    Registry(registry::Args),
    Ext(ext::Args),
    Init(init::Args),
    Config(config::Args),
    Queue(queue::Args),
    Schema(schema::Args),
    Tmp(tmp::Args),
    Cache(cache_cmd::Args),
    Reload(reload_cmd::Args),
    UpdateCheck(update_check::Args),
    Service(service::Args),
    /// Another name for `nvs service install`.
    // The syntax `mysqld --install` and `httpd -k install` made familiar.
    // Hidden: `rule:packaging/a-service-is-one-stored-argv` names it an accepted
    // alias rather than a second way to write the command, and a help listing
    // both would be advertising two.
    #[command(hide = true)]
    InstallService(service::Install),
    Fmt(fmt::Args),
    Lsp(lsp::Args),
    LspTest(lsp_test::Args),
    Dap(dap::Args),
    Debug(debug::Args),
    Info(info::Args),
    Meta(meta::Args),
    Doc(doc::Args),
    Agent(agent::Args),
    Code(code::Args),
    Stubs(stubs::Args),
}

/// `nvs serve`, under the service control manager if it was started by one.
///
/// On Windows the stored `ImagePath` is this command (`service::image_path`),
/// and the SCM ends a process that does not connect back to it within its
/// start timeout — so the connect is tried first, and only a console run
/// serves inline (`dispatch`). Everywhere else, and on a console, this is
/// [`serve::run`] and nothing more.
fn serve_command(
    file: Option<PathBuf>,
    listen: Option<String>,
    port: Option<u16>,
    config: Vec<PathBuf>,
    init: config::Init,
) -> ExitCode {
    let run = move || {
        if started_by_a_manager() {
            log_like_a_service();
        }
        serve::run(
            file.as_deref(),
            listen.as_deref(),
            port,
            &config,
            init,
            None,
        )
    };
    #[cfg(windows)]
    let run = match dispatch::serving(Box::new(run)) {
        Ok(code) => return code,
        Err(run) => run,
    };
    run()
}

/// The stored argv, run in this process.
///
/// A service manager starts `nvs serve …` itself, so this is not how one is
/// hosted — it is how an operator sees the line the manager runs, on a
/// terminal. `rule:packaging/the-installer-is-a-sink`'s allowlist is two
/// subcommands, `serve` and `run`, which is why two arms here
/// are the whole of it, and anything else is a stored argv this binary no
/// longer accepts.
fn run_hosted(argv: &[String]) -> ExitCode {
    let cli =
        match Cli::try_parse_from(std::iter::once("nvs").chain(argv.iter().map(String::as_str))) {
            Ok(cli) => cli,
            Err(error) => {
                eprintln!("error: the stored argv is not one this binary accepts: {error}");
                return ExitCode::FAILURE;
            }
        };
    // The stored argv's own `--data`, and not the one `nvs service run` was
    // given: the service's command line is the whole of what it runs with.
    // `main` leaves the folder unset for this command so this is the one call.
    set_data_folder(cli.data.as_deref());
    if cli.command.as_ref().is_some_and(prepares) {
        prepare_data_folder();
    }
    // The line runs as the service would, so it logs where the service does.
    log_like_a_service();
    let no_init = std::env::var_os(config::NO_INIT);
    let init = config::init_gate(
        cli.command.as_ref().is_some_and(initializes),
        cli.no_init,
        no_init.as_deref(),
    );
    in_place::set(in_place_switch(cli.command.as_ref()));
    match cli.command {
        Some(Command::Serve(args)) => args.hosted(&cli.config, init),
        Some(Command::Run(args)) => args.hosted(&cli.config, init),
        _ => {
            eprintln!("error: only `serve` and `run` may be stored as a service");
            ExitCode::FAILURE
        }
    }
}

/// The hidden `--no-in-place` and `--no-cheaper-forms` of the command, which
/// only `run`, `test` and `serve` take; every other command lowers with both on.
fn in_place_switch(command: Option<&Command>) -> in_place::Switch {
    match command {
        Some(Command::Run(args)) => args.in_place,
        Some(Command::Test(args)) => args.in_place,
        Some(Command::Serve(args)) => args.in_place,
        _ => in_place::Switch::default(),
    }
}

/// Why this binary would refuse `argv` as its own command line, or `None`
/// where it would run it.
///
/// A service manager starts the stored argv with no console, so a usage error
/// there is an exit nobody reads, repeated at every restart. The installer asks
/// here, where the parser is, and refuses on the answer. The text is the
/// parser's first paragraph on one line: the usage block under it is about a
/// command the operator did not type.
fn unaccepted(argv: &[String]) -> Option<String> {
    let error =
        Cli::try_parse_from(std::iter::once("nvs").chain(argv.iter().map(String::as_str))).err()?;
    if matches!(
        error.kind(),
        clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion
    ) {
        return Some("it prints help and exits".to_owned());
    }
    let text = error.to_string();
    let first = text.split("\n\n").next().unwrap_or(&text);
    Some(
        first
            .trim_start_matches("error: ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
    )
}

/// Seals this thread's open debug spool file, once the run that wrote it has ended, and returns
/// `code`.
fn sealed(code: ExitCode) -> ExitCode {
    nvs_runtime::spool::seal_now();
    code
}

fn main() -> ExitCode {
    // A corrupted heap stops the process before anything else runs on it.
    nvs_runtime::budget::stop_on_heap_errors();
    // A crash writes its signal, address, thread and stack to stderr, then ends as before.
    nvs_runtime::crash::install();
    // First of all: this binary is also the process that ends this one's
    // children when this one is killed, and that copy runs nothing else.
    if let Some(status) = nvs_runtime::child_watch::main_if_asked() {
        return status;
    }
    // A footprint log's own allocations stay out of every count from here on.
    nvs_runtime::budget::keep_footprint_outside();

    // Before the footer read below, because a bundled application serves
    // requests too and the hook is what puts a panic under one of them into
    // that request's log. It claims nothing else: every command here is a CLI
    // run with no request beneath it, so its panic goes to stderr through the
    // default hook exactly as it did — `nvs_runtime::floor::install_panic_hook`
    // owns that split.
    nvs_runtime::floor::install_panic_hook();

    // Tier 3 of `rule:errors/escalation-ladder` lives in `nvs_host`, above the
    // crate that classifies a failure raised on a release path, so it arrives
    // there as a function pointer. Here rather than per command because every
    // command below can run compiled code, and a release happens wherever a
    // refcount reaches zero — `nvs_runtime::Ctx::with_pending_set_aside` is the
    // classifier that has no other way to reach it.
    nvs_runtime::floor::install_ladder(nvs_host::ladder::escalate);

    // Before the first `env_hash`, which a bundle computes too: the built-in
    // components are part of the environment every unit is compiled for
    // (`rule:packaging/the-first-party-components-are-built-in`).
    nvs_ext::builtin::fold_into_env_hash();
    // The same, for the processor features the compiled code may use.
    nvs_config::cache::set_cpu_flags(&nvs_codegen::host_flags());

    // `rule:packaging/a-bundle-is-found-by-its-footer-before-argv-is-read`, and it happens before clap sees anything: a bundled
    // executable's `argv` belongs to the program it carries, so an app whose
    // first argument is `run` or `--help` must not have it read as one of
    // ours. An ordinary `nvs` finds no footer and falls straight through.
    if let Some(payload) = bundle::embedded() {
        return bundle::run(payload);
    }

    // After the bundle check, so a bundled application always runs optimised code. Before any
    // command compiles, so every unit of this process is compiled at the same level.
    if let Some(name) = std::env::var_os(OPT_LEVEL) {
        let Some(level) = name.to_str().and_then(nvs_codegen::OptLevel::named) else {
            eprintln!(
                "error: `{OPT_LEVEL}` is `{}`. It must be `none` or `speed`.",
                name.display()
            );
            return ExitCode::FAILURE;
        };
        nvs_codegen::set_opt_level(level);
    }
    if std::env::var_os(CHECK_TYPES).is_some() {
        nvs_codegen::compile_checked_types();
    }
    if std::env::var_os(PROBES).is_some() {
        nvs_runtime::probe_every_site();
    }
    if std::env::var_os(PLACE_PER_FILE).is_some() {
        cache::place_every_unit_per_file();
    }

    let cli = Cli::parse();
    // Before anything the command does: no elevation and no data folder.
    if std::env::var_os(PARSE_ONLY).is_some() {
        return ExitCode::SUCCESS;
    }

    // Unreachable: `arg_required_else_help` makes a bare `nvs` print help.
    let Some(command) = cli.command else {
        return ExitCode::FAILURE;
    };

    // Before anything prints, so a process started with admin rights writes to the terminal of
    // the one that asked. Then a command on the closed list that needs the rights asks for them.
    elevate::set(elevate::Options {
        no_elevate: cli.no_elevate,
        elevated_for: cli.elevated_for,
    });
    if elevate::asks(&command) == elevate::Asks::Before
        && let Some(code) = elevate::before(&[])
    {
        return code;
    }

    // The data folder, named once before any command reads it. `nvs service run` is the one
    // command that runs another command line, and [`run_hosted`] names it from that one.
    if !matches!(&command, Command::Service(args) if args.runs_a_stored_line()) {
        set_data_folder(cli.data.as_deref());
    }
    let prepared = prepares(&command).then(nvs_config::data::prepare);
    // `nvs init` reports the folder in its own summary, as created, kept or failed.
    if let Some(Err(unusable)) = &prepared
        && !matches!(command, Command::Init(_))
    {
        eprintln!("{}", unusable.warning());
    }

    // `rule:config/the-root-is-config-else-nvs-toml-else-the-shipped-defaults` step 4's gate,
    // decided once from [`initializes`] and handed down by the arms that resolve a tree.
    let no_init = std::env::var_os(config::NO_INIT);
    let init = config::init_gate(initializes(&command), cli.no_init, no_init.as_deref());
    in_place::set(in_place_switch(Some(&command)));

    let status = match command {
        Command::Ast(args) => args.run(),
        Command::Check(args) => args.run(&cli.config, init),
        // The main thread's local values are not dropped at exit, so its debug spool file is
        // sealed here.
        Command::Run(args) => sealed(args.run(&cli.config, init)),
        Command::Serve(args) => args.run(&cli.config, init),
        Command::Test(args) => sealed(args.run(&cli.config, init)),
        Command::Build(args) => args.run(&cli.config),
        Command::Api(args) => args.run(),
        Command::Pkg(args) => args.run(),
        Command::Registry(args) => args.run(),
        Command::Ext(args) => args.run(&cli.config),
        Command::Init(args) => args.run(
            &cli.config,
            prepared.unwrap_or_else(nvs_config::data::prepare),
        ),
        Command::Config(args) => args.run(&cli.config),
        Command::Queue(args) => args.run(&cli.config),
        Command::Schema(args) => args.run(&cli.config),
        Command::Tmp(args) => args.run(&cli.config),
        Command::Cache(args) => args.run(&cli.config),
        Command::Reload(args) => args.run(),
        Command::UpdateCheck(args) => args.run(),
        Command::InstallService(args) => args.run(&cli.config),
        Command::Service(args) => args.run(&cli.config),
        Command::Fmt(args) => args.run(),
        Command::Lsp(args) => args.run(),
        Command::LspTest(args) => args.run(&cli.config),
        Command::Dap(args) => args.run(&cli.config, init),
        Command::Debug(args) => args.run(&cli.config),
        Command::Info(args) => args.run(),
        Command::Meta(args) => args.run(),
        Command::Doc(args) => args.run(),
        Command::Stubs(args) => args.run(),
        Command::Code(args) => args.run(),
        Command::Agent(args) => args.run(),
    };
    // A debug build counts what the whole command did, on every thread (`COUNT_WORK`): its file
    // work, then every allocation and the highest heap the process reached.
    if std::env::var_os(COUNT_WORK).is_some()
        && let Some(work) = nvs_diagnostics::work::totals()
    {
        match nvs_runtime::budget::process_heap() {
            Some(heap) => eprintln!(
                "{work} allocations={} peak_heap={}",
                heap.allocations, heap.peak
            ),
            None => eprintln!("{work}"),
        }
    }
    status
}

/// A **program** that has been through the whole front end with no error.
///
/// `run` needs everything `check` produces plus the tables `nvs-ir` lowering
/// reads back — the resolved-target table, the type interner that backs it,
/// and the class-layout table — so the pipeline is shared rather than written
/// twice.
struct Checked {
    map: SourceMap,
    /// The entry point's own file. It names the program (`nvs run <path>`),
    /// so it stays a single id even though `files` is a set.
    id: nvs_diagnostics::SourceId,
    /// Every file the entry point's `require`/`autoload` graph reached, the
    /// entry file first — `nvs_hir::resolve_program`'s order contract.
    files: Vec<nvs_hir::Loaded>,
    /// Shared with the kept front-end session under `[opcache] incremental`,
    /// whose checked outputs name their types in it ([`Looked::session`]).
    interner: std::sync::Arc<nvs_types::TypeInterner>,
    exprs: nvs_types::ExprTypeTable,
    /// Every declared enum's backing type and its cases' values, handed back
    /// by `check_program` rather than rebuilt — `nvs_ir::lower` needs a case's
    /// constant for `rule:types/enum-case-type`'s membership test.
    enums: nvs_types::EnumTable,
    /// Shared with the kept session under `[opcache] incremental`, which lays out only the
    /// classes that moved ([`nvs_types::KeptLayouts`]).
    layouts: std::sync::Arc<nvs_types::ClassLayoutTable>,
    /// The autoload map the graph walk consulted: `check --autoload-map`'s
    /// document, and the probe trace beside it, which is the field of this
    /// unit's cache key that nothing short of a finished resolution can name
    /// (`rule:packaging/autoload-probes-fold-into-the-cache-key`,
    /// `crate::script::Compiler`).
    autoload: nvs_hir::AutoloadMap,
    /// How many names resolution settled: every declared class, interface,
    /// enum and `type` alias, and every `use` import. `--count`'s `names`,
    /// read here because the [`nvs_hir::Module`] it is read from is not kept.
    names: usize,
    /// How many files' bodies this front end checked: every loaded file, or
    /// under a kept session only the files whose recorded reads moved.
    /// `--count`'s `checked`, which a warm start holds at `0` on an unchanged
    /// tree (`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`).
    checked: usize,
    /// How many files' records this front end decoded from the store: `0` without a session or
    /// a store, and on a warm start one per file whose record was found. `--count`'s `records`.
    records: usize,
    /// How many files' expression facts this front end decoded from the store. A run that
    /// lowers only the files whose lowered part the store lacks decodes only theirs.
    /// `--count`'s `facts`.
    facts: usize,
    /// How many files `nvs check` lowered for its copy and form warnings: every loaded file, or
    /// `0` where the store had them for this program. `None` for any other command, and where
    /// the check found an error. `--count`'s `lowered` for `nvs check`.
    lowered: Option<usize>,
    /// The `[grants]` table and `[[restrict]]` entries the program was checked
    /// against. Every key past the check folds their digest in: each file's
    /// lowering key (`cache::record::lowering_keys`), the program's unit key
    /// (`cache::program_digest`) and its id (`nvs_config::cache::env_hash`).
    grants: nvs_config::grants::Grants,
    /// The extension set the program was checked against: the built-in components, then the
    /// start's `[[extension]]` entries (`extensions::with_built_in`). A file one of them carries
    /// has no path on disk, and the program's manifest and lowered parts name it by its name in
    /// the map and the text this set carries (`whole`, `cache::record::part_path`). Cost: the
    /// list the check already built, kept for as long as the run holds this.
    extensions: Vec<std::sync::Arc<nvs_ext::manifest::Manifest>>,
    /// The file a test request runs in place of the entry: a folder's
    /// `public/index.nvs`, the file a tree with no `[[server.mount]]` serves.
    /// `None` for a single file and for a folder without one
    /// (`rule:testing/in-process-request`, [`Program::front_end`]). The file is named by its
    /// script frame's name ([`nvs_ir::lower::file_script_label`]), which the unit's code is
    /// named by in every process.
    request: Option<std::sync::Arc<str>>,
    /// Whether the entry is a folder's generated one, which exists only to
    /// bring every file into the compile. `Core\Test::run` runs the entry `nvs
    /// run` runs, and a folder has none (`rule:testing/a-test-runs-a-command`).
    directory: bool,
    /// Every diagnostic the front end rendered, as it was before rendering: only warnings, since
    /// a program with an error builds no `Checked`. A program's manifest stores them, so a start
    /// that checks nothing prints what this one printed ([`whole`]). Cost: one copy of the
    /// warnings, for as long as the run holds this.
    warnings: Vec<nvs_diagnostics::Diagnostic>,
}

/// `line`, [`Checked::count_line`]'s, with what code generation did:
/// `functions=` is the number of functions compiled, `reused=` the number
/// placed without a compile, each counted once per function
/// (`cache::per_file::Work::reused`: under code placed per source file, only the
/// files placed anew), and `emitted=` the functions whose Cranelift IR
/// the compile built. `placed_files=` is the source files whose code was placed. The fields go on
/// the `compile:` line itself, before a debug build's `phases:` line.
///
/// The file-system counts are read again here, so they hold the store's reads and writes of code
/// generation too. Nothing between the lowering and this line reads a source file.
fn with_codegen(line: String, work: cache::Work) -> String {
    with_codegen_at(line, work, nvs_diagnostics::work::so_far())
}

/// [`with_codegen`] with the file-system counts `files`, read where the compile's work ended
/// ([`back_end::Output::files`]).
fn with_codegen_at(
    line: String,
    work: cache::Work,
    files: nvs_diagnostics::work::FileWork,
) -> String {
    let mut line = with_files(line, files);
    let fields = format!(
        " functions={} placed_files={} reused={} emitted={}",
        work.compiled, work.placed_files, work.reused, work.emitted
    );
    let end = line.find('\n').unwrap_or(line.len());
    line.insert_str(end, &fields);
    line
}

/// `line`, a `compile:` line, with `lowered=` added to its first line: the files a command lowered
/// that [`Checked::count_line`] could not see.
fn with_lowered(mut line: String, lowered: usize) -> String {
    let end = line.find('\n').unwrap_or(line.len());
    line.insert_str(end, &format!(" lowered={lowered}"));
    line
}

/// `line`, a `compile:` line, with the file-system counts it printed replaced by `files`, this
/// thread's counts at some later point. The counts run from ` resolved=` to ` records=`.
fn with_files(line: String, files: nvs_diagnostics::work::FileWork) -> String {
    let (Some(start), Some(end)) = (line.find(" resolved="), line.find(" records=")) else {
        return line;
    };
    if end < start {
        return line;
    }
    format!("{} {}{}", &line[..start], files, &line[end..])
}

impl Checked {
    /// `--count`'s compile line: what each phase produced, each read as the
    /// length of that phase's finished output, so nothing is counted inside a
    /// phase and nothing at all without the flag (`rule:testing/bench-counters`).
    ///
    /// `tokens` is the one figure no phase keeps, so each loaded file is
    /// lexed a second time for it. `nodes` is [`nvs_syntax::walk`]'s tree,
    /// the one `Core\Ast` reads. `ir` is the instructions and terminators of
    /// every function, and is present only for a command that lowers. The
    /// file-system counts follow it (`nvs_diagnostics::work`). A debug build
    /// prints [`phases::line`] on the line after it.
    fn count_line(&self, program: Option<(&nvs_ir::Program, usize)>) -> String {
        fn nodes(node: &nvs_syntax::walk::Node) -> usize {
            1 + node.children.iter().map(nodes).sum::<usize>()
        }
        let mut tokens = 0;
        let mut syntax = 0;
        for file in &self.files {
            tokens += nvs_syntax::tokenize(self.map.file(file.id), &mut Diagnostics::new()).len();
            syntax += nvs_syntax::walk::of_stmts(&file.stmts)
                .iter()
                .map(nodes)
                .sum::<usize>();
        }
        let mut line = format!(
            "compile: tokens={tokens} nodes={syntax} names={} exprs={}",
            self.names,
            self.exprs.len()
        );
        if let Some((program, _)) = program {
            line.push_str(&format!(" ir={}", ir_count(program)));
        }
        // The file-system work this thread did since the process started: the
        // compile and the configuration it read run here, and nothing before them.
        line.push_str(&format!(" {}", nvs_diagnostics::work::so_far()));
        // The records the store gave, the files checked, and for a command that lowers, the files
        // lowered: each file whose lowered part the store did not give.
        line.push_str(&format!(
            " records={} facts={} checked={}",
            self.records, self.facts, self.checked
        ));
        if let Some(lowered) = program.map(|(_, lowered)| lowered).or(self.lowered) {
            line.push_str(&format!(" lowered={lowered}"));
        }
        // A debug build adds the `phases:` line, each start phase's own share ([`phases`]).
        if let Some(phases) = phases::line() {
            line.push('\n');
            line.push_str(&phases);
        }
        line
    }

    /// The program as `nvs-types` and `nvs-ir` both consume it: one entry per
    /// loaded file, **the entry point first**.
    ///
    /// Position zero is where `nvs_ir::lower::lower_program` takes the script
    /// frame from, which is `nvs_hir::resolve_program`'s documented order
    /// contract rather than a coincidence — the assert is what keeps this
    /// file honest if that ever changes.
    fn program_files(&self) -> Vec<nvs_types::ProgramFile<'_>> {
        debug_assert_eq!(
            self.files[0].id, self.id,
            "resolve_program hands the entry file back first"
        );
        self.files
            .iter()
            .map(|file| nvs_types::ProgramFile {
                src: self.map.file(file.id),
                stmts: &file.stmts,
            })
            .collect()
    }

    /// `rule:programs/program-id`'s identity of this program under `config`: every unit's content
    /// hash in [`Self::program_files`]'s order, folded with the environment digest of `config` and
    /// the grants it was checked against. `nvs_config::cache::program_id` owns the formula. `nvs run`
    /// and `nvs test` both compute it here, once per start and never per call, so a suite reads the
    /// same kind of id the program does.
    fn program_id(&self, config: &nvs_config::Config) -> String {
        nvs_config::cache::program_id(
            &cache::unit_digests(&self.program_files()),
            nvs_config::cache::env_hash(config, &self.grants),
        )
        .to_string()
    }
}

/// Parses, resolves and type-checks the program `path` is the entry point of,
/// rendering every diagnostic.
///
/// The unit of work here is the whole `require`/`autoload` graph, not one
/// file: `nvs_hir::resolve_program` walks it into one `Module` plus the
/// statements of every file it loaded (`rule:statements/require-is-the-only-inclusion-construct`, `rule:programs/no-runtime-autoload`), and each table
/// below is then built across that set — a class declared in a `require`d
/// file has to be a class the entry file's body can name.
///
/// `Err` is the exit code to return: a read failure, or at least one error
/// diagnostic. Warnings are rendered and do not stop anything.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the unit tests' front end; every command reads the store through `front_end_stored` or a caller of `front_end_in`"
    )
)]
fn front_end(path: &std::path::Path) -> Result<Checked, ExitCode> {
    front_end_granted(path, None, false, Sink::Text, config::Init::Never, None)
}

/// [`front_end`] with the extension set `extensions` loaded and the
/// `[regex] backtracking` policy `backtracking` in force, which `nvs run` and
/// `nvs build --compile` read from their configuration before the program
/// compiles. `looked` is the session and store [`run_looked`] gives them, so a
/// file whose recorded reads did not move is not checked again
/// (`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`).
fn front_end_extended(
    path: &std::path::Path,
    extensions: Vec<nvs_ext::manifest::Manifest>,
    backtracking: nvs_types::Backtracking,
    looked: Option<&mut Looked>,
) -> Result<Checked, ExitCode> {
    front_end_in(
        SourceMap::new(),
        path,
        None,
        extensions,
        backtracking,
        nvs_hir::Asked::default(),
        Sink::Text,
        config::Init::Never,
        looked,
        None,
    )
}

/// The session and store a whole-program start that read its configuration checks with: a lean
/// session the store `config` places seeds, as `nvs test` keeps one. `None` for a bundled
/// program, whose files are not on disk and whose records the store has no path for. A start
/// without a store keeps the session and checks every file.
///
/// What it spends: the session's parses and checked outputs, which the start holds anyway, and
/// one record read per file from the store.
fn run_looked(config: Option<&nvs_config::Config>) -> Option<Looked> {
    if nvs_diagnostics::embedded::is_active() {
        return None;
    }
    let mut looked = Looked::with_session(
        Some(nvs_lsp::Session::lean()),
        std::collections::HashSet::new(),
    );
    looked.store = config.and_then(cache::from_config);
    Some(looked)
}

/// [`front_end`] for a command that reads the checked program and runs nothing: `nvs build
/// --openapi`, `nvs meta --json <entry>`, `nvs doc` and `nvs config check --program`. It reads
/// the configuration tree as `nvs run` does, types the program against the extension set that
/// tree loads, and checks with a session the tree's store seeds, so a file whose recorded reads
/// did not move is not checked again (`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`).
/// A tree that does not resolve checks against no extension and no store, as [`front_end`] does;
/// the command that reads the tree reports its refusal.
///
/// What it spends: one read of the configuration tree, and one record read per file from the store.
fn front_end_stored(path: &std::path::Path) -> Result<Checked, ExitCode> {
    let mut config_sources = SourceMap::new();
    let booted = config::boot_origins(&[], Some(path), &mut config_sources, config::Init::Never);
    let extensions = match &booted {
        Ok((snapshot, origins)) => {
            match extensions::manifests(&snapshot.config, origins, &config_sources) {
                Ok(manifests) => manifests,
                Err(diagnostic) => {
                    let mut diags = Diagnostics::new();
                    diags.report(diagnostic);
                    render_diagnostics(&mut diags, &config_sources);
                    return Err(ExitCode::FAILURE);
                }
            }
        }
        Err(_) => Vec::new(),
    };
    let backtracking = booted.as_ref().map_or_else(
        |_| nvs_types::Backtracking::Allow,
        |(snapshot, _)| nvs_types::Backtracking::of_config(&snapshot.config),
    );
    let mut looked = run_looked(booted.as_ref().ok().map(|(snapshot, _)| &snapshot.config));
    drop(booted);
    front_end_extended(path, extensions, backtracking, looked.as_mut())
}

/// [`front_end`] with the deployment's `[capabilities]` block in front of it —
/// `rule:core-classes/db-compile-time-query-checking`'s check-time question, asked of the `nvs.toml` this machine
/// resolves.
///
/// `config` is the `--config` list when the caller wants that question asked and
/// `None` when it does not, which mirrors `nvs_types::check_program` and
/// `check_program_granted` because it is the same distinction one layer up.
/// `strict_docs` travels beside it for the same reason and is the same shape of
/// question — `nvs check --strict-docs` is the one caller that asks, and
/// `rule:tooling/strict-docs` makes every other front end silent about
/// documentation.
///
/// **`nvs check` is the caller that asks, and `nvs run` is deliberately not.**
/// That rule's question is titled for `check` and means it: at run time the refusal is
/// `nvs_runtime::capability::require`'s, and `rule:security/denial-is-a-runtime-error` makes that a denial the
/// program is still running underneath and may catch. Hoisting it into `run`
/// would turn a catchable denial into a refusal to start, which is a different
/// language rather than an earlier answer — `tests/conformance/core/
/// db-open-asks-the-grant-about-the-host-and-then-the-address.nvst` is that
/// behaviour pinned, and `warm_start`'s
/// `nvs_run_leaves_the_operators_capabilities_to_the_door_and_nvs_check_reports_them`
/// pins it on the same records: `nvs check` reports the host and `nvs run`
/// starts, and the program catches the denial. So `check` is the offline audit
/// that says what this deployment's configuration would refuse, and it is
/// allowed to be the stricter of the two. Neither verdict is in a file's
/// record, so the two commands share them.
///
/// The tree is read **before the program is parsed**, so a `nvs.toml` that does
/// not resolve fails the check as the configuration error it is rather than as
/// whatever the program's own diagnostics happen to be. That is what puts a
/// configuration in front of `nvs_types::intrinsics`' operator pass, which
/// refuses no host when a caller hands it `None`.
/// `sink` is which rendering the diagnostics leave by, and it is a parameter
/// here rather than a choice at each [`emit_diagnostics`] call because a run
/// has one: the two calls below are the two ways out of this function, and
/// exactly one of them happens.
///
/// `survey` is the tree `nvs check` looks for a program to borrow an
/// `autoload` map from, and `None` for every other caller ([`front_end_in`]).
fn front_end_granted(
    path: &std::path::Path,
    config: Option<&[std::path::PathBuf]>,
    strict_docs: bool,
    sink: Sink,
    init: config::Init,
    survey: Option<&std::path::Path>,
) -> Result<Checked, ExitCode> {
    // A front end that reads the configuration reads the store it places too, and keeps a
    // session the store's records seed (`rule:packaging/a-warm-hit-skips-codegen-not-the-front-end`).
    let mut own =
        config.map(|_| Looked::with_session(Some(nvs_lsp::Session::lean()), Default::default()));
    front_end_in(
        SourceMap::new(),
        path,
        config,
        Vec::new(),
        nvs_types::Backtracking::Allow,
        nvs_hir::Asked {
            strict_docs,
            scan: false,
        },
        sink,
        init,
        own.as_mut(),
        survey,
    )
}

/// [`front_end`], writing into `looked` every path the run looked at on disk,
/// whether the program compiled or not.
///
/// Where `looked` carries a [`nvs_lsp::Session`], the run parses only the
/// files whose text moved and checks only the bodies whose key moved, and
/// [`Looked::checked`] counts the files it checked.
///
/// `crate::script::Compiler` is the caller. It keeps a compiled program and has
/// to notice when any file behind it changes, and after a failed compile the
/// only list of those files is the one this run leaves behind. `extensions` is
/// the live set's manifests, which the program is typed against, and
/// `backtracking` the live `[regex] backtracking`.
fn front_end_looking(
    path: &std::path::Path,
    extensions: Vec<nvs_ext::manifest::Manifest>,
    backtracking: nvs_types::Backtracking,
    looked: &mut Looked,
) -> Result<Checked, ExitCode> {
    front_end_in(
        SourceMap::new(),
        path,
        None,
        extensions,
        backtracking,
        nvs_hir::Asked::default(),
        Sink::Serve,
        config::Init::Never,
        Some(looked),
        None,
    )
}

/// Every path one front-end run looked at on disk, whatever it concluded.
///
/// `rule:config/an-edit-reaches-the-next-request-without-a-restart` checks all
/// of these, so an edit to any of them reaches the next compile.
#[derive(Debug, Default)]
pub(crate) struct Looked {
    /// Each file the run read, with the digest of the text it read and, in a
    /// map that keeps texts, the stamp that text was read at. The entry file
    /// is the first.
    read: Vec<(
        std::path::PathBuf,
        nvs_config::cache::Digest,
        Option<nvs_diagnostics::Stamp>,
    )>,
    /// Each path it looked for and found nothing at: a `require` target that was
    /// not there, and the entry file itself when it could not be read.
    missed: Vec<std::path::PathBuf>,
    /// The `autoload` probe trace, in probe order, misses included
    /// (`rule:packaging/autoload-probes-fold-into-the-cache-key`). Empty when
    /// the run stopped before the graph walk.
    probed: Vec<std::path::PathBuf>,
    /// Every path a `@see` file target or an `@example` looked for, whether a file was there or
    /// not (`nvs_hir::doc_targets::DocTargets::reads`). A tag's verdict reads that file, so the
    /// manifest and the server's trace read each path again.
    docs: Vec<std::path::PathBuf>,
    /// Every directory a discovery scan listed, with the names it held — a
    /// glob's base and every directory a `Core\Program::classes` scan walked.
    listed: Vec<nvs_hir::autoload::Listing>,
    /// Every path a `require` target, an `autoload` root or a probe resolved through a link. The
    /// links inside a listed directory are in [`Self::listed`]. [`Self::links`] gives both.
    linked: Vec<nvs_diagnostics::Link>,
    /// Under `[opcache] incremental`, the parses and checked outputs of this
    /// program's last compile, which the run reuses where a file's text and
    /// key did not move. The run loads every file at the id its last parse
    /// had, and leaves the session here for the caller to keep.
    pub(crate) session: Option<nvs_lsp::Session>,
    /// The canonical path of every file other programs that share `session`
    /// read. The run's settle keeps them, so it frees only the files no
    /// program reads.
    others: std::collections::HashSet<std::path::PathBuf>,
    /// The canonical path of every file the run's program read, filled where
    /// it has a session.
    pub(crate) program: std::collections::HashSet<std::path::PathBuf>,
    /// How many files' bodies the run checked: every file without a session,
    /// and only the files whose key moved with one.
    pub(crate) checked: usize,
    /// The session's hash of every row of the program after its check, which
    /// each file's lowering reads besides its own text. `None` without a session.
    pub(crate) rows: Option<[u8; 32]>,
    /// The store whose records seed `session` before the check, and which keeps
    /// the record of each file the check checked again. `None` keeps no record.
    /// A front end that reads the configuration places it itself.
    pub(crate) store: Option<cache::Cache>,
    /// Where set, the run leaves its records in [`Self::records`] for the caller to write.
    /// A server writes them once the unit serves, so its swap waits on no disk write.
    pub(crate) defer_records: bool,
    /// Where set, the caller checks again with the same session (`nvs test --watch`), so
    /// the check keeps each walked output whole and the next pass checks only what changed.
    pub(crate) reused: bool,
    /// Where set, the caller marked in `session` every file that may have moved since the
    /// session's last run (`nvs test --watch`), so the run takes every other file's kept text
    /// and reads no file for it (`nvs_lsp::Session::map_marked`).
    pub(crate) marked: bool,
    /// Where set, the caller confirmed what each of these files holds since its
    /// last look (a server's round), so the run takes each kept text with that
    /// hash and reads and keeps every other file (`nvs_lsp::Session::map_confirmed`).
    pub(crate) confirmed: Option<std::sync::Arc<nvs_lsp::graph::Confirmed>>,
    /// Where set, the round that confirmed [`Self::confirmed`] found every probe, missed path
    /// and listed directory of the program as it was, so the run may take the program's kept
    /// walk ([`kept_walk`]).
    pub(crate) walk_may_hold: bool,
    /// The records a run with [`Self::defer_records`] set owes the store.
    pub(crate) records: Option<cache::record::Records>,
    /// Where set, the caller lowers only the files whose lowered part the store does not
    /// have under the file's lowering key, so the check decodes the expression facts of
    /// those files alone. The parts the store gave are left in [`Self::parts`].
    pub(crate) lowers_parts: bool,
    /// The lowering the caller's parts are keyed under (`back_end::Settings::lowers`): with
    /// the program's test code for `nvs test`, and placed per file for a development server,
    /// so the parts the check finds are the ones the lowering reads.
    pub(crate) lowers: cache::record::Lowers,
    /// Where set, the caller lowers nothing (`nvs build --compile`), so the check decodes no
    /// file's expression facts.
    pub(crate) lowers_nothing: bool,
    /// The lowered parts the check found in the store, with the key of each file. A file
    /// these hold had its facts skipped, so the lowering reads these and no other parts.
    pub(crate) parts: Option<cache::record::Found>,
}

impl Looked {
    /// A run that reuses `session`'s parses and checked outputs, which other
    /// programs share. `others` is every file those programs read.
    pub(crate) fn with_session(
        session: Option<nvs_lsp::Session>,
        others: std::collections::HashSet<std::path::PathBuf>,
    ) -> Self {
        Self {
            session,
            others,
            ..Self::default()
        }
    }

    /// Copies out of `map` and `autoload` what the run read, missed, probed and
    /// listed. The session keeps the ids `map` gave its files, and frees the
    /// parse and checked output of every file neither `map` nor another
    /// program loaded.
    fn take(&mut self, map: &mut SourceMap, autoload: Option<&nvs_hir::AutoloadMap>) {
        if let Some(session) = self.session.as_mut() {
            session.keep_pins(map);
            // Keyed as the session keys a file: by its canonical path.
            let program: std::collections::HashSet<std::path::PathBuf> = map
                .files()
                .filter_map(|file| Some(file.canonical()?.into_owned()))
                .collect();
            let others = &self.others;
            session.settled(|file| program.contains(file) || others.contains(file));
            self.program = program;
        }
        self.read = map
            .files()
            .filter_map(|file| {
                let digest = nvs_config::cache::Digest::from_bytes(file.text_hash());
                Some((file.path()?.to_path_buf(), digest, file.stamp()))
            })
            .collect();
        self.missed = map.missed().to_vec();
        // The caller sets the doc tags' reads once the walk gave them.
        self.docs.clear();
        self.probed = autoload.map_or_else(Vec::new, |map| map.probe_trace().probed().to_vec());
        self.listed = autoload.map_or_else(Vec::new, |map| map.probe_trace().listed().to_vec());
        self.linked = map.links().to_vec();
        if let Some(autoload) = autoload {
            self.linked
                .extend_from_slice(autoload.probe_trace().links());
        }
    }

    /// Every path the run resolved through a symbolic link or a junction. Whoever reuses the
    /// run's result checks that each one still leads to the same path.
    pub(crate) fn links(&self) -> impl Iterator<Item = &nvs_diagnostics::Link> {
        self.linked
            .iter()
            .chain(self.listed.iter().flat_map(|listing| &listing.links))
    }
}

/// [`front_end_granted`] over a map the caller prepared — empty for a file on
/// disk, or holding the one overlay [`Program::front_end`] registers for a
/// directory of programs.
///
/// `looked` is [`front_end_looking`]'s, filled at every way out after the entry
/// file was asked for.
///
/// `extensions` is the extension set a caller passing no `config` read for
/// itself ([`front_end_extended`]). A caller passing `config` gets the set that
/// configuration loads instead, read beside its grants ([`config::grants`]).
/// Either way the set's classes are declared before the walk and typed from
/// their manifests (`rule:packaging/extension-calls-are-statically-typed`).
///
/// **`survey` is `nvs check`'s, and lends a class file its program's
/// `autoload` map** (`rule:ide/an-autoloaded-file-borrows-its-programs-map`).
/// A file a program autoloads may not declare `autoload`, so checked as its
/// own entry point every autoloaded name in it is undeclared. When the walk
/// below found no declaration of the entry's own, and the walk or the type
/// phase after it reported an undeclared name, the `.nvs` files under `survey`
/// are searched in path order for the program that lends to this file
/// ([`nvs_hir::lenders::choose`]), and the walk and the type phase run again
/// with that program's declarations behind the file's own. A file that
/// declares its own map, or names nothing undeclared, is checked exactly once
/// and nothing is searched. A file no program lends to keeps the first
/// check's diagnostics. A file that declares no map and whose check still
/// reports an undeclared name gathers the other files of its test folder, the
/// files its lender read and the files their `require` chains read
/// ([`nvs_hir::lenders::Lent`]), and is checked once more with them behind the
/// borrowed map: the program `nvs test` compiles for it.
#[expect(
    clippy::too_many_arguments,
    reason = "one parameter per front-end question its four callers answer differently; a struct would be a second spelling of those callers"
)]
fn front_end_in(
    mut map: SourceMap,
    path: &std::path::Path,
    config: Option<&[std::path::PathBuf]>,
    extensions: Vec<nvs_ext::manifest::Manifest>,
    backtracking: nvs_types::Backtracking,
    asked: nvs_hir::Asked,
    sink: Sink,
    init: config::Init,
    looked: Option<&mut Looked>,
    survey: Option<&std::path::Path>,
) -> Result<Checked, ExitCode> {
    let _front = steps::start(steps::Step::Front);
    let mut looked = looked;
    // What a server's round confirmed, which decides whether the kept walk holds.
    let mut walk_confirmed = None;
    // A kept session's map loads each file at the id its kept parse and
    // checked output name. A caller that started from the session's map
    // already, as a directory of programs does, keeps what it put in it.
    if !map.is_pinned()
        && let Some(looked) = looked.as_deref_mut()
        && let Some(session) = looked.session.as_mut()
    {
        map = if let Some(confirmed) = looked.confirmed.take() {
            walk_confirmed = Some(std::sync::Arc::clone(&confirmed));
            session.map_confirmed(confirmed)
        } else if looked.marked {
            session.map_marked()
        } else {
            session.map()
        };
    }
    let mut id = match map.load(path) {
        Ok(id) => id,
        Err(err) => {
            report_unreadable(path, &err, sink);
            if let Some(looked) = looked {
                looked.take(&mut map, None);
            }
            return Err(ExitCode::FAILURE);
        }
    };

    // Read after the entry file and before anything is parsed: a missing program
    // is still "could not read", and a broken `nvs.toml` is the configuration
    // error rather than the first thing the parser noticed.
    // An entry that loaded but is not on disk is a directory's program
    // ([`Program::entry_in`]), and its tree folds for that directory, as
    // [`Program::configured`] folds it for `nvs test`.
    let configured = match path.parent() {
        Some(dir) if !path.exists() => dir,
        _ => path,
    };
    // A `config` list reads `[regex] backtracking` from the same tree as the grants. Without
    // one, the caller read the tree and passed the policy in.
    let mark = phases::start();
    let (grants, extensions, backtracking, tree) = match config {
        Some(config) => config::grants(config, configured, init)?,
        None => (None, extensions, backtracking, None),
    };
    mark.end(phases::Phase::Configuration);
    // The store the tree places is opened on its own, since opening it checks
    // the owner of its folder.
    let mark = phases::start();
    let store = tree
        .as_ref()
        .and_then(|tree| cache::from_config(&tree.config))
        .or_else(|| looked.as_deref_mut().and_then(|l| l.store.take()));
    drop(tree);
    mark.end(phases::Phase::Store);
    let mark = phases::start();
    let extensions = extensions::with_built_in(extensions);
    let classes = nvs_types::ext_lib::hir_classes(&extensions);
    mark.end(phases::Phase::BuiltIn);

    let mark = phases::start();
    // A debug build builds the `Core` signature base here, so the phase count
    // names it. The first check builds it otherwise, at the same cost.
    #[cfg(debug_assertions)]
    nvs_types::core_lib::build_base();
    let core = nvs_stdlib::registry::link_targets();
    let closed = nvs_stdlib::registry::closed_interfaces();
    let sealed = nvs_stdlib::registry::sealed_classes();
    let imports = nvs_types::core_lib::importable();
    let roster = nvs_hir::CoreRoster::Names {
        links: &core,
        closed: &closed,
        sealed: &sealed,
        imports: &imports,
    };
    mark.end(phases::Phase::Core);

    // A server's compile takes the program's kept walk, grant table and packages where
    // they hold ([`kept_walk`]), and keeps its own clean walk for the next compile.
    let walk_inputs = kept_walk::inputs(asked, &extensions);
    let entry_key = map.file(id).canonical().map(std::borrow::Cow::into_owned);
    let keeps_walk = walk_confirmed.is_some()
        && entry_key.is_some()
        && looked.as_deref().is_some_and(|l| l.session.is_some());
    let mut held = None;
    if let (Some(confirmed), Some(entry_key), Some(l)) = (
        walk_confirmed.as_ref(),
        entry_key.as_deref(),
        looked.as_deref_mut(),
    ) && l.walk_may_hold
        && let Some(session) = l.session.as_mut()
    {
        let _take = steps::start(steps::Step::Take);
        match kept_walk::take(
            session,
            (entry_key, id),
            &mut map,
            confirmed,
            walk_inputs,
            roster,
            asked.strict_docs,
        ) {
            kept_walk::Took::Held(kept) => held = Some(kept),
            kept_walk::Took::Missed => {}
            kept_walk::Took::Spoiled => {
                map = session.map_confirmed(std::sync::Arc::clone(confirmed));
                id = match map.load(path) {
                    Ok(id) => id,
                    Err(err) => {
                        report_unreadable(path, &err, sink);
                        l.take(&mut map, None);
                        return Err(ExitCode::FAILURE);
                    }
                };
            }
        }
    }
    // `rule:security/grants-are-keyed-on-a-namespace`'s table, from the nearest
    // `package.toml` at or above the entry. The walk starts at the entry and not
    // the working directory: a run started from another directory would
    // otherwise read no table, and every package would hold the application's
    // authority. Absolute, so a relative entry still walks above the working
    // directory.
    let mark = phases::start();
    let start = std::path::absolute(configured).unwrap_or_else(|_| configured.to_path_buf());
    let read = match &held {
        Some(kept) => Ok(kept.grants.clone()),
        None => steps::timed(steps::Step::Grants, || {
            nvs_config::grants::Grants::read(&start, &mut map)
        }),
    };
    let mut namespace_grants = match read {
        Ok(read) => read,
        Err(refused) => {
            let mut diags = Diagnostics::new();
            diags.report(refused);
            emit_diagnostics(&mut diags, &map, sink);
            if let Some(looked) = looked {
                looked.take(&mut map, None);
            }
            return Err(ExitCode::FAILURE);
        }
    };
    mark.end(phases::Phase::Grants);
    // The grant table before the packages fill it, which a kept walk keeps.
    let grants_read = (keeps_walk && held.is_none()).then(|| namespace_grants.clone());
    // The kept walk this run took, while its result is lent to the check, and the parts
    // of a fresh clean walk a kept one is made of.
    let mut reused: Option<Box<nvs_lsp::graph::KeptResolution>>;
    let mut fresh: Option<kept_walk::Fresh> = None;
    let plain = nvs_hir::lenders::is_plain(map.file(id).text());
    let mut lent: Option<nvs_hir::lenders::Lender> = None;
    // The other files of a plain file's test folder, by the names they declare.
    let mut siblings = nvs_hir::lenders::Lent::default();
    // Whether the search for a lender ran, whether the siblings were gathered,
    // and the folder a search that found no lender searched.
    let mut looked_for_lender = false;
    let mut gathered = false;
    let mut searched_root: Option<std::path::PathBuf> = None;
    let mut checked;
    // The records the check decoded, summed over both checks of a lent run.
    let mut records = 0;
    // The files whose expression facts the check decoded, summed the same way.
    let mut facts = 0;
    let lowers_parts = looked.as_deref().is_some_and(|looked| looked.lowers_parts);
    let lowers_nothing = looked
        .as_deref()
        .is_some_and(|looked| looked.lowers_nothing);
    let lowers = looked
        .as_deref()
        .map_or_else(Default::default, |looked| looked.lowers);
    // The session's hash of every row, read after this run's check: what each
    // file's lowering reads besides its own text.
    let mut rows;
    // `nvs check`'s copy and form warnings, which come from the lowered program: the check parts
    // the store has for it (`back_end::lower_for_check`).
    let warns = matches!(sink, Sink::Check { .. } | Sink::Fix);
    let mut check_parts: Option<cache::record::Found>;
    let (mut diags, module, loaded, autoload, mut interner, mut exprs, enums, layouts) = loop {
        check_parts = None;
        let borrowed = lent
            .as_ref()
            .map_or(&[][..], nvs_hir::lenders::Lender::sites);
        let mark = phases::start();
        let (mut diags, module, loaded, autoload, packages) = if let Some(mut kept) = held.take() {
            let module = std::mem::take(&mut kept.walk.module);
            let loaded = std::mem::take(&mut kept.walk.loaded);
            let autoload = std::mem::take(&mut kept.walk.autoload);
            let packages = kept.packages.clone();
            reused = Some(kept);
            (Diagnostics::new(), module, loaded, autoload, packages)
        } else {
            reused = None;
            let keeps = keeps_walk && borrowed.is_empty() && siblings.is_empty();
            let session = looked.as_deref_mut().and_then(|l| l.session.as_mut());
            let (mut diags, module, loaded, autoload, shapes) =
                steps::timed(steps::Step::Resolve, || {
                    resolve_entry(
                        &mut map,
                        id,
                        roster,
                        (asked, keeps),
                        borrowed,
                        &siblings,
                        &classes,
                        session,
                    )
                });
            // `rule:packaging/a-package-file-stays-under-its-declared-prefix` and
            // `rule:packaging/a-package-cannot-reach-its-host`, over every file the walk loaded.
            // Each package's `optional` list goes into the grant table's digest, because an
            // ungranted optional capability compiles to a guard.
            let packages = steps::timed(steps::Step::Package, || {
                nvs_types::package::check(id, &loaded, &autoload, &mut map, &mut diags)
            });
            // Only a walk whose diagnostics grew by nothing is kept.
            fresh = shapes
                .filter(|_| diags.is_empty())
                .map(|shapes| kept_walk::Fresh::new(shapes, &map, packages.clone()));
            (diags, module, loaded, autoload, packages)
        };
        namespace_grants.set_optional(
            packages
                .all()
                .iter()
                .map(|package| (package.name().to_owned(), package.optional().to_vec())),
        );
        // A read of a file in a package's own set compiles with no grant, so the sets are in
        // the digest too.
        namespace_grants.set_files(
            packages
                .all()
                .iter()
                .map(|package| (package.name().to_owned(), package.files().to_vec())),
        );
        // Each loaded package's `[[restrict]]` entries, so an edited entry is a cache miss
        // (`rule:packaging/a-restriction-limits-where-a-declaration-is-used`).
        namespace_grants.set_restrictions(
            packages
                .all()
                .iter()
                .flat_map(|package| package.restrictions().iter().cloned()),
        );
        mark.end(phases::Phase::Collection);

        let mark = phases::start();
        let mut exprs = nvs_types::ExprTypeTable::new();
        // The one edge only the walk above knows — which file each written
        // `require` resolved to — carried across to `nvs-ir`, which calls that
        // file's script frame at the site. This function is where both phases
        // are in hand; see `ExprTypeTable::record_require_target` for why it
        // rides in that table rather than in a second argument to
        // `lower_program`.
        for file in &loaded {
            for &(span, target) in &file.requires {
                exprs.record_require_target(span, map.file(target));
            }
        }
        let files: Vec<nvs_types::ProgramFile<'_>> = loaded
            .iter()
            .map(|file| nvs_types::ProgramFile {
                src: map.file(file.id),
                stmts: &file.stmts,
            })
            .collect();
        // A run that writes its records as soon as its check ends keeps each walked file's
        // record from the walk, so no file's facts are live twice while the check walks. A
        // server defers its records and keeps the session for its next reload, so it keeps
        // each output whole, as a watched run does for its next pass.
        // A one-shot run with no store writes no record, and nothing reads its walked outputs
        // after the check, so the cache keeps no copy of them.
        let one_shot = !looked
            .as_deref()
            .is_some_and(|l| l.defer_records || l.reused);
        let keeps_records = store.is_some() && one_shot;
        let session = looked.as_deref_mut().and_then(|l| l.session.as_mut());
        let (enums, interner) = if let Some(session) = session {
            session.keep_records(keeps_records);
            session.drop_walked(store.is_none() && one_shot);
            // A kept session checks the bodies whose key moved and folds every
            // other file's kept output, and the result is the whole check's.
            let sources: Vec<&nvs_diagnostics::SourceFile> =
                files.iter().map(|file| file.src).collect();
            let front = nvs_lsp::records::Front::new(
                nvs_lsp::records::front(
                    &nvs_lsp::records::extensions(&extensions),
                    namespace_grants.restrictions().digest(),
                ),
                sources.iter().map(|src| src.id()),
                Some(&packages),
                Some(&module.features),
            );
            if let Some(store) = &store {
                steps::timed(steps::Step::Seed, || {
                    cache::record::seed(session, store, &sources, &front);
                });
            }
            // A record is decoded only where the check keeps its output, and the count says so.
            let decoded = session.decoded();
            let facts_before = session.facts_decoded();
            let walked = session.walked();
            // A caller that lowers only the files whose lowered part the store lacks needs
            // only those files' expression facts. The parts are found once the rows hash is
            // known, inside the check, and the lowering reads the same parts.
            let mut found = None;
            let canonical: Vec<Option<std::path::PathBuf>> = if lowers_parts || warns {
                files
                    .iter()
                    .map(|file| cache::record::part_path(file.src, &extensions))
                    .collect()
            } else {
                Vec::new()
            };
            let mut wanted = |rows: &[u8; 32]| {
                // `nvs build --compile` lowers nothing, so it needs no file's facts.
                if lowers_nothing {
                    return Some(rustc_hash::FxHashSet::default());
                }
                let store = store.as_ref()?;
                // `nvs check` lowers only for its copy and form warnings, and only the files whose
                // check part the store lacks. Where it has no part, every file is lowered.
                if warns {
                    check_parts = cache::record::Found::load(
                        *rows,
                        store,
                        &namespace_grants,
                        &files,
                        &canonical,
                        cache::record::Lowers::Check,
                    );
                    return check_parts.as_ref().map(|parts| parts.wanted(&files));
                }
                if !lowers_parts {
                    return None;
                }
                let parts = cache::record::Found::load(
                    *rows,
                    store,
                    &namespace_grants,
                    &files,
                    &canonical,
                    lowers,
                )?;
                let wanted = parts.wanted(&files);
                found = Some(parts);
                Some(wanted)
            };
            // A run that keeps its records writes each one as its file's walk ends, so no two
            // records are live at once. A server collects them for its reload to write.
            let mut put = |key: [u8; 32], payload: Vec<u8>| {
                if let Some(store) = &store {
                    cache::record::write(store, &key, &payload);
                }
            };
            let writer = keeps_records.then_some(nvs_lsp::graph::RecordWriter {
                front: &front,
                put: &mut put,
            });
            let fold = steps::start(steps::Step::Fold);
            let enums = session.check_wanting(
                &sources,
                &front,
                &module.graph,
                &mut wanted,
                writer,
                |bodies, kept, interner, sink| {
                    let _check = steps::start(steps::Step::Check);
                    nvs_types::check::check_program_partial(
                        &files,
                        &module,
                        grants.as_ref(),
                        backtracking,
                        &namespace_grants,
                        Some(&packages),
                        &extensions,
                        bodies,
                        &rustc_hash::FxHashSet::default(),
                        kept,
                        interner,
                        &mut exprs,
                        &mut diags,
                        sink,
                    )
                },
            );
            drop(fold);
            let records_step = steps::start(steps::Step::Records);
            checked = session.walked() - walked;
            records += session.decoded() - decoded;
            facts += session.facts_decoded() - facts_before;
            // A run that keeps its records wrote each one during the walk.
            let records = match store.as_ref() {
                Some(_) if keeps_records => None,
                Some(store) => cache::record::prepare(session, store, &sources, &front),
                None => None,
            };
            // The outputs of the records the walk wrote have no facts, so they are not held
            // through the lowering.
            session.forget_kept_records();
            rows = session.rows();
            drop(records_step);
            let interner = session.shared_interner();
            if let Some(looked) = looked.as_deref_mut() {
                looked.parts = found;
            }
            match looked.as_deref_mut() {
                Some(looked) if looked.defer_records => looked.records = records,
                _ => records.into_iter().for_each(cache::record::Records::write),
            }
            (enums, interner)
        } else {
            let mut interner = nvs_types::TypeInterner::new();
            let _check = steps::start(steps::Step::Check);
            let enums = nvs_types::check::check_program_loaded(
                &files,
                &module,
                grants.as_ref(),
                backtracking,
                &namespace_grants,
                Some(&packages),
                &extensions,
                &mut interner,
                &mut exprs,
                &mut diags,
            );
            checked = files.len();
            rows = None;
            (enums, std::sync::Arc::new(interner))
        };
        mark.end(phases::Phase::Check);

        // Both phases report an undeclared name: name resolution for a `use`,
        // an `extends` or the left of `::`, the type phase for a written type,
        // `new` and `::class`. So the search is decided once both have run.
        // A name a map could declare starts the search for the lender. An
        // undeclared name of a file that declares no map then gathers the
        // other files of its test folder, the program `nvs test` compiles for
        // it, and checks again.
        let mut again = false;
        if !looked_for_lender
            && let Some(root) = survey
            && autoload.sites().is_empty()
            && diags.iter().any(nvs_hir::lenders::a_map_could_declare)
        {
            looked_for_lender = true;
            let root = nvs_hir::lenders::project_root(root, path);
            lent = nvs_hir::lenders::first_lender(&root, path, plain);
            again = lent.is_some();
            searched_root = Some(root);
        }
        if !again
            && !gathered
            && autoload.sites().is_empty()
            && let Some(root) = survey
            && diags.iter().any(nvs_hir::lenders::a_sibling_could_declare)
        {
            gathered = true;
            let root = nvs_hir::lenders::project_root(root, path);
            if !looked_for_lender {
                looked_for_lender = true;
                lent = nvs_hir::lenders::first_lender(&root, path, plain);
                again = lent.is_some();
            }
            siblings = nvs_hir::lenders::Lent::gather(&root, path, lent.as_ref());
            again |= !siblings.is_empty();
        }
        if again {
            drop(files);
            // The next check starts from a new map, with the text the first
            // one read.
            let mut fresh = SourceMap::new();
            id = fresh.adopt(map.file(id));
            map = fresh;
            continue;
        }
        // The search found no program, so the folder it searched may be the
        // wrong one. The first unresolved name says which it was.
        if lent.is_none()
            && let Some(root) = &searched_root
            && let Some(first) = diags
                .iter_mut()
                .find(|d| nvs_hir::lenders::a_map_could_declare(d))
        {
            first.notes.push(searched_note(root));
        }

        let mark = phases::start();
        let layouts = (!diags.has_errors()).then(|| {
            steps::timed(steps::Step::Layout, || {
                // A kept session lays out only the classes whose rosters or chain moved.
                let session = looked.as_deref_mut().and_then(|l| l.session.as_mut());
                match (session, entry_key.as_deref()) {
                    (Some(session), Some(entry)) => {
                        session.class_layouts(entry, &files, &module.graph)
                    }
                    _ => std::sync::Arc::new(nvs_types::build_class_layouts(&files, &module.graph)),
                }
            })
        });
        mark.end(phases::Phase::Check);
        drop(files);
        break (
            diags, module, loaded, autoload, interner, exprs, enums, layouts,
        );
    };

    if let Some(looked) = looked.as_deref_mut() {
        looked.take(&mut map, Some(&autoload));
        looked.docs = module.doc_targets.reads().to_vec();
        looked.checked = checked;
        looked.rows = rows;
    }
    // `nvs check`'s alone (`rule:statements/an-unused-use-is-a-warning`): a
    // program that runs prints nothing about a line it never needed. A file
    // under `vendor` is not the project's to change, so it is not reported.
    if matches!(sink, Sink::Check { .. } | Sink::Fix) {
        let owned = loaded
            .iter()
            .filter(|file| !map.file(file.id).path().is_some_and(check::vendored));
        let unused = nvs_lsp::diagnostics::unused_uses(&map, owned, &loaded, &module);
        diags.extend(unused);
    }
    // `nvs check`'s too: the copies an easy edit removes
    // (`rule:types/a-replaced-value-is-changed-in-place`), and the forms only
    // an edit can make faster and the same value read twice
    // (`rule:expressions/a-cheaper-form-with-the-same-result-is-compiled-or-named`).
    // They come from the ownership pass's, the forms pass's and the rereads' own tables, so
    // they are the rows `nvs run`'s lowering gives. With a store, the check lowers each file
    // whose check part the store lacks and links the others (`back_end::lower_for_check`).
    // With none, it lowers one file at a time. Before the secret literals are concealed, so a
    // warning's snippet hides them too. `nvs check --fix` takes the forms' infos alone: each fix
    // gives the same result, and the warnings' fixes are a person's choice.
    let mut lowered_for_warnings = None;
    if warns && let Some(layouts) = &layouts {
        let files: Vec<_> = loaded
            .iter()
            .map(|file| nvs_types::ProgramFile {
                src: map.file(file.id),
                stmts: &file.stmts,
            })
            .collect();
        // Every file's part path, where the store keeps parts for this program.
        let part_files: Option<Vec<(nvs_diagnostics::SourceId, std::path::PathBuf)>> =
            store.as_ref().and(rows).and_then(|_| {
                files
                    .iter()
                    .map(|file| {
                        Some((
                            file.src.id(),
                            cache::record::part_path(file.src, &extensions)?,
                        ))
                    })
                    .collect()
            });
        let program =
            if cfg!(debug_assertions) && std::env::var_os("NOVIS_CHECK_LOWERS_WHOLE").is_some() {
                // A debug build under `NOVIS_CHECK_LOWERS_WHOLE` lowers the whole program and keeps
                // nothing, so a test can compare the two.
                lowered_for_warnings = Some(loaded.len());
                nvs_ir::lower::Warned::of_program(&back_end::lower_files(
                    &files,
                    &back_end::Tables {
                        exprs: &exprs,
                        interner: &interner,
                        enums: &enums,
                        layouts,
                    },
                    nvs_ir::lower::Tests::Omit,
                ))
            } else if let (Some(store), Some(rows), Some(part_files)) =
                (store.as_ref(), rows, part_files)
            {
                let texts = cache::unit_digests(&files);
                let canonical: Vec<Option<std::path::PathBuf>> = part_files
                    .iter()
                    .map(|(_, path)| Some(path.clone()))
                    .collect();
                let keys = cache::record::lowering_keys(
                    rows,
                    store.env(),
                    &namespace_grants,
                    &files,
                    &texts,
                    &canonical,
                    cache::record::Lowers::Check,
                );
                drop((texts, canonical));
                let parts = back_end::CheckParts {
                    cache: store,
                    keys,
                    files: part_files,
                    found: check_parts.take(),
                };
                let session = looked.as_mut().and_then(|l| l.session.as_mut());
                let lowered = back_end::lower_for_check(
                    &files,
                    &mut exprs,
                    &mut interner,
                    &enums,
                    layouts,
                    parts,
                    |exprs, interner| {
                        let Some(session) = session else {
                            return Ok(());
                        };
                        let sources: Vec<&nvs_diagnostics::SourceFile> =
                            files.iter().map(|file| file.src).collect();
                        facts += fold_pending_facts(session, &sources, exprs, interner)
                            .ok_or_else(|| "a stored check record did not decode".to_owned())?;
                        Ok(())
                    },
                );
                match lowered {
                    Ok((program, count)) => {
                        lowered_for_warnings = Some(count);
                        program
                    }
                    Err(message) => {
                        report_internal(message);
                        return Err(ExitCode::FAILURE);
                    }
                }
            } else {
                // With no store, nothing is written, so a whole lowering gains nothing: the check
                // holds one file's IR at a time (`nvs_ir::lower::warnings_by_file`).
                lowered_for_warnings = Some(loaded.len());
                nvs_ir::lower::warnings_by_file(
                    nvs_ir::lower::ENTRY_SCRIPT_LABEL,
                    &files,
                    &exprs,
                    &interner,
                    &enums,
                    layouts,
                )
            };
        drop(files);
        let mut rest = nvs_ir::rereads::warnings(&program.rereads);
        rest.extend(nvs_ir::hand_cuts::warnings(&program.hand_cuts));
        let warned_copies = nvs_ir::copies::warnings(&program.copies, &map);
        let forms = nvs_ir::forms::warnings(&program.forms);
        drop(program);
        let copies: Vec<_> = if matches!(sink, Sink::Fix) {
            forms
                .into_iter()
                .filter(|form| form.severity == nvs_diagnostics::Severity::Info)
                .collect()
        } else {
            let mut copies = warned_copies;
            copies.extend(forms);
            copies.extend(rest);
            copies
        };
        diags.extend(copies.into_iter().filter(|warning| {
            warning
                .primary_span()
                .and_then(|span| map.get(span.file))
                .is_none_or(|file| !file.path().is_some_and(check::vendored))
        }));
    }
    // Each file's spans are a row its check computed from its own output, so a file whose
    // per-span facts are not decoded still conceals its secrets. Every snippet the map renders
    // hides them: a warning's, and a runtime error's after the program runs.
    map.conceal(exprs.concealed().iter().copied());
    let Some(layouts) = layouts else {
        autoload.note_searched_roots(
            &mut diags,
            path.parent()
                .filter(|dir| !dir.as_os_str().is_empty())
                .unwrap_or_else(|| std::path::Path::new(".")),
        );
        nvs_types::moved::note_moves(&mut diags, &map);
        emit_diagnostics(&mut diags, &map, sink);
        return Err(ExitCode::FAILURE);
    };
    let warnings = diags.iter().cloned().collect();
    emit_diagnostics(&mut diags, &map, sink);
    let names = module.symbols.len() + module.imports.len();
    // The walk goes back to the session for the next compile of this entry.
    let kept = match (reused, fresh) {
        (Some(mut kept), _) => {
            kept.walk.module = module;
            kept.walk.loaded.clone_from(&loaded);
            kept.walk.autoload = autoload.clone();
            Some(kept)
        }
        (None, Some(mut fresh)) => grants_read.map(|grants| {
            let walk =
                nvs_hir::KeptWalk::new(module, loaded.clone(), autoload.clone(), fresh.shapes());
            Box::new(fresh.kept(walk, walk_inputs, grants))
        }),
        (None, None) => None,
    };
    if let (Some(kept), Some(entry_key), Some(session)) =
        (kept, entry_key, looked.and_then(|l| l.session.as_mut()))
    {
        session.keep_resolution(entry_key, *kept);
    }

    Ok(Checked {
        map,
        id,
        files: loaded,
        interner,
        exprs,
        enums,
        layouts,
        autoload,
        names,
        checked,
        records,
        facts,
        lowered: lowered_for_warnings,
        grants: namespace_grants,
        extensions,
        request: None,
        directory: false,
        warnings,
    })
}

/// Parses the entry `id` and walks its `require`/`autoload` graph, with
/// `borrowed` behind the entry's own `autoload` declarations, the files of
/// `lent` behind both, and the classes of the loaded extension set,
/// `extensions`, declared ahead of it.
///
/// Every other file's parse and `check_declarations` happen inside the walk,
/// as each `require` target is discovered; only the entry point is this
/// function's to parse.
///
/// With `shapes` set, it also gives each file's [`nvs_hir::WalkShape`], which a
/// kept walk keeps ([`kept_walk`]).
#[expect(
    clippy::too_many_arguments,
    reason = "one parameter per input of the walk `resolve_program_linted` takes, which it passes on"
)]
fn resolve_entry(
    map: &mut SourceMap,
    id: nvs_diagnostics::SourceId,
    core: nvs_hir::CoreRoster<'_>,
    (asked, shapes): (nvs_hir::Asked, bool),
    borrowed: &[nvs_hir::autoload::Site],
    lent: &nvs_hir::lenders::Lent,
    extensions: &[nvs_hir::ExtensionClass],
    session: Option<&mut nvs_lsp::Session>,
) -> (
    Diagnostics,
    nvs_hir::Module,
    Vec<nvs_hir::Loaded>,
    nvs_hir::AutoloadMap,
    Option<nvs_hir::Shapes>,
) {
    nvs_diagnostics::work::count(nvs_diagnostics::work::Kind::Entries);
    let mut diags = Diagnostics::new();
    // A kept session parses a file only when its text moved, and reports a
    // kept parse's diagnostics again.
    let (stmts, parses) = match session {
        Some(session) => (
            session.parse_entry(map.file(id), &mut diags),
            Some(session.parses()),
        ),
        None => {
            let stmts = parse_file(map.file(id), &mut diags);
            check_declarations(&stmts, map.file(id), &mut diags);
            (std::sync::Arc::new(stmts), None)
        }
    };
    if shapes {
        let (module, loaded, autoload, shapes) = nvs_hir::resolve_program_kept(
            id, stmts, map, core, &mut diags, asked, borrowed, lent, extensions, parses,
        );
        return (diags, module, loaded, autoload, Some(shapes));
    }
    let (module, loaded, autoload) = nvs_hir::resolve_program_linted(
        id, stmts, map, core, &mut diags, asked, borrowed, lent, extensions, parses,
    );
    (diags, module, loaded, autoload, None)
}

/// The note on the first unresolved name when the search for a program that
/// lends the checked file its `autoload` map found none: the folder searched,
/// shown absolute, the folders the search skips, and the option that names
/// another one.
fn searched_note(root: &std::path::Path) -> String {
    let shown = std::path::absolute(root).unwrap_or_else(|_| root.to_path_buf());
    format!(
        "no program in `{}` gives this file an `autoload` map. \
         The search skips the folders that `.gitignore` names, except the folder of this file. \
         To search another folder, run `nvs check --root <folder>`.",
        nvs_diagnostics::plain_path(&shown).display()
    )
}

/// `nvs check`, and with `--autoload-map` also `rule:programs/autoload`'s last sentence:
/// the resolved prefix → folders map, what a glob passed over and which
/// folders are missing.
///
/// The map is printed only when the check succeeded, because a program that
/// does not resolve has not necessarily finished building one — the walk
/// stops probing the moment the `require` graph is in doubt, and printing a
/// partial map beside a wall of errors would be read as the whole of it.
/// Paths are shown relative to the entry point's own directory, which is what
/// the entry point's own `autoload` literals resolve against
/// (`rule:programs/autoload`: a path resolves relative to the file that declares it).
///
/// This is the one front end that reads the configuration
/// ([`front_end_granted`]), so `nvs check` answers `rule:core-classes/db-compile-time-query-checking`'s question
/// about a literal `Core\Db::open` host and reports a `nvs.toml` that does not
/// resolve as the configuration error it is.
///
/// `--strict-docs` is `rule:tooling/strict-docs`'s opt-in lint, and it is
/// `check`'s alone for the same reason the grant question is: it is an audit of
/// what a package publishes, not a condition on running one. It rides in the
/// walk that already resolves a doc comment's tags
/// (`nvs_hir::members::check_documented`), so it reaches every file the program
/// loaded rather than the entry point alone.
///
/// `--json` swaps the rendering and nothing else — the same records, in the
/// same order, on standard output as [`check`]'s document, and the success
/// line dropped because an empty `diagnostics` array already says what "no
/// errors" says. What does *not* produce a document is a failure to read the
/// entry file or to resolve the configuration: neither is a diagnostic, both
/// say so on standard error, and `nvs ast --json` answers them the same way.
///
/// `--todos`, `--deny` and `--fix` are `rule:tooling/a-todo-is-a-comment-the-tools-list`'s.
/// The todos are listed after the diagnostics, on standard output, in path and
/// line order ([`check::todos`]). `--deny` changes the exit status and nothing
/// that is printed. `--fix` runs the front end silently ([`Sink::Fix`]) and
/// writes each pass's safe edits ([`check::safe_edits`]) until a pass has none
/// or [`FIX_PASSES`] have run, says how many it made, and then checks the
/// program once more the ordinary way, so what it prints is what is left.
///
/// A directory is checked as the one program `nvs test` runs for it
/// ([`Program::Directory`], `rule:testing/a-directory-of-programs-is-one-test-program`):
/// an entry that exists only in memory requires every `.nvs` file under it
/// that no other one requires, so the two commands agree on what the
/// directory is. `--autoload-map` renders its paths from the directory.
fn run_check(
    config: &[std::path::PathBuf],
    path: &std::path::Path,
    flags: &CheckFlags,
    init: config::Init,
) -> ExitCode {
    if let Some(root) = &flags.root
        && !root.is_dir()
    {
        eprintln!("error: {}: `--root` needs a folder", root.display());
        return ExitCode::FAILURE;
    }
    let survey = survey_root(flags.root.as_deref(), config);
    let directory = if path.is_dir() {
        match Program::named_by(path) {
            Ok(Some(Program::Directory { dir, files })) => Some((dir, files)),
            Ok(_) => {
                eprintln!(
                    "error: {}: this directory has no `.nvs` file",
                    path.display()
                );
                return ExitCode::FAILURE;
            }
            Err(message) => {
                eprintln!("error: {message}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        None
    };
    // Each front end keeps a session the store's records seed, as a file's does
    // ([`front_end_granted`]), and the directory's generated entry is an overlay on
    // top of the session's map, as [`Program::front_end`] puts it, so a file whose
    // recorded reads did not move is not checked again. A front end after `--fix`
    // wrote files finds the entry again and reads them again.
    let front = |sink: Sink| match &directory {
        Some((dir, files)) => {
            let mut looked = Looked::with_session(
                Some(nvs_lsp::Session::lean()),
                std::collections::HashSet::new(),
            );
            let start = looked
                .session
                .as_mut()
                .map_or_else(SourceMap::new, nvs_lsp::Session::map);
            let parses = looked.session.as_mut().map(nvs_lsp::Session::parses);
            let (entry, text, mut map) = Program::entry_in(dir, files, start, parses);
            map.overlay(&entry, &text);
            front_end_in(
                map,
                &entry,
                Some(config),
                Vec::new(),
                nvs_types::Backtracking::Allow,
                nvs_hir::Asked {
                    strict_docs: flags.strict_docs,
                    scan: false,
                },
                sink,
                init,
                Some(&mut looked),
                Some(&survey),
            )
        }
        None => front_end_granted(
            path,
            Some(config),
            flags.strict_docs,
            sink,
            init,
            Some(&survey),
        ),
    };
    if flags.fix {
        let (mut made, mut files) = (0, std::collections::BTreeSet::new());
        for _ in 0..FIX_PASSES {
            let _ = front(Sink::Fix);
            let mut wrote = 0;
            for file in check::take().edits {
                match check::apply(&file) {
                    Ok(0) => {}
                    Ok(n) => {
                        wrote += n;
                        files.insert(file.path);
                    }
                    Err(err) => {
                        eprintln!("error: could not write {}: {err}", file.path.display());
                        return ExitCode::FAILURE;
                    }
                }
            }
            if wrote == 0 {
                break;
            }
            made += wrote;
        }
        println!(
            "made {made} {} in {} {}",
            if made == 1 { "edit" } else { "edits" },
            files.len(),
            if files.len() == 1 { "file" } else { "files" },
        );
    }
    let sink = Sink::Check {
        json: flags.json,
        list_todos: flags.todos,
        read_todos: flags.deny.contains(&check::Deny::Todo),
    };
    match front(sink) {
        Ok(checked) => {
            if flags.count {
                eprintln!("{}", checked.count_line(None));
            }
            steps::print(&path.display());
            if flags.autoload_map {
                let base = match path.parent() {
                    _ if directory.is_some() => path,
                    Some(dir) if !dir.as_os_str().is_empty() => dir,
                    _ => std::path::Path::new("."),
                };
                print!("{}", checked.autoload.render(base));
            } else if !flags.json {
                println!("no errors");
            }
            let found = check::take();
            let denied = flags.deny.iter().any(|kind| match kind {
                check::Deny::Deprecated => found.deprecated,
                check::Deny::Todo => found.todo,
            });
            if denied {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(code) => code,
    }
}

/// How many times `nvs check --fix` checks and writes before it stops. A fix
/// whose result carries the same fix again would otherwise never stop.
const FIX_PASSES: usize = 16;

/// What `nvs check` was asked for besides the file.
struct CheckFlags {
    json: bool,
    autoload_map: bool,
    strict_docs: bool,
    count: bool,
    todos: bool,
    deny: Vec<check::Deny>,
    fix: bool,
    root: Option<PathBuf>,
}

/// The tree `nvs check` searches for a program that lends the checked file its
/// `autoload` map: `--root` when given, else the directory of the first
/// `--config` file, else the working directory (`.`), where the `nvs.toml`
/// that applies is found.
fn survey_root(
    root: Option<&std::path::Path>,
    config: &[std::path::PathBuf],
) -> std::path::PathBuf {
    if let Some(root) = root {
        return root.to_path_buf();
    }
    config
        .iter()
        .find(|path| path.is_file())
        .and_then(|file| file.parent())
        .filter(|dir| !dir.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), std::path::Path::to_path_buf)
}

/// `nvs build --openapi` — `rule:routing/api-document-is-a-deterministic-build-artifact`
/// 's emission, on standard output.
///
/// The program goes through the same front end `check` does, and the document
/// is rendered from the route table that front end produced — so a program with
/// a diagnostic emits nothing at all rather than a partial document. That is
/// that rule's whole promise in one line: the document cannot say something the
/// compiler did not agree to.
///
/// **A program declaring no route emits nothing**, which is
/// `rule:routing/api-document-is-generated-from-the-route-table`'s "generates
/// nothing and runs no pass", and it says so on standard error rather than
/// writing a document with an empty `paths`: fed to
/// `rule:routing/api-diff-fails-a-breaking-change`'s diff, an empty document is
/// the claim that every operation was removed.
fn run_build(path: &std::path::Path, openapi: bool) -> ExitCode {
    debug_assert!(
        openapi,
        "the `artifact` group is `required`, so the other artifact's absence means this one"
    );
    let checked = match front_end_stored(path) {
        Ok(checked) => checked,
        Err(code) => return code,
    };
    let routes = checked.exprs.routes();
    if routes.rows().is_empty() {
        eprintln!("no `#[Route]` in this program: nothing to emit");
        return ExitCode::SUCCESS;
    }
    // The file stem is the only name the compiler has for a program: nothing in
    // the language declares one, and `info.title` is required by 3.1.
    let title = path.file_stem().map_or_else(
        || path.display().to_string(),
        |stem| stem.to_string_lossy().into_owned(),
    );
    // The version is the nearest `package.toml`'s, found from the working
    // directory as every `nvs pkg` command finds it.
    let manifest = std::env::current_dir()
        .ok()
        .and_then(|cwd| package::manifest::find(&cwd));
    let version = match manifest.as_deref().and_then(std::path::Path::parent) {
        Some(dir) => match package::manifest::version(dir) {
            Ok(version) => version.map(|version| version.to_string()),
            Err(code) => return code,
        },
        None => None,
    };
    let document = match openapi::document(&checked.exprs, &title, version.as_deref()) {
        Ok(document) => document,
        Err(collision) => {
            eprintln!("error: {collision}");
            return ExitCode::FAILURE;
        }
    };
    // Pretty rather than compact, because the artifact is read by people and
    // diffed by `git` as often as it is by `nvs api diff`. It cannot fail: the
    // document is strings, bools and integers, and `serde_json` only errors on
    // a map key that is not a string or a float that is not finite.
    println!(
        "{}",
        serde_json::to_string_pretty(&document)
            .expect("the document holds no unserializable value")
    );
    ExitCode::SUCCESS
}

/// Where `nvs run`'s program came from: its manifest ([`whole::hit_placed`]), or a cold front end with
/// its lowering and, with `--count`, its `compile:` line.
enum Front<'a> {
    Whole(Box<whole::Hit>),
    Cold {
        checked: Box<Checked>,
        /// The lowered program, before the back end emits its code.
        lowering: Box<back_end::Lowering<'a>>,
        line: Option<String>,
    },
}

/// The instructions and terminators of every function of `program`. A stub has none.
fn ir_count(program: &nvs_ir::Program) -> usize {
    program
        .functions
        .iter()
        .flat_map(|function| &function.blocks)
        .map(|block| block.insts.len() + 1)
        .sum()
}

/// What `nvs run` reads once its unit is built, from the check on a cold start and from the
/// manifest on a whole hit. A hit builds no `Checked` and no lowered program.
struct Started {
    unit: nvs_codegen::Unit,
    routes: nvs_runtime::routes::Routes,
    /// `Core\Command`'s table, `None` for a program that declares no `#[Command]`.
    commands: Option<std::sync::Arc<nvs_runtime::commands::CommandTable>>,
    /// `Checked::request`.
    request: Option<std::sync::Arc<str>>,
    /// The entry file's stem, `None` for a folder's generated entry.
    name: Option<String>,
    program_id: String,
    query_sites: std::sync::Arc<nvs_runtime::QuerySites>,
    copy_sites: std::sync::Arc<nvs_runtime::CopySites>,
    /// A cold start's check and lowered program, which the debugger, coverage and the
    /// manifest's write read.
    cold: Option<(Box<Checked>, Box<nvs_ir::Program>)>,
}

/// [`runtime_commands`] once, shared by the context and the unit under test. `None` for a table
/// with no row.
fn commands_of(
    table: &nvs_types::commands::CommandTable,
) -> Option<std::sync::Arc<nvs_runtime::commands::CommandTable>> {
    (!table.rows().is_empty()).then(|| std::sync::Arc::new(runtime_commands(table)))
}

/// The stem of `path`, or an empty name for no path.
fn file_stem(path: Option<&std::path::Path>) -> String {
    path.and_then(std::path::Path::file_stem)
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// `rule:tooling/commands-are-compiled`'s table, as the runtime carries it.
///
/// A copy rather than a borrow, because the context outlives the front end's
/// own tables in every caller and a task owns what it was handed. It is a
/// handful of `String`s per declared command, taken once per run.
fn runtime_commands(
    table: &nvs_types::commands::CommandTable,
) -> nvs_runtime::commands::CommandTable {
    nvs_runtime::commands::CommandTable::new(
        table
            .rows()
            .iter()
            .map(|row| nvs_runtime::commands::Command {
                name: row.name.clone(),
                about: row.about.clone(),
                handler: row.handler.clone(),
                args: row
                    .args
                    .iter()
                    .map(|arg| nvs_runtime::commands::CommandArg {
                        param: arg.param.clone(),
                        spellings: arg.spellings.clone(),
                        about: arg.about.clone(),
                        default: arg.default.clone(),
                        conv: match &arg.conv {
                            nvs_types::commands::ArgConv::Text => {
                                nvs_runtime::commands::ArgConv::Text
                            }
                            nvs_types::commands::ArgConv::Flag => {
                                nvs_runtime::commands::ArgConv::Flag
                            }
                            nvs_types::commands::ArgConv::Int => {
                                nvs_runtime::commands::ArgConv::Int
                            }
                            nvs_types::commands::ArgConv::Uint => {
                                nvs_runtime::commands::ArgConv::Uint
                            }
                            nvs_types::commands::ArgConv::Decimal => {
                                nvs_runtime::commands::ArgConv::Decimal
                            }
                            // A `Parses` class crosses as the name the checker
                            // resolved, which is the label the matcher calls
                            // that class's own `parse` through. `Core\Uuid` is
                            // the exception and takes the runtime's reader
                            // instead: its parse is a `Core` member with no row
                            // in a program's class table, so there is no label
                            // to call — and one grammar either way, which is
                            // `nvs_runtime::commands::ArgConv::Uuid`'s point.
                            nvs_types::commands::ArgConv::Parses(class) => {
                                if class.as_str() == r"Core\Uuid" {
                                    nvs_runtime::commands::ArgConv::Uuid
                                } else {
                                    nvs_runtime::commands::ArgConv::Parses(class.clone())
                                }
                            }
                            nvs_types::commands::ArgConv::Date => {
                                nvs_runtime::commands::ArgConv::Date
                            }
                            nvs_types::commands::ArgConv::TimeOfDay => {
                                nvs_runtime::commands::ArgConv::TimeOfDay
                            }
                            nvs_types::commands::ArgConv::Instant => {
                                nvs_runtime::commands::ArgConv::Instant
                            }
                            nvs_types::commands::ArgConv::DateTime => {
                                nvs_runtime::commands::ArgConv::DateTime
                            }
                            // The set itself crosses, because it is the answer
                            // and not a key: the compiler resolved the union
                            // once and a matcher has nothing left to look up.
                            nvs_types::commands::ArgConv::OneOf(admitted) => {
                                nvs_runtime::commands::ArgConv::OneOf(admitted.clone())
                            }
                            // The cases cross for the set's own reason, one
                            // arm up, and the class with them: the row is what
                            // both the usage line and the refusal name the
                            // enum from, and nothing downstream has a type
                            // table to ask instead. The value narrows to the
                            // enum's backing `int` or `uint` here
                            // (`rule:enums/one-backing-type`) rather than
                            // crossing widened — `nvs_runtime::commands::
                            // CaseValue` owns why.
                            nvs_types::commands::ArgConv::Enum { class, cases } => {
                                nvs_runtime::commands::ArgConv::Enum {
                                    class: class.clone(),
                                    cases: cases
                                        .iter()
                                        .map(|(case, value)| {
                                            (case.clone(), nvs_types::crossing::case_value(*value))
                                        })
                                        .collect(),
                                }
                            }
                            nvs_types::commands::ArgConv::Words => {
                                nvs_runtime::commands::ArgConv::Words
                            }
                            nvs_types::commands::ArgConv::Unconverted => {
                                nvs_runtime::commands::ArgConv::Unconverted
                            }
                        },
                    })
                    .collect(),
            })
            .collect(),
    )
}

/// Writes the file `Core\Response::sendFile` named into the run's output, a
/// chunk at a time — what `nvs run --request` does where a server would stream
/// the file at the connection.
///
/// Nothing about the program's authority is asked again: the member resolved
/// the name under `fs.read` and refused everything it could not send, and the
/// open follows no link planted since, which is the same reading
/// `nvs_server::serve`'s `sent` makes. The file is read in
/// pieces for the reason the server reads it at the connection: a response of
/// any size costs this run one buffer and never a copy of the file.
fn send_file_body(
    ctx: &mut nvs_runtime::Ctx,
    body: &nvs_runtime::host::FileBody,
) -> std::io::Result<()> {
    let mut file = body.open()?;
    let mut chunk = vec![0_u8; 64 * 1024];
    loop {
        let read = std::io::Read::read(&mut file, &mut chunk)?;
        if read == 0 {
            return Ok(());
        }
        ctx.write_output(&chunk[..read])?;
    }
}

/// The link table for the request `ctx` answers, when the unit links to
/// another module and the configuration writes a mount table. The row is the
/// one the request's mount and `Host` header name
/// ([`nvs_runtime::inproc::Mounts::links_for`]). `None` without a request,
/// without such a link, or without a row, and each link then throws when it
/// runs.
///
/// Cost: one pass over the rows per linked handler, once per run.
fn request_links(
    ctx: &nvs_runtime::Ctx,
    under_test: &runner::UnderTest,
) -> Option<std::sync::Arc<nvs_runtime::ModuleLinks>> {
    use nvs_runtime::inproc::Answering;
    let inbound = ctx.inbound()?;
    let mounts = under_test.mounts()?;
    let host = inbound
        .headers()
        .find(|(name, _)| name.eq_ignore_ascii_case("host"))
        .and_then(|(_, value)| std::str::from_utf8(value).ok())
        .map(|host| {
            host.rsplit_once(':')
                .map_or(host, |(name, _port)| name)
                .to_ascii_lowercase()
        });
    mounts.links_for(
        inbound.mount_prefix(),
        host.as_deref(),
        under_test.module_links(),
    )
}

/// Builds the carrier `nvs run --request <file>` describes.
///
/// The format is `nvs-test`'s, because that crate writes these files for a
/// `.nvst` case and a format has one home; this is its only reader. Field
/// names arrive lower-cased from there, which is the shape a served request
/// carries them in — a case that pinned `Accept` here would meet `accept` in
/// production.
///
/// **It goes through [`nvs_runtime::InboundSpec`] rather than filling a carrier
/// in itself**, which is that type's whole reason: a request nobody sent
/// becomes an `Inbound` in one place, so what a `.nvst` case's request carries
/// and what a `Core\Test::request` bag builds cannot answer differently. The
/// body is the raw spelling because the file holds the octets as they would go
/// on the wire, already typed by whatever `content-type` line it carries — and
/// a field the file wrote is a field the spec leaves alone, so the derivation
/// the two share fires only for a file written by hand that omitted one.
///
/// A body after `--BODY--` that is not UTF-8, such as an uploaded image, is sent as its octets
/// ([`nvs_test::request::split_octets`]). The lines before it are text.
fn inbound_from(path: &std::path::Path) -> Result<nvs_runtime::Inbound, String> {
    let octets = std::fs::read(path).map_err(|error| error.to_string())?;
    match String::from_utf8(octets) {
        Ok(text) => inbound_of(&text, None),
        Err(error) => {
            let octets = error.into_bytes();
            let (head, body) = nvs_test::request::split_octets(&octets).ok_or(
                "the file is not UTF-8, and only a body after `--BODY--` may hold other bytes",
            )?;
            let head = std::str::from_utf8(head)
                .map_err(|_| "the lines before `--BODY--` are not UTF-8".to_owned())?;
            inbound_of(head, Some(body))
        }
    }
}

/// The crossing itself, over the file's text rather than its path.
///
/// Split from [`inbound_from`], which opens a file and decides nothing, because
/// this is the whole of what this binary decides here — and because the crate
/// has no library target, so the seam is reachable from a test only from inside
/// the binary.
/// `octets` is the body when the file's body is not UTF-8, and `text` then ends at `--BODY--`.
fn inbound_of(text: &str, octets: Option<&[u8]>) -> Result<nvs_runtime::Inbound, String> {
    let wire = nvs_test::request::read(text)?;
    let mut spec = nvs_runtime::InboundSpec::new(&wire.method, &wire.path);
    spec.set_query(&wire.query);
    for (name, value) in &wire.headers {
        spec.push_header(name, value.as_bytes());
    }
    if let Some(body) = octets
        .map(<[u8]>::to_vec)
        .or(wire.body.map(String::into_bytes))
    {
        spec.set_body(nvs_runtime::SpecBody::Raw(body))?;
    }
    // The peer is stated, never derived: `rule:http-server/trusted-proxies-is-empty-and-empty-reads-nothing`'s
    // walk is what decides a served request's address and scheme, and a file
    // describes the answer it reached rather than the headers it read. The two
    // `Scheme` enumerations are the same two cases in a crate that may not name
    // this one, so this is where they meet.
    spec.set_peer(
        wire.client_ip,
        match wire.scheme {
            nvs_test::case::Scheme::Http => nvs_runtime::Scheme::Http,
            nvs_test::case::Scheme::Https => nvs_runtime::Scheme::Https,
        },
    );
    // Already in the shape `nvs_server::mount::carry` leaves a served carrier
    // in, so the program reads the pair a door would have handed it.
    spec.set_mount(&wire.mount_prefix, wire.mount_captures, None);
    let mut inbound = spec.build();
    // The trace a served door would take off the same lines, at a rate of zero
    // for `crate::runner`'s reason: nothing here exports a trace, and a
    // `traceparent` the file wrote is still continued, so `Core\Server::traceId`
    // reads the id the file named.
    nvs_server::trace::take(&mut inbound, None);
    Ok(inbound)
}

#[expect(
    clippy::too_many_arguments,
    reason = "one parameter per `nvs run` flag, plus the tree the run resolves and the debug session; a struct here would be a second spelling of `run::Args`"
)]
/// `debug` is the session of `nvs dap`'s launch: the program is compiled under the debug switch,
/// its unit is loaded into the session, and its run is attached to it
/// (`rule:testing/a-debugged-program-is-compiled-with-a-debug-switch`).
fn run_run(
    path: &std::path::Path,
    dump_ir: bool,
    dump_asm: bool,
    fault_inject: Option<run::FaultSiteArg>,
    count: bool,
    profile: Option<(profile::Format, Option<PathBuf>)>,
    request: Option<&std::path::Path>,
    peer: Option<&std::path::Path>,
    events: Option<&std::path::Path>,
    config: &[PathBuf],
    arguments: Vec<String>,
    init: config::Init,
    debug: Option<&nvs_host::debug::Debugger>,
) -> ExitCode {
    // A bundled program's entry file is a synthetic path inside the payload
    // (`rule:packaging/a-bundle-is-found-by-its-footer-before-argv-is-read`), and `trust::canonical` has no filesystem entry to
    // examine for it. The executable itself is what an `[[app]]` block could
    // legitimately key on, and it is also all that the single trust domain of
    // `rule:programs/bundle-trust-domain` leaves to key on: the only principal
    // here is whoever ran the binary.
    let config_entry = if nvs_diagnostics::embedded::is_active() {
        std::env::current_exe().unwrap_or_else(|_| path.to_path_buf())
    } else {
        path.to_path_buf()
    };
    // The configuration tree is read once for the whole run, here, and every later step reads
    // this one result: the compile types extension calls against its manifests, the run takes
    // its snapshot, and the extension host loads its set. A tree that does not resolve compiles
    // the program against no extension, and the refusal is reported where the snapshot is taken
    // below, so a program's own diagnostics still come first.
    let mark = phases::start();
    let mut config_sources = SourceMap::new();
    let booted = config::boot_origins(config, Some(&config_entry), &mut config_sources, init);
    mark.end(phases::Phase::Configuration);
    let extensions = match &booted {
        Ok((snapshot, origins)) => {
            match extensions::manifests(&snapshot.config, origins, &config_sources) {
                Ok(manifests) => manifests,
                Err(diagnostic) => {
                    let mut diags = Diagnostics::new();
                    diags.report(diagnostic);
                    render_diagnostics(&mut diags, &config_sources);
                    return ExitCode::FAILURE;
                }
            }
        }
        Err(_) => Vec::new(),
    };
    let backtracking = booted.as_ref().map_or_else(
        |_| nvs_types::Backtracking::Allow,
        |(snapshot, _)| nvs_types::Backtracking::of_config(&snapshot.config),
    );
    let mut looked = run_looked(booted.as_ref().ok().map(|(snapshot, _)| &snapshot.config));
    // The program's manifest ([`whole`]): an unchanged program starts from it, and parses,
    // checks and lowers no file. A dump, a start under the debugger, with a fault injected or
    // with coverage counted needs the lowered program, so it neither reads nor writes one.
    let coverage = booted.as_ref().is_ok_and(|(snapshot, _)| {
        nvs_config::debug::named(&snapshot.config)
            .iter()
            .any(|name| name == "coverage")
    });
    let store = booted
        .as_ref()
        .ok()
        .and_then(|(snapshot, _)| cache::from_config(&snapshot.config));
    // Why this start neither reads nor writes a manifest, as `--count` prints it.
    let not_whole = if looked.is_none() {
        Some("bundle")
    } else if store.is_none() {
        Some("no-store")
    } else if dump_ir || dump_asm {
        Some("dump")
    } else if debug.is_some() {
        Some("debugger")
    } else if fault_inject.is_some() {
        Some("fault")
    } else if coverage {
        Some("coverage")
    } else if nvs_codegen::is_checking_types() {
        // The unit a manifest names has no type test in it.
        Some("type-checks")
    } else {
        None
    };
    let reads_whole = not_whole.is_none();
    // `nvs run`'s back end settings: one mapping, nothing kept, and every write made before
    // the program runs. A dump, the debugger, a fault, coverage and the type checks lower the
    // whole program.
    let settings = back_end::Settings::run(
        backtracking,
        if dump_ir || dump_asm {
            Some(back_end::Whole::Dump)
        } else if debug.is_some() {
            Some(back_end::Whole::Debugger)
        } else if fault_inject.is_some() {
            Some(back_end::Whole::Fault)
        } else if coverage {
            Some(back_end::Whole::Coverage)
        } else if nvs_codegen::is_checking_types() {
            Some(back_end::Whole::TypeChecks)
        } else {
            None
        },
    );
    let (hit, miss) = match store.as_ref().filter(|_| reads_whole) {
        Some(store) => match whole::hit_placed(store, settings, path, count, &extensions) {
            Ok(hit) => (Some(hit), None),
            Err(why) => (None, Some(why)),
        },
        None => (None, None),
    };
    let front = if let Some(mut hit) = hit {
        // The warnings the check printed, rendered as the check rendered them.
        let mut diags = Diagnostics::new();
        for warning in std::mem::take(&mut hit.tables.warnings) {
            diags.report(warning);
        }
        render_diagnostics(&mut diags, &hit.map);
        Front::Whole(Box::new(hit))
    } else {
        // The check decodes the expression facts only of the files whose lowered part the
        // store lacks, since the lowering below reads only those. Every whole lowering after
        // it completes the facts first (`complete_facts`).
        if let Some(looked) = looked.as_mut() {
            looked.lowers_parts = reads_whole && settings.reuses_parts();
        }
        let checked = match front_end_extended(path, extensions, backtracking, looked.as_mut()) {
            Ok(checked) => checked,
            Err(code) => return code,
        };
        let mut checked = checked;
        // A start that reads the manifest lowers only the files whose part the store does not
        // have under their lowering key now. The settings' `whole` reasons lower every file.
        let input = back_end::Input {
            source: cache::program_source(&checked.program_files(), &checked.grants),
            rows: looked.as_ref().and_then(|looked| looked.rows),
            found: looked.as_mut().and_then(|looked| looked.parts.take()),
            records: None,
            cache: store.as_ref(),
            kept: None,
            env: store.as_ref().map(cache::Cache::env),
        };
        let lowering = match back_end::lower(&mut checked, settings, input, &mut |checked| {
            complete_facts(checked, looked.as_mut())
                .then_some(())
                .ok_or_else(|| "a stored check record did not decode".to_owned())
        }) {
            Ok(lowering) => lowering,
            Err(back_end::Error::Message(message)) => {
                report_internal(message);
                return ExitCode::FAILURE;
            }
            Err(back_end::Error::Codegen(error)) => {
                report_internal(error.to_string());
                return ExitCode::FAILURE;
            }
        };
        let program = &lowering.program;
        let src = checked.map.file(checked.id);
        // The compile's own line, read here so that its file-system counts stop at
        // the lowering. It is printed once the code is generated, with what code
        // generation did, and before the program runs, whatever the program then does.
        let count_line = count.then(|| {
            let line = checked.count_line(Some((program, lowering.count)));
            match &miss {
                Some(why) => whole::missed(&line, why),
                None => line,
            }
        });
        if dump_ir {
            if let Some(line) = &count_line {
                eprintln!("{line}");
            }
            for function in &program.functions {
                print!("{}", nvs_ir::print::print_function(function, src));
            }
            return ExitCode::SUCCESS;
        }

        if dump_asm {
            if let Some(line) = &count_line {
                eprintln!("{line}");
            }
            // Deliberately the same compile `run` performs, disassembled rather
            // than a second differently-configured one — see
            // `nvs_codegen::disassemble`. Like `--dump-ir`, it prints instead of
            // running.
            return match nvs_codegen::disassemble(program) {
                Ok(text) => {
                    print!("{text}");
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("error: {error}");
                    ExitCode::FAILURE
                }
            };
        }
        Front::Cold {
            checked: Box::new(checked),
            lowering: Box::new(lowering),
            line: count_line,
        }
    };
    // `rule:config/the-config-is-an-immutable-snapshot`: the tree is resolved and folded into one snapshot **before**
    // the request exists, and the request then clones it once. A refusal here is
    // a refusal to start — `rule:config/later-wins-and-every-override-is-recorded`'s later-wins and `rule:config/ownership-is-the-trust-boundary`'s boundary are only
    // worth anything if a tree that does not resolve stops the run.
    let (snapshot, origins) = match booted {
        Ok(booted) => booted,
        Err(diagnostic) => {
            let mut diags = Diagnostics::new();
            diags.report(diagnostic);
            render_diagnostics(&mut diags, &config_sources);
            return ExitCode::FAILURE;
        }
    };
    // `rule:config/a-secret-is-a-file-whose-content-is-the-value`'s advisories: a secret file another account can read is
    // reported and does not stop the run.
    if !snapshot.warnings.is_empty() {
        let mut diags = Diagnostics::new();
        for warning in &snapshot.warnings {
            diags.report(warning.clone());
        }
        render_diagnostics(&mut diags, &config_sources);
    }
    // The outbound TLS client is the process's, so it is built here — once, off
    // the snapshot, before anything this run compiles or executes can reach the
    // network. `config::install_tls_client` owns why the call sits at the run
    // sites rather than inside the boot every subcommand shares.
    if let Err(diagnostic) = config::install_tls_client(&snapshot) {
        let mut diags = Diagnostics::new();
        diags.report(diagnostic);
        render_diagnostics(&mut diags, &config_sources);
        return ExitCode::FAILURE;
    }

    // `rule:packaging/an-artifact-is-verified-whole-before-a-page-is-executable` and `rule:config/opcache-file-cache-directives-are-system`: the unit comes off disk when this environment has an
    // artifact for this program and out of Cranelift when it does not, and
    // `cache::unit_for_kept` is the whole of that decision — every way the cache can
    // fail to answer is a compile, so nothing here reports one.
    //
    // **This is why the compile sits below the snapshot rather than above it.**
    // Both halves of the key are configuration: the `[opcache]` block of
    // `rule:config/opcache-file-cache-directives-are-system` says
    // where artifacts live and whether they are used at all, and `rule:config/the-extension-set-is-in-every-unit-key`'s
    // environment digest — which covers the loaded extension set — is the other
    // half of every key. A pre-boot default for either would address an
    // artifact by an environment this run is not in, which is the one thing the
    // key exists to prevent.
    //
    // A whole hit loaded its unit already, and reads every table below from its manifest.
    // A cold start says whether the back end wrote the program's manifest.
    let mut unwritten = None;
    let Started {
        unit,
        routes,
        commands,
        request: test_request,
        name: test_name,
        program_id,
        query_sites,
        copy_sites,
        cold,
    } = match front {
        Front::Whole(hit) => {
            let hit = *hit;
            if let Some(line) = hit.line {
                eprintln!("{}", with_codegen(line, hit.work));
            }
            steps::print(&path.display());
            let tables = hit.tables;
            Started {
                unit: hit.unit,
                routes: nvs_types::crossing::routes_from(
                    &tables.routes,
                    tables.links_absolutely,
                    tables.module_links,
                ),
                commands: commands_of(&tables.commands),
                request: tables.request,
                name: (!tables.directory).then(|| file_stem(Some(path))),
                program_id: hit.id,
                query_sites: script::query_sites_from(&tables.query_sites),
                copy_sites: script::copy_sites_from(&tables.copy_sites),
                cold: None,
            }
        }
        Front::Cold {
            mut checked,
            lowering,
            line,
        } => {
            let before = [
                format!(" ir={}", ir_count(&lowering.program)),
                format!(" lowered={}", lowering.count),
            ];
            // The session the check ran in, which completes the facts of a file lowered again.
            // The manifest reads the rest of `looked`.
            let mut session = looked.as_mut().and_then(|looked| looked.session.take());
            let mut complete = |checked: &mut Checked| {
                session
                    .as_mut()
                    .is_none_or(|session| complete_session_facts(checked, session))
                    .then_some(())
                    .ok_or_else(|| "a stored check record did not decode".to_owned())
            };
            let config = whole::Config {
                origins: &snapshot.origins,
                sources: &config_sources,
            }
            .files();
            let emit = back_end::Emit {
                complete: &mut complete,
                id_env: nvs_config::cache::env_hash(&snapshot.config, &checked.grants),
                manifest: looked
                    .as_ref()
                    .filter(|_| not_whole.is_none())
                    .map(|looked| back_end::Manifest {
                        entry: path,
                        looked,
                        config: &config,
                        served: None,
                    }),
            };
            let output = match lowering.emit(&mut checked, emit) {
                Ok(output) => output,
                Err(back_end::Error::Message(message)) => {
                    report_internal(message);
                    return ExitCode::FAILURE;
                }
                Err(back_end::Error::Codegen(error)) => {
                    report_internal(error.to_string());
                    return ExitCode::FAILURE;
                }
            };
            // A compile of stubs that failed lowered every file again, and the line says so.
            let after = [
                format!(" ir={}", ir_count(&output.lowered)),
                format!(" lowered={}", output.count),
            ];
            let line = line.map(|line| {
                before
                    .iter()
                    .zip(&after)
                    .fold(line, |line, (before, after)| {
                        line.replacen(before, after, 1)
                    })
            });
            let back_end::Output {
                unit,
                lowered: program,
                id: program_id,
                work,
                unwritten: why,
                files,
                ..
            } = output;
            if let Some(line) = line {
                eprintln!("{}", with_codegen_at(line, work, files));
            }
            unwritten = Some(match (not_whole, why) {
                (Some(why), _) => Err(whole::Unwritten::NotWhole(why)),
                (None, Some(why)) => Err(why),
                (None, None) => Ok(()),
            });
            steps::print(&path.display());
            // `rule:programs/program-id`'s identity, which is a fact about the whole graph rather
            // than about the entry file ([`Checked::program_id`]), as the back end computed it
            // under the snapshot's environment. Computed eagerly, because hashing on the first
            // call bills one unlucky request for every unit digest in the program.
            // `Ctx::program_id` owns what the member is allowed to do with the answer, which is
            // nothing but hand it over.
            Started {
                unit,
                routes: nvs_types::crossing::runtime_routes(&checked.exprs),
                commands: commands_of(checked.exprs.commands()),
                request: checked.request.clone(),
                name: (!checked.directory).then(|| file_stem(checked.map.file(checked.id).path())),
                program_id: program_id.to_string(),
                query_sites: script::query_sites(&program, &checked.map),
                copy_sites: script::copy_sites(&program, &checked.map),
                cold: Some((checked, Box::new(program))),
            }
        }
    };
    // Shared rather than owned outright, because `rule:testing/in-process-request`'s in-process
    // request runs this same unit's script frame as a child isolate and the
    // seam holding it outlives no part of this run — `runner::UnderTest` is the
    // one holder, and an `Arc` is what lets the run and the seam both name it.
    let unit = std::sync::Arc::new(unit);
    // Held for the whole run, because the session keeps the unit only while something holds it.
    let debug = debug.and_then(|debugger| {
        let (checked, program) = cold.as_ref()?;
        let sites = script::debug_unit(&unit, program, &checked.map, dap::file_key)?;
        debugger.load(&sites);
        Some((debugger, sites))
    });
    // Asked before the scheduler starts. The task below looks the frame up again
    // over its own handle on the unit.
    if unit.script().is_none() {
        report_internal("the script frame was not compiled");
        return ExitCode::FAILURE;
    }

    // `rule:core-classes/queue-storage-is-a-table`'s `workers` is per *instance*, and a CLI run is one — so a
    // run of this tree claims jobs beside its script, including ones another
    // instance enqueued and never finished. Read here rather than inside the
    // worker because the snapshot is moved onto the context below, and
    // `queue_for` is the same resolution boot already accepted
    // (`nvs_config::queue`), so a refusal is impossible by the time this runs
    // and `.ok()` is not swallowing one. `workers = 0` is the enqueue-only
    // deployment of `rule:concurrency/who-runs-a-job-is-configuration` and
    // starts nothing, and so is a `--count` run: a worker runs
    // on this thread whenever the script yields, so its database handshake and
    // its polls would land in the per-thread allocation counters the count
    // line reads, at a size that depends on scheduling rather than on the
    // program (`rule:testing/bench-counters`).
    let queued = nvs_config::queue::queue_for(&snapshot.config, &std::collections::BTreeMap::new())
        .ok()
        .flatten()
        .filter(|bounds| bounds.workers > 0 && !count)
        .and_then(|bounds| {
            let block = snapshot.config.db.get(&bounds.connection)?.clone();
            Some((bounds, block))
        });

    // The script's own frame is the request, for a CLI run: one `Ctx` writing
    // to the process's standard output.
    let mut ctx = nvs_runtime::Ctx::stdout();
    // `rule:routing/an-absolute-link-takes-a-configured-origin`'s origin is resolved before the program runs and never
    // during it, which is the whole of what makes it un-sniffable. It comes off
    // the snapshot, so it is the origin of the `[[app]]` blocks that actually
    // match this entry file (`rule:config/every-matching-app-block-applies-least-specific-first`) and not of any block in the file.
    if let Some(origin) = snapshot.origin.clone() {
        ctx.set_origin(&origin);
    }
    // `rule:routing/matched-once-before-the-handler`'s table, crossed into the
    // runtime's shape once: a `--request` below is matched against it, and the
    // context is handed it further down.
    let routes = std::sync::Arc::new(routes);
    // `--request`: the request is read off a file rather than off a socket,
    // and that is the whole of the difference. From here down a program
    // answering one is in the state `nvs serve` puts it in, which is what lets
    // a `.nvst` case pin what `Core\Request` answers at all. That state
    // includes the door's one match, taken here the way `runner.rs`'s
    // `UnderTest::answer` takes it, so `Core\Request::route()` answers what a
    // served request would. A program with no `#[Route]` claims nothing.
    //
    // A request whose `Upgrade` header names `websocket` is offered
    // `rule:concurrency/an-upgrade-is-spawn-shaped`'s slot, the one
    // `nvs_server::serve_connection` offers a request `hyper` framed an upgrade
    // for, so `Core\Socket::upgrade` prepares a connection here as it does
    // there. `peer::upgradable` owns why the header is the whole question.
    //
    // Every request is also offered `rule:concurrency/two-doors-one-isolate`'s
    // SSE cell, as `nvs_host::Isolate::offering_sse` offers it to every request
    // a server answers, so `Core\Sse::upgrade` prepares a stream here too.
    //
    // The CSRF door is taken too, by `runner::refuse_a_forged_write`, once the
    // tree is on the context below, so a forged write is refused here as
    // `Core\Test::request` refuses it.
    let mut offered = None;
    let mut offered_sse = None;
    let mut arrived = None;
    if let Some(file) = request {
        match inbound_from(file) {
            Ok(mut inbound) => {
                if let Some(matched) = routes.match_request(inbound.method(), inbound.path()) {
                    inbound.set_route(matched);
                }
                if peer::upgradable(&inbound) {
                    let slot = nvs_runtime::UpgradeSlot::new();
                    inbound.offer_upgrade(slot.clone());
                    offered = Some(slot);
                }
                let sse = nvs_runtime::SseSlot::new();
                inbound.offer_sse(sse.clone());
                offered_sse = Some(sse);
                arrived = Some(inbound);
            }
            Err(error) => {
                eprintln!("error: --request {}: {error}", file.display());
                return ExitCode::FAILURE;
            }
        }
    }
    // `--peer`: the socket a served connection's isolate is handed, read off a
    // file instead. With no `--request` the program *is* the connection, and
    // the socket is moved onto its context at the point
    // `nvs_host::Isolate::over_socket` moves a real one. Beside a `--request`
    // it is kept for the connection that request's upgrade opens, and a request
    // that upgrades with no `--peer` gets a peer that closes at once.
    let mut connection_peer = None;
    if let Some(file) = peer {
        match peer::from_file(file) {
            Ok(scripted) if request.is_some() => {
                connection_peer = Some(scripted);
            }
            Ok(scripted) => ctx.set_peer(Box::new(scripted)),
            Err(error) => {
                eprintln!("error: --peer {}: {error}", file.display());
                return ExitCode::FAILURE;
            }
        }
    }
    // `--events`: the other door. The program is handed the writing half of a
    // stream and marked as the connection `Core\Sse::upgrade` opens, which is
    // what `nvs_host::Isolate::over_event_stream` does to a served one. The
    // other half, the file's values and the program's queue go to the
    // publisher spawned beside the program below. Beside a `--request` the
    // file is kept for the stream that request's `Core\Sse::upgrade` opens,
    // and `events::connect` publishes it there.
    let mut publisher = None;
    let mut stream_feed = None;
    if let Some(file) = events {
        match events::from_file(file) {
            Ok(feed) if request.is_some() => stream_feed = Some(feed),
            Ok(feed) => {
                let (emit, drain) = events::open();
                ctx.set_body_stream(emit);
                ctx.mark_event_stream(nvs_runtime::EventStreamDoor::Connection);
                publisher = Some((feed, drain, ctx.inbox()));
            }
            Err(error) => {
                eprintln!("error: --events {}: {error}", file.display());
                return ExitCode::FAILURE;
            }
        }
    }
    // The workers get their own handle on the same tree, taken before it is moved onto this
    // context: a job is an isolate resolved through `rule:security/capability-check-at-the-door`'s spawn door, that door asks the
    // *context* it is resolved from, and a worker's context is not the script's. `worker`'s module
    // doc owns why the deployment's own snapshot is the right answer there. A holder because a
    // served worker reads a holder a reload publishes into; this run never publishes into it.
    let for_workers = queued
        .is_some()
        .then(|| std::sync::Arc::new(nvs_config::Current::new(std::sync::Arc::clone(&snapshot))));
    // And the unit cache gets one for the same reason, taken at the same
    // moment: `[opcache]` decides when a `spawn script` path is re-checked, and
    // `rule:config/the-extension-set-is-in-every-unit-key`'s environment digest is half of every key it holds
    // (`script`'s module doc). The compiler itself is built where it is
    // installed, below.
    let for_compiler = std::sync::Arc::clone(&snapshot);
    // A CLI run's app folder is its entry file's, or the `root` of an
    // `[[app]]` block over it.
    let folder = snapshot.folder();
    ctx.set_config(snapshot);
    if let Some(folder) = folder {
        ctx.set_app_folder(folder.into());
    }
    // The `--events` publisher reads the configuration only now that the
    // context has it, so its topics belong to the program's application.
    let publisher =
        publisher.map(|(feed, drain, inbox)| (feed, drain, events::Feeds::of(&ctx, inbox)));
    // `rule:testing/debug-surface`: a program `[debug] mode` lets start coverage counts into a
    // table located by file and line, so `Core\Debug::coverage` names what ran. Built only under
    // that ceiling: one counter per statement and edge, and one line per statement, for the run.
    if ctx
        .debug_ceiling()
        .contains(nvs_runtime::DebugFlags::COVERAGE)
        && let Some((checked, program)) = &cold
    {
        let sites = coverage::Sites::of(coverage::Probes::of(program), &checked.map);
        ctx.set_stmt_hits(Some(std::sync::Arc::new(sites.table())));
    }
    if let Some(mut inbound) = arrived {
        runner::refuse_a_forged_write(&ctx, &routes, &mut inbound);
        ctx.set_inbound(inbound);
    }
    // `rule:tooling/commands-are-compiled`: `Core\Command`'s members are generated from the table the
    // front end already built, so the rows cross here — once, before the program
    // starts, like everything else this context is handed.
    // `nvs_runtime::commands` owns why they cross as a runtime value rather than
    // being folded while checking.
    if let Some(commands) = &commands {
        ctx.set_commands(std::sync::Arc::clone(commands));
    }
    // `rule:routing/matched-once-before-the-handler`: the same crossing one table along.
    // `Core\Router`'s own members read the table, so it is installed wherever a
    // program runs, with or without a request, rather than only where a server
    // is answering.
    if !routes.rows().is_empty() {
        ctx.set_routes(std::sync::Arc::clone(&routes));
    }
    // The words past the file are the program's own, and `Core\Command::run`
    // matches them against the table above. Written here rather than read from
    // `std::env` inside the member, because a served request has a command line
    // only in the sense that the *server* was started with one.
    ctx.set_command_line(arguments);
    // And the name the shell knows the program by, which `Core\Command`'s
    // completion scripts register against. It is the stem of the same path the
    // configuration tree keyed on above — the script's for `nvs run`, the
    // executable's for a bundle — and `Ctx::program_name` owns why each is the
    // right answer. Written here rather than read from `std::env` inside the
    // member: `rule:security/capability-check-at-the-door` keeps `argv[0]` out of `nvs-stdlib`, and a served
    // request has no name to give it anyway.
    ctx.set_program_name(
        config_entry
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default(),
    );
    // The back end wrote the program's manifest, where a cold start may read one, so the next
    // start of this unchanged program checks nothing ([`whole`]). With `--count`, a cold start
    // that wrote none says why.
    if let Some(written) = unwritten {
        whole::report_unwritten(count, written);
    }
    ctx.set_program_id(program_id.into());
    // `rule:observability/a-query-span-names-its-call-site`: the table a traced query reads the
    // file and line of its call from.
    ctx.set_query_sites(query_sites);
    // The table a recorded run counts its copies by site in.
    ctx.set_copy_sites(copy_sites);
    // Hands the context the unit's class table: the class a helper's
    // bare-message failure is promoted to, and the shared ownership that lets
    // the context outlive the unit. `Unit::install_in` owns both reasons.
    unit.install_in(&mut ctx);
    if let Some((debugger, sites)) = &debug {
        debugger.attach(&mut ctx, sites);
    }
    // `rule:testing/in-process-request`'s unit under test, built here because this is the last
    // point at which the unit and the checked program are both in hand. A CLI
    // run has one, and it is this program: `Core\Test::request` inside a `nvs
    // run` asks the same entry a served request would, which is what lets a
    // conformance case reach the member at all.
    let under_test = runner::UnderTest::of(
        &unit,
        routes,
        test_request,
        test_name.map(|name| (commands, name)),
    )
    .with_mounts(&for_compiler.config, &for_compiler.origins);
    // `rule:routing/a-link-reaches-another-module`: a `--request` gets the
    // link table of the row its mount and `Host` name, from the same table a
    // test request reads, so a link to another module is the one `nvs serve`
    // writes.
    if let Some(links) = request_links(&ctx, &under_test) {
        ctx.set_module_links(links);
    }
    if let Some(site) = fault_inject {
        ctx.inject_fault(site.into());
    }
    // `--count`: the probe sites every compiled unit already carries count
    // instead of recording, for the length of the run. Set before the spawn
    // because the context moves into the task below, and read back off the
    // `Finished` the scheduler hands back.
    if count {
        ctx.set_debug_flags(nvs_runtime::DebugFlags::COUNT);
    }
    // `--profile`: the call probes time every call into the file, for the length of the run.
    let profiling = match profile {
        Some((format, out)) => {
            match profile::install(
                &mut ctx,
                format,
                out.as_deref(),
                &path.display().to_string(),
            ) {
                Ok(running) => Some(running),
                Err(line) => {
                    eprintln!("{line}");
                    return ExitCode::FAILURE;
                }
            }
        }
        None => None,
    };
    // `rule:concurrency/a-child-belongs-to-the-calling-task` and `rule:concurrency/limit-and-deadline-are-the-only-bounds`: the program is a *task*, because the children a
    // `Core\Task::all` inside it asks for are children of the calling task and
    // `nvs_host::spawn_child` reads that caller off the scheduler rather than
    // being told it. One task, one core, and no thread is pinned — a CLI run
    // wants the tree, not the fan-out.
    let mut sched = nvs_host::Scheduler::new();
    // The switch the script's task throws on its way out, built before either
    // task because both ends hold it — a worker polls forever, so without it
    // `run_until_idle` would never return. The workers themselves are spawned
    // *after* the script, below; `worker`'s module doc owns what that order is
    // worth to a run that never gives one a turn.
    let workers = queued.as_ref().map(|_| worker::Workers::new());
    // The call's status and the `Ctx` come back out of the task by different
    // routes. The status is written into a cell the body captures, since a
    // task's body returns nothing; the `Ctx` arrives in the `Finished` the
    // scheduler hands back, because it was moved into the task rather than
    // borrowed by it, and everything reported below is read off that one.
    let status: std::rc::Rc<std::cell::Cell<Option<Result<(), i32>>>> =
        std::rc::Rc::new(std::cell::Cell::new(None));
    // The message of a `FATAL` that no `[log] handler` reported, which the task
    // leaves for the report below.
    let unreported: std::rc::Rc<std::cell::Cell<Option<String>>> = std::rc::Rc::default();
    // Read off the context while it is still here, because the spawn below
    // moves it into the task: the handle is what a sampler stops this run
    // through, and it carries the ceiling the sampler charges against. It is the
    // tree root's — this is the root — so one store through it reaches every
    // isolate and task the program goes on to build.
    let tree = ctx.safepoint_view();
    // The setup above is the host's, and its size follows the paths this run
    // was started with. The program is measured from here, so its ceiling is
    // crossed at the same allocation whatever folder it runs in
    // (`Ctx::rebase_memory`).
    ctx.rebase_memory();
    // `rule:testing/a-run-records-its-tests-and-its-output`: what the program writes to the
    // terminal is the run's output, kept from here where `[debug] store` is on in development.
    nvs_runtime::spool::keep_output(&ctx);
    let root = sched.spawn(ctx, nvs_runtime::TaskRoot::Request, {
        let status = std::rc::Rc::clone(&status);
        let unreported = std::rc::Rc::clone(&unreported);
        let workers = workers.clone();
        let script = path.display().to_string();
        let unit = std::sync::Arc::clone(&unit);
        move |ctx| {
            let entry = unit
                .script()
                .expect("the frame was there before the scheduler started");
            let started = std::time::SystemTime::now();
            // The uncaught exception the `run` line records, copied only while `[debug] store`
            // is on (`rule:testing/a-run-is-recorded-like-a-request`).
            let mut uncaught = None;
            // The returned value is discarded: the script frame answers with
            // null.
            let mut outcome = entry.call(ctx).map(|_| ());
            // The last statement may have met a limit that no poll read.
            if ctx.stopped_at_its_end() {
                outcome = Err(nvs_runtime::FATAL);
            }
            // A `FATAL` climbs the ladder from tier 3 (`rule:errors/escalation-ladder`),
            // because tier 1 ran where the limit was found and tier 2 is for a throw alone.
            // It happens inside the task, because the handler is an isolate. The message is
            // printed after the run, once the program's output is flushed.
            let report_fatal = |ctx: &mut nvs_runtime::Ctx| {
                let cancelled = ctx.cancelled();
                let thrown = ctx.take_thrown();
                let record = nvs_runtime::floor::uncaught(&thrown);
                if cancelled || !nvs_host::ladder::escalate(ctx, &record) {
                    unreported.set(Some(thrown.report_message()));
                }
            };
            // `Core\Script::finish()` reaches this root as a `THROWN`, because
            // the throw path is the one every `finally` lives on, and it is an
            // ordinary end all the same. Asked before anything is taken, so the
            // arm below still has the real exception to climb the ladder with;
            // `nvs_stdlib::script::is_finish` is the one home of the question.
            let mut finished = outcome == Err(nvs_runtime::THROWN)
                && ctx
                    .pending_class()
                    .as_deref()
                    .is_some_and(nvs_stdlib::script::is_finish);
            // `rule:concurrency/after-response-outlives-the-connection`: a CLI run has no response, so the script's own
            // frame returning is when "after the response" is —
            // `nvs_runtime::deferred` owns that reading and why a request that
            // did not return ordinarily runs none of its deferred work. It runs
            // *inside* the task, because a deferred callable is a task like any
            // other and a child of one is spawned off the caller the scheduler
            // is holding.
            if outcome.is_ok() {
                // `rule:observability/exit-hooks-run-after-the-ladder-before-teardown`: the last statement, then the queue, then
                // teardown — and *before* the deferred work below, because
                // `rule:concurrency/after-response-outlives-the-connection`'s `afterResponse` is what runs after the
                // response and this queue is what delays the end of one.
                nvs_stdlib::script::run_exit_hooks(ctx, outcome, None);
                if ctx.stopped_at_its_end() {
                    outcome = Err(nvs_runtime::FATAL);
                    report_fatal(ctx);
                } else {
                    nvs_runtime::deferred::run_deferred(ctx);
                }
            } else if finished {
                // The fourth ending, and every tier the arm below climbs is
                // skipped by it: a script that finished has not failed, so
                // there is no uncaught handler to run, no ladder and no record.
                // What is left is exactly the arm above — the queue, then the
                // deferred work — with the marker handed on so the report names
                // `Finish` rather than `Normal`.
                let thrown = ctx.take_thrown();
                nvs_stdlib::script::run_exit_hooks(ctx, outcome, Some(&thrown));
                if ctx.stopped_at_its_end() {
                    outcome = Err(nvs_runtime::FATAL);
                    finished = false;
                    report_fatal(ctx);
                } else {
                    nvs_runtime::deferred::run_deferred(ctx);
                }
            } else if outcome == Err(nvs_runtime::THROWN) {
                // `rule:errors/handler-script` and `rule:errors/log-write`: nothing below caught this, so the ladder
                // is climbed from tier 3 — the operator's own `.nvs`, run as an
                // isolate — and only when there is no handler, or it failed,
                // does the floor report the record itself. Zero retries, and
                // one record: what tier 3 is handed is exactly what tier 4
                // would have written.
                //
                // It happens **here, inside the task**, rather than beside the
                // exit code below, because tier 3 is an isolate and an isolate
                // wants the scheduler, the reactor and the script resolver this
                // run installed — each of which is taken down with the run
                // itself, before the exit code is decided.
                let thrown = ctx.take_thrown();
                if ctx.config().is_some_and(nvs_config::Request::debug_store) {
                    uncaught = Some(nvs_runtime::spool::Exception::thrown(&thrown));
                }
                // `rule:errors/on-uncaught-throw`'s tier 2, and this is the "request root" that
                // section names for a CLI run: every frame below returned
                // without catching, so the program's own last word comes before
                // the operator's. It is handed the real object rather than the
                // record built from it, and running it suppresses neither of
                // the tiers below — `Ctx::run_uncaught_handler` owns both
                // rules, and the record is built afterwards so that a handler
                // that faulted has already been abandoned by the time tier 3
                // is offered one.
                ctx.run_uncaught_handler(&thrown);
                let record = nvs_runtime::floor::uncaught(&thrown);
                if !nvs_host::ladder::escalate(ctx, &record) {
                    nvs_runtime::floor::report(ctx, &record);
                }
                // `rule:observability/exit-hooks-run-after-the-ladder-before-teardown`'s throw path, at its strongest reading: the
                // failure hooks run first "so a misbehaving queue cannot starve
                // the failure report", and the record above *is* that report —
                // so the queue runs after tier 3 and the floor as well as after
                // tier 2, and still before native teardown. It is handed the
                // same live `Throwable` tier 2 was.
                nvs_stdlib::script::run_exit_hooks(ctx, outcome, Some(&thrown));
                // The run failed already, so a limit a hook met is only logged.
                if let Some(message) = ctx.take_fatal() {
                    let record = nvs_runtime::floor::note(nvs_render::Level::Error, &message);
                    nvs_runtime::floor::report(ctx, &record);
                }
            } else {
                let stopped = outcome == Err(nvs_runtime::FATAL);
                if stopped {
                    report_fatal(ctx);
                }
                // `exit` drains the queue and a `FATAL` runs none of it —
                // `nvs_stdlib::script::run_exit_hooks` is the one place that
                // decides which, per `rule:observability/three-endings-fire-the-exit-queue` and `rule:observability/a-fatal-and-a-cancellation-run-no-exit-hook`, so this arm asks
                // nothing about the status it is passing on.
                nvs_stdlib::script::run_exit_hooks(ctx, outcome, None);
                if !stopped && ctx.stopped_at_its_end() {
                    outcome = Err(nvs_runtime::FATAL);
                    report_fatal(ctx);
                }
            }
            // `rule:http-server/a-session-is-loaded-once-and-written-back-per-key`'s write-back, and the second of its two ends — the
            // other is `nvs-host`'s isolate teardown, which is where an HTTP
            // request ends. **After the hooks**, because an exit hook is user
            // code that may still write to the session, and here inside the
            // task for the reason tier 3 above is: the send talks to the store
            // over the reactor this run installed, and the code below the spawn
            // does not run until that has been taken down. A run has no
            // answer to replace, so a lost write is only logged.
            if let Some(lost) = ctx.end_session() {
                let record = nvs_runtime::floor::note(nvs_render::Level::Error, &lost);
                nvs_runtime::floor::report(ctx, &record);
            }
            // `rule:concurrency/a-connection-is-a-root-isolate`: the connection a
            // request's `Core\Socket::upgrade` prepared starts once the request
            // has ended, over the `--peer` socket, as `nvs_server::serve_connection`
            // starts it over the real one. Only a request that ended normally
            // opens one. `peer::connect` owns what the run prints of it.
            if let Some(upgrade) = offered.as_ref().and_then(nvs_runtime::UpgradeSlot::take) {
                if outcome.is_ok() || finished {
                    peer::connect(ctx, upgrade, connection_peer.take().unwrap_or_default());
                } else {
                    drop(upgrade);
                }
            }
            // The other door, under the same rule: the event stream a request's
            // `Core\Sse::upgrade` prepared starts once the request has ended
            // normally, fed from `--events`. `events::connect` owns what the run
            // prints of it.
            if let Some(upgrade) = offered_sse.as_ref().and_then(nvs_runtime::SseSlot::take) {
                if outcome.is_ok() || finished {
                    events::connect(ctx, upgrade, stream_feed.take().unwrap_or_default());
                } else {
                    drop(upgrade);
                }
            }
            // `rule:testing/a-run-is-recorded-like-a-request`'s line for the command run, once
            // every hook and the session's write-back have run, so its events are all filed.
            // An `exit` is an ordinary end unless it named a non-zero code.
            let exited_clean = outcome == Err(nvs_runtime::EXITED) && ctx.exit_code() == 0;
            let ran = if outcome.is_ok() || finished || exited_clean {
                nvs_runtime::spool::RunOutcome::Ok
            } else if ctx.cancelled() {
                nvs_runtime::spool::RunOutcome::Cancelled
            } else {
                nvs_runtime::spool::RunOutcome::Failed
            };
            nvs_runtime::spool::run_in(
                ctx,
                nvs_runtime::spool::RunOf::Command,
                || format!("run {script}"),
                started,
                ran,
                uncaught,
            );
            // A finish is what the run reports, not what the frame answered:
            // the marker travelled the failure path and the ending is a success.
            status.set(Some(if finished { Ok(()) } else { outcome }));
            // The script is the run, so its end is the workers' end too — and
            // it is said from inside the task because that is where the end
            // actually is: the code below this spawn does not run until the
            // scheduler is idle, which is a state a polling worker never
            // reaches.
            if let Some(workers) = &workers {
                workers.stop();
            }
        }
    });

    if let Some((feed, drain, feeds)) = publisher {
        events::start(&mut sched, feed, drain, feeds, std::rc::Rc::clone(&status));
    }

    // And the workers, after the task above rather than before it. The order is
    // a cost and not a preference: a worker's first act is a database handshake
    // and the run queue is FIFO, so a program that never parks would otherwise
    // wait one out before it could exit. `worker`'s module doc has the numbers.
    if let (Some((bounds, block)), Some(workers), Some(snapshot)) =
        (&queued, &workers, &for_workers)
    {
        worker::start(&mut sched, workers, bounds, block, snapshot);
    }

    // The reactor is what a parked task is woken by, so it is installed even
    // for a program that never parks — `run_until_idle` refuses a scheduler
    // with no reactor on its thread, and which of the two a program is is not
    // knowable from here.
    let reactor = match nvs_host::Reactor::new() {
        Ok(reactor) => reactor,
        Err(error) => {
            eprintln!("error: could not start the reactor: {error}");
            return ExitCode::FAILURE;
        }
    };
    let installed = nvs_host::reactor::install(reactor);
    // `rule:security/isolate-shares-nothing`'s isolate runs another file, and this is the only crate that can
    // turn a path into one — `script`'s module doc owns the two decisions in
    // it, and `nvs_runtime::script` owns why the edge runs this way round.
    // Installed for the whole run rather than per spawn: the unit cache behind
    // it is what makes a second isolate over one path share compiled code.
    // Held on this stack for the length of the run rather than leaked: `scoped`
    // owns why the seam's `&'static` does not oblige a `Box::leak`, and the unit
    // cache goes down with it here.
    //
    // Behind an `Arc` so the same cache also reaches a core `nvs_host` starts
    // for a `spawn script` placed `on: "worker"`, which has no stack of this
    // one's to borrow from — `nvs_runtime::script`'s *Reaching a core that
    // starts later*. One handle for the process, withdrawn below when the run
    // ends, so a source still compiles once however many cores read it.
    let compiler = script::Compiler::new(&for_compiler.config).into_shared();
    let shared = nvs_runtime::script::publish(nvs_runtime::script::SharedResolver::new(
        std::sync::Arc::clone(&compiler),
    ));
    // A `spawn script` resolves a path it has spawned before without looking at
    // the file, so an edit reaches a long run through this background check.
    let _watching = script::watch(&compiler, None);
    // `rule:testing/in-process-request`'s seam nests inside the resolver's for the same length and
    // on the same terms — `runner::UnderTest` owns why the program under test
    // is this crate's to hold.
    // `rule:errors/on-limit`'s CPU ceiling reaches a program that allocates
    // nothing, writes nothing and calls nothing only if a thread that is not
    // this one is charging it, and `nvs_host::watchdog` is the one thread that
    // does. A run registers for that half alone —
    // `nvs_host::Watchdog::register_requests` owns why a `nvs run` is watched
    // for its ceiling and never reported as a wedged core — and publishes the
    // one request it is, from here until the scheduler is idle. The scheduler
    // charges it for the time its own tasks run on this thread, which is the
    // thread that registers, so the clock is the program's
    // (`nvs_host::watchdog`'s *Charging a request for the time it runs*).
    //
    // Published for a run under no cap as well, because the program may narrow
    // `limits.cpu_time` with `Core\Config::set`, and the charge that ceiling is
    // compared with has to cover the whole run — `Registration::publish` owns
    // that. A platform with no per-thread clock starts no thread, because
    // nothing could be charged there.
    //
    // **What it spends:** one thread for the length of the run, which wakes once
    // per sweep interval and reads one word while the run is under no cap.
    // The allocator's counters are this thread's and never reset, so the
    // run's share is the difference across it. Taken here, after the reactor
    // and the compiler are up, so what is counted is the program and the
    // scheduler under it rather than the process's own start-up; the same
    // subtraction `bun nv proofs` then makes against the empty program.
    let allocated_before = count.then(|| {
        (
            nvs_runtime::budget::allocations(),
            nvs_runtime::budget::allocated_bytes(),
        )
    });
    // The loaded extensions, which a compiled call into one reaches through
    // `nvs_runtime::extension` while the run's tasks run. The set is the one the
    // tree read at the top of the run names, so `E0652` points at that tree's line.
    let calls = match extensions::loaded(
        &for_compiler.config,
        &origins,
        &config_sources,
        extensions::Requests::One,
    ) {
        Ok(set) => std::rc::Rc::new(extensions::Calls::new(set)),
        Err(diagnostic) => {
            let mut diags = Diagnostics::new();
            diags.report(diagnostic);
            render_diagnostics(&mut diags, &config_sources);
            return ExitCode::FAILURE;
        }
    };
    let calling = nvs_runtime::extension::install(
        std::rc::Rc::clone(&calls) as std::rc::Rc<dyn nvs_runtime::extension::Extensions>
    );
    // The last step of the start that reads the configuration, and the tree it read is still
    // the one read at the top. Every `.nvst` case runs through here, so a debug build that
    // reads a second tree fails the suite.
    #[cfg(debug_assertions)]
    assert_eq!(
        config::trees_read(),
        1,
        "`nvs run` reads its configuration tree once"
    );
    let watchdog = nvs_host::ThreadClock::current()
        .is_some()
        .then(nvs_host::Watchdog::new);
    // The slice clock `nvs serve` starts too, so a run's tasks share this thread
    // the way a core's requests share their core (`nvs_host::slice`). A
    // `--count` run starts none, for the queue worker's reason above: the clock
    // raises a yield by wall time, and each yield's switch and reactor poll run
    // on this thread, so where they fall would move the allocation counters the
    // count line reads (`rule:testing/bench-counters`). Its tasks then switch
    // only where they wait, which is the same place on every run.
    let _slices = watchdog.as_ref().filter(|_| !count).map(|watchdog| {
        let slices = nvs_host::SliceClock::start();
        watchdog.slice_with(&slices);
        slices
    });
    let watched = watchdog.as_ref().map(|watchdog| {
        let watched = watchdog.register_requests();
        watched.publish(tree.clone());
        watched
    });
    // `[limits] wall_time`'s half of the same stop, which the watchdog above
    // cannot give because it samples CPU time; `wall`'s module doc owns it.
    let wall_clock = wall::start(tree);
    let ran = nvs_runtime::script::scoped(compiler.as_ref(), || {
        nvs_runtime::inproc::scoped(&under_test, || nvs_host::run_until_idle(&mut sched))
    });
    drop(shared);
    // The run is over at this line, so the request stops being charged at it:
    // the registration goes first, and the watchdog after it joins its thread.
    // Everything below reads a context nothing is sampling any more.
    drop(watched);
    drop(watchdog);
    drop(wall_clock);
    drop(installed);
    drop(calling);
    // The last reference, so this ends the request and drops its resources.
    drop(calls);
    if let Err(error) = ran {
        eprintln!("error: the scheduler stopped: {error}");
        return ExitCode::FAILURE;
    }

    let Some(finished) = sched
        .take_finished()
        .into_iter()
        .find(|finished| finished.id == root)
    else {
        // The script's task neither finished nor was cancelled — nothing can
        // cancel it, since it is the root and the run is over.
        eprintln!("internal error: the script's task did not finish");
        return ExitCode::FAILURE;
    };
    let mut ctx = finished.ctx;

    // `--request`'s half of the finish path a server runs.
    // `Core\Response::sendFile` leaves a name on a context answering a request,
    // and a served request is where the connection opens that file and streams
    // it. This run has no connection, so the file's bytes go to standard output
    // here, on `nvs_server::serve`'s `finished` terms: only for a program that
    // ended ordinarily, since a request that threw after naming a file is sent
    // no file. A run with no request has already had the bytes written by the
    // member itself, and the name left on its context is only a record, which
    // is `Ctx::declare_file_body`'s own answer.
    if ctx.inbound().is_some()
        && let Some(body) = ctx.take_file_body()
        && status.get() == Some(Ok(()))
        && let Err(error) = send_file_body(&mut ctx, &body)
    {
        eprintln!("error: could not send {}: {error}", body.named().display());
        return ExitCode::FAILURE;
    }

    // Flushed before anything is reported: Rust's standard output is
    // line-buffered, and `echo "Hello, World!"` has no trailing newline.
    if let Err(error) = ctx.flush_output() {
        eprintln!("error: could not flush output: {error}");
        return ExitCode::FAILURE;
    }

    // `--count`'s one line, on stderr so stdout stays the program's. Printed
    // whatever the outcome below: a program that threw still did what it did.
    // `gc` is last, so a reader that matches the first four from the start of
    // the line reads them unchanged.
    if let Some((allocations, bytes)) = allocated_before {
        let counted = ctx.counted();
        eprintln!(
            "count: statements={} calls={} allocations={} bytes={} gc={}",
            counted.statements,
            counted.calls,
            nvs_runtime::budget::allocations().wrapping_sub(allocations),
            nvs_runtime::budget::allocated_bytes().wrapping_sub(bytes),
            counted.gc_cycles,
        );
    }
    // The profile is closed whatever the outcome below, like the count above.
    if let Some(running) = profiling
        && !running.finish(&mut ctx)
    {
        return ExitCode::FAILURE;
    }

    // `rule:http-server/containment-does-not-end-at-the-helper`'s outer boundary caught a panic under the task root. For a
    // request that is a failed request; for a CLI run it is this process's
    // failure, reported as the fatal it is rather than unwinding out of `main`.
    if let Err(panic) = finished.outcome {
        eprintln!("FATAL: {}", panic.message());
        ctx.end_abandoned_children();
        return ExitCode::FAILURE;
    }

    let Some(outcome) = status.get() else {
        eprintln!("internal error: the script's task ran nothing");
        return ExitCode::FAILURE;
    };

    let code = match outcome {
        Ok(_) => ExitCode::SUCCESS,
        // `exit`/`exit(n)` ended the program the way it meant to, so the
        // status it named becomes this process's and nothing is reported —
        // see `nvs_runtime::EXITED`. The low byte is what a shell can carry,
        // and truncating to it is what PHP does.
        Err(status) if status == nvs_runtime::EXITED => {
            ExitCode::from(u8::try_from(ctx.exit_code() & 0xFF).unwrap_or(0))
        }
        // A throw was already reported inside the task, where the ladder could
        // reach an isolate — see the arm above `status.set`. All that is left
        // here is the status a shell reads.
        Err(status) if status == nvs_runtime::THROWN => ExitCode::FAILURE,
        Err(_) => {
            // A `FATAL` was offered to the `[log] handler` inside the task. Only
            // one that no handler reported left its message, and that message is
            // the whole report, because a `FATAL` has no backtrace by design.
            if let Some(message) = unreported.take() {
                eprintln!("FATAL: {message}");
            }
            ExitCode::FAILURE
        }
    };
    // `rule:core-classes/process-spawn`: a process the script started and left
    // running without a `wait()` or a `kill()` is stopped here and reported as
    // an error. After the report of how the script ended, so an uncaught throw
    // or a `FATAL` comes first, and here rather than in the context's `Drop` so
    // the run exits with `1`, as it does for an uncaught throw. A stream the
    // script said it would end with `end()` and did not is reported the same
    // way (`rule:core-classes/spreadsheet-writes-as-a-stream`).
    let abandoned = ctx.end_abandoned_children();
    if ctx.end_unfinished_stream() || abandoned {
        return ExitCode::FAILURE;
    }
    code
}

/// Runs a tree of `.nvst` cases and turns the summary into an exit code.
///
/// Each case is run by spawning **this** binary — `nvs_test::run` documents
/// why a subprocess rather than an in-process compile — so a debug build
/// tests itself and a release build tests itself, with nothing to configure.
#[expect(
    clippy::too_many_arguments,
    reason = "one parameter per `nvs test` flag; a struct here would be a second spelling of `runner::Args`"
)]
fn run_test(
    paths: &[PathBuf],
    select: runner::Selection,
    jobs: Option<std::num::NonZeroUsize>,
    format: runner::Format,
    flags: runner::Flags,
    coverage: &coverage::Requested,
    cases: Option<PathBuf>,
    record: Option<PathBuf>,
    watch: bool,
    config: &[PathBuf],
    init: config::Init,
) -> ExitCode {
    if watch && format != runner::Format::Human {
        // `rule:testing/watch-reruns-on-an-edit`: a consumer reads a machine
        // format's one document once, and a watched run writes one per pass.
        eprintln!("error: `--watch` reports in the human format only");
        return ExitCode::FAILURE;
    }
    let runner::Flags {
        update,
        list,
        show_output,
        shared_worker,
        fail_fast,
        rerun_failed,
        shuffle,
        ref mutate,
        ref since,
        ref profile,
        ..
    } = flags;
    let mutate = mutate.is_some();
    let since = since.is_some();
    // `rule:testing/nvst-is-separate`'s "`nvs test` runs both", decided by the path rather than
    // by a flag: a program is a `.nvs` file or a directory holding `.nvs` files
    // (`rule:testing/a-directory-of-programs-is-one-test-program`), a
    // conformance case is anything else, and nothing has to be spelled out at
    // the call site. Under `--list`, a directory with any `.nvst` file in it is
    // a case tree, so an editor can list a workspace's cases by naming the
    // workspace folder. A run of such a directory stays refused, because it
    // would have to report two suites in one call.
    let named = |path: &PathBuf| {
        if list && holds_cases(path) {
            Ok(None)
        } else {
            Program::named_by(path)
        }
    };
    let programs: Vec<Option<Program>> = match paths.iter().map(named).collect() {
        Ok(programs) => programs,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::FAILURE;
        }
    };
    if programs.iter().any(Option::is_some) {
        let [Some(program)] = programs.as_slice() else {
            eprintln!(
                "error: `nvs test` runs one program at a time. Pass one `.nvs` file or one folder. To run every test in a project, run `nvs test .` in the project folder. Run `.nvst` cases in a separate call."
            );
            return ExitCode::FAILURE;
        };
        if cases.is_some() || record.is_some() {
            // Both name `.nvst` case files and the processes each one starts,
            // and a program's `#[Test]` methods run in this one process.
            eprintln!(
                "error: `--cases` and `--record` run `.nvst` cases, not a program's `#[Test]` methods"
            );
            return ExitCode::FAILURE;
        }
        if shared_worker {
            // The worker runs a `.nvst` case's whole program, and a program's
            // `#[Test]` methods are already each an isolate of their own.
            eprintln!(
                "error: `--shared-worker` runs `.nvst` cases, not a program's `#[Test]` methods"
            );
            return ExitCode::FAILURE;
        }
        // `rule:config/the-config-is-an-immutable-snapshot`'s snapshot, resolved here for the reason `run_run`
        // resolves it above its own compile: `rule:packaging/an-artifact-is-one-immutable-content-addressed-file`'s artifact key is half
        // configuration — the `[opcache]` block of
        // `rule:config/opcache-file-cache-directives-are-system` says where artifacts live and
        // whether they are read at all, and the environment digest of
        // `rule:config/the-extension-set-is-in-every-unit-key` covers the
        // loaded extension set — so a suite compiled above the tree would
        // address an artifact by an environment this run is not in. A tree that
        // does not resolve stops a test run exactly as it stops a `nvs run`.
        let tree = match config::boot_tree(config, program.configured(), init) {
            Ok(tree) => tree,
            Err(code) => return code,
        };
        if watch {
            return watch_program_tests(program.configured(), &tree, &select, &flags, coverage);
        }
        return run_program_tests(program, &tree, format, &select, flags, coverage);
    }
    if watch {
        // A case tree has no `require` graph for the background check to read.
        eprintln!("error: `--watch` runs a program's `#[Test]` methods, not a `.nvst` tree");
        return ExitCode::FAILURE;
    }
    if !select.tags.is_empty() || !select.skip_tags.is_empty() {
        // A `.nvst` case has no `#[Test]` attribute to carry a tag, so every
        // `--tag` would select nothing.
        eprintln!(
            "error: `--tag` and `--skip-tag` select a program's `#[Test]` methods, not `.nvst` cases"
        );
        return ExitCode::FAILURE;
    }
    if update {
        // The updater of `rule:testing/inline-snapshots` rewrites a `#[Test]`
        // method's own snapshot literal,
        // and a `.nvst` case has none: its expectation is the `--EXPECT--`
        // section, which `nvs_test` compares whole and which nothing here
        // writes. Refused rather than ignored, for `--format`'s reason below.
        eprintln!("error: `--update` rewrites a program's inline snapshots, not a `.nvst` tree");
        return ExitCode::FAILURE;
    }
    if fail_fast || rerun_failed || shuffle.is_some() {
        // `rule:testing/a-run-can-stop-early-rerun-failures-and-shuffle` is about a program's
        // tests, which share one process and one report. Refused rather than ignored.
        eprintln!(
            "error: `--fail-fast`, `--rerun-failed` and `--shuffle` run a program's `#[Test]` methods, not a `.nvst` tree"
        );
        return ExitCode::FAILURE;
    }
    if show_output {
        // A `.nvst` case compares its whole output with its expectation, so
        // there is no captured output for the flag to show.
        eprintln!(
            "error: `--show-output` prints the output of a program's `#[Test]` methods, not of a `.nvst` tree"
        );
        return ExitCode::FAILURE;
    }
    if format != runner::Format::Human && !(list && format == runner::Format::Json) {
        // The formats of `rule:testing/report-formats` report a `#[Test]` run, and
        // `rule:testing/nvst-is-separate` keeps the two suites from sharing a
        // summary — so a machine format over a `.nvst` tree
        // names a document this subcommand does not produce. A listing has no
        // summary, which is why its JSON document is the one exception.
        eprintln!("error: `--format` reports a program's `#[Test]` methods, not a `.nvst` tree");
        return ExitCode::FAILURE;
    }
    if coverage.any() {
        // The counts come from the probes of the one program this process
        // compiles, and a `.nvst` case runs as a process of its own.
        eprintln!(
            "error: `--coverage-lcov`, `--coverage-clover` and `--coverage-cobertura` measure a program's `#[Test]` methods, not a `.nvst` tree"
        );
        return ExitCode::FAILURE;
    }
    if mutate {
        // `rule:testing/mutation-testing`: a mutant runs the tests that reached
        // its line, and only a program's tests are measured per test.
        eprintln!(
            "error: `--mutate` changes a program and runs its `#[Test]` methods, not a `.nvst` tree"
        );
        return ExitCode::FAILURE;
    }
    if since {
        // `rule:testing/tags-and-shards-select-what-runs`: the changed lines select a program's
        // tests by the code each one reached, and a case has no record of that.
        eprintln!("error: `--since` reads a program's changed lines, not a `.nvst` tree");
        return ExitCode::FAILURE;
    }
    if select.line.is_some() {
        // A line selects a `#[Test]` method or its class, and a case has neither.
        eprintln!(
            "error: `<file>:<line>` selects a program's `#[Test]` methods, not `.nvst` cases"
        );
        return ExitCode::from(2);
    }
    if profile.is_some() {
        // The calls are timed in the one program this process compiles, as coverage is.
        eprintln!("error: `--profile` times a program's `#[Test]` methods, not a `.nvst` tree");
        return ExitCode::FAILURE;
    }
    if select.bench {
        // `rule:testing/bench-counters`: a bench is a method of a program, and a case has none.
        eprintln!("error: `--bench` runs a program's `#[Bench]` methods, not a `.nvst` tree");
        return ExitCode::FAILURE;
    }

    let only = match &cases {
        Some(named) => match std::fs::read_to_string(named) {
            Ok(text) => Some(
                text.lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .map(PathBuf::from)
                    .collect::<Vec<_>>(),
            ),
            Err(error) => {
                eprintln!(
                    "error: could not read the case list {}: {error}",
                    named.display()
                );
                return ExitCode::FAILURE;
            }
        },
        None => None,
    };
    if list {
        // Answered from the directory walk alone: no case is read, and no
        // working directory is made.
        return runner::list_cases(paths, only.as_deref(), &select, format);
    }

    let root = match tmp::runner_dir(config) {
        Ok(root) => root,
        Err(code) => return code,
    };
    let mut options = match nvs_test::Options::from_current_exe(root) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("error: could not locate this binary to run cases with: {error}");
            return ExitCode::FAILURE;
        }
    };
    options.filter = select.filter;
    options.shard = select.shard;
    options.only = only;
    // Every process a case starts compiles at this run's level, which `--opt-level` set.
    options.nvs_env.push((
        OPT_LEVEL.to_owned(),
        nvs_codegen::opt_level().name().to_owned(),
    ));
    // And has its probes on when `--probes` turned them on here.
    if nvs_runtime::every_site_probed() {
        options.nvs_env.push((PROBES.to_owned(), "1".to_owned()));
    }
    // And lowers with in-place changes off when `--no-in-place` switched them off here.
    if in_place::is_off() {
        options
            .nvs_env
            .push((in_place::VARIABLE.to_owned(), "1".to_owned()));
    }
    // And compiles every form as written when `--no-cheaper-forms` switched the table off here.
    if in_place::forms_off() {
        options
            .nvs_env
            .push((in_place::FORMS_VARIABLE.to_owned(), "1".to_owned()));
    }
    if let Some(jobs) = jobs {
        options.jobs = jobs.get();
    }
    if let Some(dir) = &record {
        // Absolute, because each case's processes run in a working directory of their own.
        let made = std::fs::create_dir_all(dir).and_then(|()| std::path::absolute(dir));
        match made {
            Ok(dir) => options.record = Some(dir),
            Err(error) => {
                eprintln!(
                    "error: could not use {} to record into: {error}",
                    dir.display()
                );
                return ExitCode::FAILURE;
            }
        }
    }

    if shared_worker {
        match shared::Worker::start(init) {
            Ok(worker) => options.shared = Some(std::sync::Arc::new(worker)),
            Err(error) => {
                eprintln!("error: {error}");
                return ExitCode::FAILURE;
            }
        }
    }

    let mut out = std::io::stdout().lock();
    match nvs_test::run(paths, &options, &mut out) {
        Ok(summary) if summary.is_success() => ExitCode::SUCCESS,
        Ok(_) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

/// `rule:testing/watch-reruns-on-an-edit`: runs the tests of the program at `path`, then runs
/// them again each time a file the last pass's compile looked at changes, until the process is
/// interrupted.
///
/// Each pass names the program again, so a file added to a folder of programs is in the next
/// one. The change is [`script::Rerun`]'s, which is the background check `nvs run` has. It is
/// armed once the compile ends, so a change while the tests run stops the run at the next test
/// (`runner::Flags::stop`), and the next pass starts once the tests already started finish.
///
/// Every pass compiles through one change graph (`nvs_lsp::Session::lean`, the graph `nvs serve`
/// keeps), so a pass parses the files whose text moved and checks those and the files whose
/// read rows moved. Each pass prints how many files it checked.
///
/// **What it spends:** that check's one thread, between passes the trace of the last compile,
/// and the graph: each file's parse, without trivia or syntax index, and its checked output, as
/// `nvs serve` keeps them. Each pass's program and tests are freed when the pass is reported.
fn watch_program_tests(
    path: &std::path::Path,
    tree: &config::Tree,
    select: &runner::Selection,
    flags: &runner::Flags,
    coverage: &coverage::Requested,
) -> ExitCode {
    let setup = match TestSetup::of(tree) {
        Ok(setup) => setup,
        Err(code) => return code,
    };
    let rerun = script::Rerun::start(&tree.snapshot.config);
    let mut session = Some(nvs_lsp::Session::lean());
    // The code and lowering of the last pass, which the next one reuses.
    let mut kept = None;
    let config = whole::Config {
        origins: &tree.snapshot.origins,
        sources: &tree.sources,
    }
    .files();
    // What the change check found moved, which the next pass marks, and when it looked.
    let mut moved: Option<script::Moved> = None;
    loop {
        let program = match Program::named_by(path) {
            Ok(Some(program)) => program,
            Ok(None) => {
                eprintln!("error: {} has no `.nvs` program to test", path.display());
                return ExitCode::FAILURE;
            }
            Err(error) => {
                eprintln!("error: {error}");
                return ExitCode::FAILURE;
            }
        };
        // A pass after a change marks each file the check found moved, and takes every other
        // file's kept text, so it reads and parses only the moved files. Its trace starts when
        // the check looked, so a write after that look is read again by the next check.
        // The first pass reads every file and keeps its text. Under `validate = "hash"` the check
        // names no file, so every pass reads every file.
        let mut started = std::time::SystemTime::now();
        let mut marked = true;
        if let Some(moved) = moved.take()
            && let Some(session) = session.as_mut()
        {
            started = started.min(moved.at);
            match moved.paths {
                Some(paths) => {
                    for path in &paths {
                        session.mark(path);
                    }
                }
                None => marked = false,
            }
        }
        let mut looked = Looked::with_session(session.take(), std::collections::HashSet::new());
        looked.reused = true;
        looked.marked = marked;
        // The store's records seed the first pass, and every pass writes the records of the
        // files it checked, so `nvs test` after the watch checks no file.
        looked.store = cache::from_config(&tree.snapshot.config);
        // The front end takes the store, so whether there is one is read before it runs.
        let stored = looked.store.is_some();
        // A watch places its code per file (`back_end::Settings::watched`).
        looked.lowers = cache::record::Lowers::TestPlaced;
        let checked = program.front_end(
            setup.manifests.clone(),
            setup.backtracking,
            Some(&mut looked),
        );
        session = looked.session.take();
        // A pass whose compile read nothing has nothing to watch.
        if looked.read.is_empty() && looked.missed.is_empty() {
            return match checked {
                Ok(checked) => run_checked_pass(
                    watched_input(checked, flags.count, runner::Cold::default(), None),
                    &program,
                    tree,
                    &setup,
                    runner::Format::Human,
                    select,
                    flags.clone(),
                    coverage,
                ),
                Err(code) => code,
            };
        }
        let files = looked.program.len();
        println!(
            "Checked {} of {files} {}.",
            looked.checked,
            match files {
                1 => "file",
                _ => "files",
            }
        );
        let stop = rerun.arm(program.watched(&looked, started));
        // A folder's entry is made in memory, so only a `.nvs` file has a manifest.
        let entry = match &program {
            Program::File(path) => Some(path.as_path()),
            Program::Directory { .. } => None,
        };
        let manifest = entry
            .filter(|_| stored && runner::reads_whole(flags, select, coverage))
            .map(|entry| back_end::Manifest {
                entry,
                looked: &looked,
                config: &config,
                served: None,
            });
        let cold = runner::Cold {
            rows: looked.rows,
            kept: Some(&mut kept),
            ..runner::Cold::default()
        };
        let code = match checked {
            Ok(checked) => {
                let mut flags = flags.clone();
                flags.stop = Some(stop);
                run_checked_pass(
                    watched_input(checked, flags.count, cold, manifest),
                    &program,
                    tree,
                    &setup,
                    runner::Format::Human,
                    select,
                    flags,
                    coverage,
                )
            }
            Err(code) => code,
        };
        // The trace was armed before the tests ran, and the check compares each file with what
        // the compile read. So an edit made once this line is out reaches the next pass, and so
        // does one made before it. A test that writes a file after reading this line relies on
        // that order.
        println!("\nWaiting for a file to change. Press Ctrl+C to stop.");
        // The lists the pass kept between files are freed while the run waits, so its heap at
        // rest does not depend on which files the last pass checked.
        nvs_lsp::free_thread_spares();
        // A test reads the live heap after each pass. `nvs test --watch` has no reload
        // endpoint, so this line is the only reading, and only a test sets the variable. It is
        // read between two passes of the change check, because a pass allocates while it runs.
        if std::env::var_os("NVS_TEST_HEAP").is_some() {
            let live = rerun.between_passes(nvs_runtime::budget::process_live_bytes);
            eprintln!("heap {live}");
        }
        match rerun.wait() {
            Some(found) => moved = Some(found),
            None => return code,
        }
        println!();
    }
}

/// Runs `program`'s `#[Test]` methods under `tree`, which `nvs test` resolves from the run's
/// configuration and `nvs ext test` from the extension under test.
fn run_program_tests(
    program: &Program,
    tree: &config::Tree,
    format: runner::Format,
    select: &runner::Selection,
    flags: runner::Flags,
    coverage: &coverage::Requested,
) -> ExitCode {
    match TestSetup::of(tree) {
        Ok(setup) => run_program_pass(program, tree, &setup, format, select, flags, coverage),
        Err(code) => code,
    }
}

/// What every pass of a program's tests runs under, made once per process: the tree's outbound
/// TLS client, installed, and its extension set, loaded.
struct TestSetup {
    manifests: Vec<nvs_ext::manifest::Manifest>,
    /// The tree's `[regex] backtracking`, which the suite compiles under.
    backtracking: nvs_types::Backtracking,
    set: std::sync::Arc<nvs_ext::load::Set>,
}

impl TestSetup {
    /// The setup `tree` names. A diagnostic is rendered here, and the `Err` is the exit code.
    fn of(tree: &config::Tree) -> Result<Self, ExitCode> {
        let refuse = |diagnostic| {
            let mut diags = Diagnostics::new();
            diags.report(diagnostic);
            render_diagnostics(&mut diags, &tree.sources);
            ExitCode::FAILURE
        };
        // The same install `run_run` does, for the same reason: a suite runs the program, and a
        // `#[Test]` method reaching an origin asks the anchors the tree named rather than
        // whichever set a first call happened to settle. A process installs it once.
        config::install_tls_client(&tree.snapshot).map_err(refuse)?;
        // The suite is typed against the tree's extension set, as `nvs run` types a program, and
        // a call into one reaches the loaded set through `nvs_runtime::extension` while the suite
        // runs. The whole suite is one request to the set: its tests share the instances.
        let config = &tree.snapshot.config;
        let manifests =
            extensions::manifests(config, &tree.origins, &tree.sources).map_err(refuse)?;
        let set = extensions::loaded(
            config,
            &tree.origins,
            &tree.sources,
            extensions::Requests::One,
        )
        .map_err(refuse)?;
        Ok(Self {
            manifests,
            backtracking: nvs_types::Backtracking::of_config(config),
            set: std::sync::Arc::new(set),
        })
    }
}

/// One run of `program`'s `#[Test]` methods under `setup`: the compile, the tests and the report.
fn run_program_pass(
    program: &Program,
    tree: &config::Tree,
    setup: &TestSetup,
    format: runner::Format,
    select: &runner::Selection,
    flags: runner::Flags,
    coverage: &coverage::Requested,
) -> ExitCode {
    // A session the store's records seed, so a run on an unchanged tree checks no file.
    let mut looked = Looked::with_session(
        Some(nvs_lsp::Session::lean()),
        std::collections::HashSet::new(),
    );
    looked.store = cache::from_config(&tree.snapshot.config);
    // The program's manifest ([`whole`]): an unchanged program's tests start from it, and parse,
    // check and lower no file. A folder's entry is generated in memory and has no file a later
    // start could hash, so only a `.nvs` file reads and writes one.
    let entry = match program {
        Program::File(path) => Some(path.as_path()),
        Program::Directory { .. } => None,
    };
    // The front end takes the session's store, so the manifest keeps its own handle on it.
    let store = looked
        .store
        .clone()
        .filter(|_| runner::reads_whole(&flags, select, coverage));
    let whole_store = store.as_ref().zip(entry);
    // The check decodes the expression facts only of the files whose test part the store
    // lacks, since the suite's lowering reads only those, as `nvs run`'s does.
    let settings = runner::settings(&flags, coverage, setup.backtracking);
    looked.lowers_parts = store.is_some() && settings.reuses_parts();
    looked.lowers = settings.lowers();
    let mut miss = None;
    if let Some((store, entry)) = whole_store {
        match whole::hit_placed(store, settings, entry, flags.count, &setup.manifests) {
            Ok(hit) => {
                let input = test_input_of(hit, entry, flags.count);
                return run_checked_pass(
                    input, program, tree, setup, format, select, flags, coverage,
                );
            }
            Err(why) => miss = Some(why),
        }
    }
    let checked = match program.front_end(
        setup.manifests.clone(),
        setup.backtracking,
        Some(&mut looked),
    ) {
        Ok(checked) => checked,
        Err(code) => return code,
    };
    // `--count`'s line, as `nvs check --count` prints it: what the front end did. The runner
    // prints it once the suite is compiled, with what the lowering and code generation did.
    let line = flags.count.then(|| {
        let line = checked.count_line(None);
        let mut line = match &miss {
            Some(why) => whole::missed(&line, why),
            None => line,
        };
        if whole_store.is_none() {
            let why = if entry.is_none() {
                "folder"
            } else if looked.store.is_none() {
                "no-store"
            } else {
                "flags"
            };
            line.push_str(&format!(
                "\ncompile: no manifest written: {}",
                whole::Unwritten::NotWhole(why)
            ));
        }
        line
    });
    // What the back end reads past the check: the rows hash and the parts the check found, the
    // session that decodes the facts of a file lowered again, and what the manifest is written
    // from, once the suite's unit is in the store, so the next start of this unchanged program
    // checks nothing.
    let cold = runner::Cold {
        rows: looked.rows,
        found: looked.parts.take(),
        session: looked.session.take(),
        kept: None,
    };
    let config = whole::Config {
        origins: &tree.snapshot.origins,
        sources: &tree.sources,
    }
    .files();
    let looked = &looked;
    let manifest = whole_store.map(|(_, entry)| back_end::Manifest {
        entry,
        looked,
        config: &config,
        served: None,
    });
    let input = runner::Input::Checked {
        checked: Box::new(checked),
        cold: Some(Box::new((cold, manifest))),
        line,
    };
    run_checked_pass(input, program, tree, setup, format, select, flags, coverage)
}

/// A `--watch` pass's suite: its check, with `--count`'s line, which the runner prints once the
/// suite is compiled, and `cold`, which holds the code and lowering the watch keeps between
/// passes. A pass writes its parts, its code and, with `manifest`, the program's manifest, so
/// `nvs test` after the watch starts from them. The watch reads no manifest, because it needs
/// the reads of the session it keeps.
fn watched_input<'a>(
    checked: Checked,
    count: bool,
    cold: runner::Cold<'a>,
    manifest: Option<back_end::Manifest<'a>>,
) -> runner::Input<'a> {
    let line = count.then(|| checked.count_line(None));
    runner::Input::Checked {
        checked: Box::new(checked),
        cold: Some(Box::new((cold, manifest))),
        line,
    }
}

/// The suite of `entry` started from its manifest's `hit`: its stored warnings printed as the
/// check printed them, its `--count` line, and the tables the suite reads.
fn test_input_of(hit: whole::Hit, entry: &std::path::Path, count: bool) -> runner::Input<'static> {
    let whole::Hit {
        map,
        mut tables,
        id,
        unit,
        work,
        line,
        ..
    } = hit;
    let mut diags = Diagnostics::new();
    for warning in std::mem::take(&mut tables.warnings) {
        diags.report(warning);
    }
    render_diagnostics(&mut diags, &map);
    if count && let Some(line) = line {
        eprintln!("{}", with_codegen(line, work));
    }
    steps::print(&entry.display());
    let routes = nvs_types::crossing::routes_from(
        &tables.routes,
        tables.links_absolutely,
        std::mem::take(&mut tables.module_links),
    );
    let command =
        (!tables.directory).then(|| (commands_of(&tables.commands), file_stem(Some(entry))));
    runner::Input::Whole(Box::new(runner::Whole {
        query_sites: script::query_sites_from(&tables.query_sites),
        copy_sites: script::copy_sites_from(&tables.copy_sites),
        suited: runner::Suited::of(
            map,
            std::mem::take(&mut tables.tests),
            routes,
            tables.request,
            command,
        ),
        unit,
        id,
    }))
}

/// [`run_program_pass`] after its compile: the tests of `input` and the report.
#[expect(
    clippy::too_many_arguments,
    reason = "run_program_pass' seven, with the compile it made"
)]
fn run_checked_pass(
    input: runner::Input<'_>,
    program: &Program,
    tree: &config::Tree,
    setup: &TestSetup,
    format: runner::Format,
    select: &runner::Selection,
    flags: runner::Flags,
    coverage: &coverage::Requested,
) -> ExitCode {
    let set = std::sync::Arc::clone(&setup.set);
    // Each test's calls run in its own request tree, so its budget and its
    // instances are its own and end with it. The host is this thread's, so
    // each core the run starts installs one of its own over the same set.
    let calling = nvs_runtime::extension::install(std::rc::Rc::new(extensions::Tested(
        std::sync::Arc::clone(&set),
    )));
    // `rule:testing/a-run-can-stop-early-rerun-failures-and-shuffle`: every run records its
    // failed tests, and `--rerun-failed` narrows the selection to the ones the last run recorded.
    let mut flags = flags;
    let mut select = select.clone();
    flags.record_failed = runner::failed_tests_file(program.configured());
    // `rule:testing/tags-and-shards-select-what-runs`: a run that measures coverage writes which
    // code each test reached, and `--since` reads it.
    flags.reached_map = runner::reached_map_file(program.configured());
    if flags.rerun_failed {
        select.only = flags
            .record_failed
            .as_deref()
            .and_then(runner::read_failed_tests);
        if select.only.is_none() {
            let line =
                "No failed tests are recorded for this program, so every selected test runs.";
            match format {
                runner::Format::Human => println!("{line}"),
                runner::Format::Json | runner::Format::Junit => eprintln!("{line}"),
            }
        }
    }
    // `--filter` reaches both suites, and means the same thing in each:
    // `runner::selected` owns the rule and why it is the `.nvst` tree's.
    let code = runner::run(
        input,
        &tree.snapshot,
        Some(set),
        format,
        &select,
        flags,
        coverage,
    );
    drop(calling);
    code
}

/// What `nvs test` compiles when a path names a **program** rather than a
/// `.nvst` case tree.
///
/// The extension is the whole test for a file, and `.nvs` is the only one that
/// passes it. A path Novis will happily compile — the extension is a
/// convention rather than a rule everywhere else — is read as a case tree
/// here, because `nvs test` has to choose one of two suites from the path
/// alone and a guess that looked inside the file would make the choice
/// unpredictable. A directory is read the same way, off the extensions of the
/// files under it.
enum Program {
    /// A `.nvs` file: the program it starts.
    File(PathBuf),
    /// A directory holding `.nvs` files: one program whose entry requires
    /// every one of them that no other one requires, in name order
    /// ([`unrequired`], `rule:testing/a-directory-of-programs-is-one-test-program`).
    Directory { dir: PathBuf, files: Vec<PathBuf> },
}

impl Program {
    /// The program `path` names, or `None` for a `.nvst` case file or a
    /// directory holding no `.nvs` file.
    ///
    /// # Errors
    ///
    /// A directory that cannot be read, and one holding both kinds of file:
    /// the two suites report differently and share no summary, so a tree that
    /// mixes them is run in two invocations rather than guessed at.
    fn named_by(path: &std::path::Path) -> Result<Option<Self>, String> {
        if is_program(path) {
            return Ok(Some(Self::File(path.to_path_buf())));
        }
        if !path.is_dir() {
            return Ok(None);
        }
        let mut files = Vec::new();
        let mut cases = false;
        programs_under(path, &mut files, &mut cases)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if files.is_empty() {
            return Ok(None);
        }
        if cases {
            return Err(format!(
                "{}: a directory holding both `.nvs` programs and `.nvst` cases is run separately, one kind per invocation",
                path.display()
            ));
        }
        Ok(Some(Self::Directory {
            dir: path.to_path_buf(),
            files,
        }))
    }

    /// The path the configuration is folded for: the file, or the directory,
    /// which is what an `[[app]]` block's `root` covers.
    fn configured(&self) -> &std::path::Path {
        match self {
            Self::File(path) | Self::Directory { dir: path, .. } => path,
        }
    }

    /// The checked program, typed against the extension set `extensions` and
    /// compiled under `backtracking`. `looked`, where there is one, is filled
    /// with every path the compile looked at.
    ///
    /// A directory's entry exists only in memory, and sits where
    /// [`Self::entry_path`] puts it, so every `require` in it resolves against
    /// that directory exactly as a written entry's would
    /// (`rule:testing/a-directory-of-programs-is-one-test-program`).
    fn front_end(
        &self,
        extensions: Vec<nvs_ext::manifest::Manifest>,
        backtracking: nvs_types::Backtracking,
        looked: Option<&mut Looked>,
    ) -> Result<Checked, ExitCode> {
        let mut looked = looked;
        // A kept session's map loads each file at the id its kept parse has, and a marked
        // session's map takes each unmarked file's kept text ([`Looked::marked`]).
        let marked = looked.as_deref().is_some_and(|looked| looked.marked);
        let mut session = looked
            .as_deref_mut()
            .and_then(|looked| looked.session.as_mut());
        let start = match session.as_deref_mut() {
            Some(session) if marked => session.map_marked(),
            Some(session) => session.map(),
            None => SourceMap::new(),
        };
        let (map, entry) = match self {
            Self::File(path) => (start, path.clone()),
            Self::Directory { dir, files } => {
                let parses = session.map(nvs_lsp::Session::parses);
                let (entry, text, mut map) = Self::entry_in(dir, files, start, parses);
                map.overlay(&entry, &text);
                (map, entry)
            }
        };
        // `nvs test` asks for the scan, because its tests are the `#[Test]`
        // methods of the folders with `tests`, and no call names them
        // (`rule:testing/test-attribute`).
        let mut checked = front_end_in(
            map,
            &entry,
            None,
            extensions,
            backtracking,
            nvs_hir::Asked {
                strict_docs: false,
                scan: true,
            },
            Sink::Text,
            config::Init::Never,
            looked,
            None,
        )?;
        // A folder's generated entry requires every file, so each one is checked. A test request
        // runs only the file a served request runs, and never a script under `jobs/` or `bin/`.
        // Only a file with the served file's name is resolved, so a directory
        // of tests resolves one path here, not one per file.
        if let Self::Directory { dir, .. } = self {
            checked.directory = true;
            let named = dir.join(nvs_config::mount::IMPLICIT_ENTRY);
            let mut served = None;
            checked.request = checked
                .files
                .iter()
                .map(|file| file.id)
                .find(|&id| {
                    checked.map.file(id).path().is_some_and(|path| {
                        path.file_name()
                            .zip(named.file_name())
                            .is_some_and(|(name, served)| name.eq_ignore_ascii_case(served))
                            && nvs_diagnostics::canonical_key(path)
                                == *served
                                    .get_or_insert_with(|| nvs_diagnostics::canonical_key(&named))
                    })
                })
                .map(|id| nvs_ir::lower::file_script_label(checked.map.file(id)));
        }
        Ok(checked)
    }

    /// What `--watch` checks after a pass whose compile began at `started`
    /// and looked at `looked`. A folder of programs also has the folders its
    /// files are in checked, so a new file starts a pass too.
    fn watched(&self, looked: &Looked, started: std::time::SystemTime) -> script::Watched {
        match self {
            Self::File(path) => script::Watched::new(path, looked, started, false, &[]),
            Self::Directory { dir, files } => {
                let dirs: std::collections::BTreeSet<PathBuf> = std::iter::once(dir.clone())
                    .chain(
                        files
                            .iter()
                            .filter_map(|file| file.parent().map(PathBuf::from)),
                    )
                    .collect();
                let dirs: Vec<PathBuf> = dirs.into_iter().collect();
                script::Watched::new(&Self::entry_path(dir, files), looked, started, true, &dirs)
            }
        }
    }

    /// Where the entry of a directory of programs would sit: under a name no
    /// file under the directory carries, so the overlay never replaces a real
    /// file's bytes.
    fn entry_path(dir: &std::path::Path, files: &[PathBuf]) -> PathBuf {
        let mut name = String::from("#tests.nvs");
        while files
            .iter()
            .any(|file| file.file_name().is_some_and(|f| f == name.as_str()))
        {
            name.insert(0, '#');
        }
        dir.join(name)
    }

    /// The entry a directory of programs runs from: where it would sit, and
    /// its text, one `require` per file of `files` that no other one requires.
    /// It never exists on disk, and `nvs test` and `nvs check` both read it.
    ///
    /// The map is `start`, which a kept session pinned, with every file of
    /// `files` that loaded, under the path the compile loads it by, so the
    /// compile reads none of them again.
    fn entry_in(
        dir: &std::path::Path,
        files: &[PathBuf],
        start: SourceMap,
        parses: Option<&mut dyn nvs_hir::Parses>,
    ) -> (PathBuf, String, SourceMap) {
        let entry = Self::entry_path(dir, files);
        let mut map = start.reading_once();
        let roots = unrequired(&entry, dir, files, &mut map, parses);
        let text = directory_entry(dir, &roots);
        (entry, text, map)
    }
}

/// Whether `path` carries the `.nvs` extension.
fn is_program(path: &std::path::Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("nvs"))
}

/// Collects every `.nvs` file under `dir`, directories walked in name order,
/// and notes in `cases` whether a `.nvst` case sits among them. A folder below
/// `dir` that `nvs_test::is_walked` refuses, a cache or a package, adds nothing.
fn programs_under(
    dir: &std::path::Path,
    into: &mut Vec<PathBuf>,
    cases: &mut bool,
) -> std::io::Result<()> {
    let sorted = |dir: &std::path::Path| -> std::io::Result<std::vec::IntoIter<PathBuf>> {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<std::io::Result<_>>()?;
        entries.sort();
        Ok(entries.into_iter())
    };
    // One sorted listing per open directory, rather than recursion, so a
    // tree of any depth walks in constant stack and in the same order.
    let mut open = vec![sorted(dir)?];
    while let Some(entries) = open.last_mut() {
        let Some(entry) = entries.next() else {
            open.pop();
            continue;
        };
        // `nvs_test::discover`'s rules: a linked folder is not walked, and
        // `nvs_test::is_walked` keeps out a cache and a package's folder.
        if std::fs::symlink_metadata(&entry).is_ok_and(|meta| meta.is_dir()) {
            if nvs_test::is_walked(&entry) {
                open.push(sorted(&entry)?);
            }
        } else if is_program(&entry) {
            into.push(entry);
        } else if entry.extension().is_some_and(|ext| ext == "nvst") {
            *cases = true;
        }
    }
    Ok(())
}

/// Whether `path` is a directory with a `.nvst` file anywhere under it. A
/// directory that cannot be read holds none, and [`Program::named_by`] then
/// names the error.
fn holds_cases(path: &std::path::Path) -> bool {
    let mut files = Vec::new();
    let mut cases = false;
    path.is_dir() && programs_under(path, &mut files, &mut cases).is_ok() && cases
}

/// The files of a directory of programs that no other file in it requires, in
/// the order [`programs_under`] found them.
///
/// `require` runs every time it is reached, and `Core\Test::request` runs the
/// program's statements, so an entry that required a file another file in the
/// directory requires too would run that file twice per request: a project's
/// entry file, required by the project and again by a `tests/bootstrap.nvs`.
/// The edges are the ones the name-resolution walk resolves
/// ([`nvs_hir::Loaded::requires`]), so this agrees with the build on what a
/// path names. A directory where no file's text holds `require` has no edge
/// to find and walks nothing; any other pays one walk without the type phase,
/// and its diagnostics are dropped because the real compile reports them.
///
/// `map` is a [`SourceMap::loading_once`] map, and each file is loaded into it
/// under its resolved path, which is the path the walk and the compile load it
/// by. So each file is read once for this test, the walk and the compile. The
/// entry is forgotten again, because the compile's entry has other text.
///
/// `parses` is the session's parse cache, where the caller keeps one, so the
/// walk parses only the files whose text moved since the last walk, and the
/// compile after it parses none of them again.
fn unrequired(
    entry: &std::path::Path,
    dir: &std::path::Path,
    files: &[PathBuf],
    map: &mut SourceMap,
    parses: Option<&mut dyn nvs_hir::Parses>,
) -> Vec<PathBuf> {
    // Every file is loaded, not only those up to the first that requires
    // something, so the compile reads none of them again. Each keeps the
    // canonical path it was resolved to as its key, so the session's parse
    // cache and the store's records do not resolve it again.
    let requiring = files
        .iter()
        .filter(|file| {
            nvs_hir::requires::canonicalize(file)
                .and_then(|path| map.load_keyed(&path).ok())
                .is_some_and(|id| map.file(id).text().contains("require"))
        })
        .count();
    if requiring == 0 {
        return files.to_vec();
    }
    map.overlay(entry, directory_entry(dir, files));
    let Ok(id) = map.load(entry) else {
        return files.to_vec();
    };
    map.forget(entry);
    let mut diags = Diagnostics::new();
    let stmts = parse_file(map.file(id), &mut diags);
    let (_, loaded, _) = nvs_hir::resolve_program_borrowing(
        id,
        stmts,
        map,
        nvs_hir::CoreRoster::Trusted,
        &mut diags,
        &[],
        parses,
    );
    // A file is resolved only when its name is the name of a file another one
    // requires, so a directory where one file requires the bootstrap resolves
    // two paths, not one per file.
    let targets: Vec<&std::path::Path> = loaded
        .iter()
        .filter(|file| file.id != id)
        .flat_map(|file| file.requires.iter().map(|&(_, target)| target))
        .filter_map(|target| map.file(target).path())
        .collect();
    let mut required: Option<std::collections::HashSet<PathBuf>> = None;
    files
        .iter()
        .filter(|file| {
            !targets.iter().any(|target| {
                target
                    .file_name()
                    .zip(file.file_name())
                    .is_some_and(|(target, file)| target.eq_ignore_ascii_case(file))
            }) || !required
                .get_or_insert_with(|| {
                    targets
                        .iter()
                        .map(|target| nvs_diagnostics::canonical_key(target))
                        .collect()
                })
                .contains(&nvs_diagnostics::canonical_key(file))
        })
        .cloned()
        .collect()
}

/// The entry a directory of programs is run through: one `require` per file,
/// in the order [`programs_under`] found them, each path relative to `dir` and
/// spelled with `/`, which a literal path accepts on every platform.
///
/// Under `nvs test` the entry's statements never run, so the requires only
/// bring each file into the compile. A file in the directory that declares
/// the `autoload` map, or requires the file that does, gives the whole
/// directory that map: run over a project's root, that is the project's own
/// entry file.
fn directory_entry(dir: &std::path::Path, files: &[PathBuf]) -> String {
    let mut text = String::from("<?nvs\n");
    for file in files {
        let relative = file.strip_prefix(dir).unwrap_or(file);
        let spelled: Vec<String> = relative
            .components()
            .map(|part| {
                part.as_os_str()
                    .to_string_lossy()
                    .replace('\\', "\\\\")
                    .replace('\'', "\\'")
            })
            .collect();
        text.push_str("require '");
        text.push_str(&spelled.join("/"));
        text.push_str("';\n");
    }
    text
}

/// Where a front end's diagnostics go, and in which rendering.
///
/// The command chooses one for the whole run, which is why no call site names
/// a rendering: two of them in one run would put a document and a rendered
/// snippet on the same standard output.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sink {
    /// The terminal rendering, on standard error. Every command's default.
    Text,
    /// The serving compile's: the terminal rendering on standard error, as [`Sink::Text`], and
    /// the first error kept for [`take_first_error`], which a reload's reply names.
    Serve,
    /// `nvs check`'s: the terminal rendering, or with `json` the document on
    /// standard output, and what `--deny` reads kept in [`check::keep`].
    /// `list_todos` prints every todo; `read_todos` reads them for `--deny
    /// todo` without printing them.
    Check {
        json: bool,
        list_todos: bool,
        read_todos: bool,
    },
    /// One pass of `nvs check --fix`: nothing printed, and the safe edits kept
    /// in [`check::keep`].
    Fix,
    /// `nvs agent hook`'s report: the errors alone, kept for the hook to give
    /// back to the agent in its tool's JSON ([`agent::keep_errors`]).
    Hook,
}

/// Renders `diags` into the sink in force.
///
/// The text half prints nothing when there is nothing to say; the JSON half
/// always prints a document, because a consumer parsing standard output would
/// read an empty one as a crash.
fn emit_diagnostics(diags: &mut Diagnostics, map: &SourceMap, sink: Sink) {
    match sink {
        Sink::Text => render_diagnostics(diags, map),
        Sink::Serve => {
            keep_first_error(diags, map);
            render_diagnostics(diags, map);
        }
        Sink::Check {
            json,
            list_todos,
            read_todos,
        } => {
            let todos = if list_todos || read_todos {
                check::todos(map)
            } else {
                Vec::new()
            };
            let listed = if list_todos { &todos[..] } else { &[] };
            if json {
                diags.sort_by_position();
                println!("{}", check::document(diags.iter(), map, listed));
            } else {
                render_diagnostics(diags, map);
                for todo in listed {
                    println!("{}", todo.line());
                }
            }
            check::keep(check::Found {
                deprecated: check::uses_deprecated(diags.iter(), map),
                todo: todos.iter().any(|todo| !todo.vendored),
                edits: Vec::new(),
            });
        }
        Sink::Fix => {
            diags.sort_by_position();
            check::keep(check::Found {
                edits: check::safe_edits(diags.iter(), map),
                ..check::Found::default()
            });
        }
        Sink::Hook => agent::keep_errors(diags, map),
    }
}

/// One error of a program or a configuration file: the file it is in, its line from 1, and its
/// one-line message. `file` is empty and `line` is `0` where the error has no place in a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Located {
    pub(crate) file: String,
    pub(crate) line: usize,
    pub(crate) message: String,
}

/// Where `diagnostic` points in `map`, with its message.
pub(crate) fn locate(diagnostic: &nvs_diagnostics::Diagnostic, map: &SourceMap) -> Located {
    let at = diagnostic
        .primary_span()
        .and_then(|span| Some((map.get(span.file)?, span)));
    Located {
        file: at.map_or_else(String::new, |(file, _)| file.name().to_owned()),
        line: at.map_or(0, |(file, span)| file.line_col(span.start).0 + 1),
        message: diagnostic.message.clone(),
    }
}

thread_local! {
    /// The first error [`Sink::Serve`] rendered on this thread since [`take_first_error`] last
    /// ran. A compile runs its front end on the thread that asked for it, so the caller takes
    /// it right after.
    static FIRST_ERROR: std::cell::RefCell<Option<Located>> =
        const { std::cell::RefCell::new(None) };
}

/// Keeps the first error in `diags`, by position, unless an earlier render on this thread kept
/// one already.
fn keep_first_error(diags: &mut Diagnostics, map: &SourceMap) {
    diags.sort_by_position();
    let first = diags
        .iter()
        .find(|diagnostic| {
            matches!(
                diagnostic.severity,
                nvs_diagnostics::Severity::Error | nvs_diagnostics::Severity::Bug
            )
        })
        .map(|diagnostic| locate(diagnostic, map));
    FIRST_ERROR.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            *slot = first;
        }
    });
}

/// The first error [`Sink::Serve`] kept on this thread, and nothing kept after it.
pub(crate) fn take_first_error() -> Option<Located> {
    FIRST_ERROR.with(|slot| slot.borrow_mut().take())
}

/// Hands `map` every `secret` literal of the program, so no diagnostic's
/// snippet prints one (`rule:security/redaction-reaches-the-tools-own-renderings`).
///
/// Only when there is a diagnostic to render: the walk is one tree per loaded
/// file, and a program that compiles clean prints no snippet to protect.
/// Gives `checked` the expression facts of every file its check kept encoded, before a lowering
/// of the whole program reads them. The run's handle on the session's interner is dropped first,
/// so the decode interns into it without a copy, and is taken again after. `false` where a
/// stored record's facts do not decode.
fn complete_facts(checked: &mut Checked, looked: Option<&mut Looked>) -> bool {
    match looked.and_then(|looked| looked.session.as_mut()) {
        Some(session) => complete_session_facts(checked, session),
        None => true,
    }
}

/// [`complete_facts`] from the session the check ran in, which a server holds apart from its
/// [`Looked`] until its lowering ends.
pub(crate) fn complete_session_facts(
    checked: &mut Checked,
    session: &mut nvs_lsp::Session,
) -> bool {
    let files: Vec<&nvs_diagnostics::SourceFile> = checked
        .files
        .iter()
        .map(|file| checked.map.file(file.id))
        .collect();
    match fold_pending_facts(session, &files, &mut checked.exprs, &mut checked.interner) {
        Some(folded) => {
            checked.facts += folded;
            true
        }
        None => false,
    }
}

/// Folds into `exprs` the expression facts `session` still holds encoded for `files`, and gives
/// how many tables it folded. The handle `interner` is dropped first, so the decode interns into
/// the session's interner without a copy, and is taken again after. `None` where a stored
/// record's facts do not decode.
fn fold_pending_facts(
    session: &mut nvs_lsp::Session,
    files: &[&nvs_diagnostics::SourceFile],
    exprs: &mut nvs_types::ExprTypeTable,
    interner: &mut std::sync::Arc<nvs_types::TypeInterner>,
) -> Option<usize> {
    if !session.facts_pending(files) {
        return Some(0);
    }
    *interner = std::sync::Arc::default();
    let tables = session.take_pending_facts(files);
    *interner = session.shared_interner();
    let mut folded = 0;
    for table in tables? {
        folded += 1;
        exprs.fold_facts(table);
    }
    Some(folded)
}

fn render_diagnostics(diags: &mut Diagnostics, map: &SourceMap) {
    if diags.is_empty() {
        return;
    }
    diags.sort_by_position();
    // A Windows console shows escape sequences as text until it is told to
    // interpret them, so the test is whether standard error will, not only
    // whether it is a terminal.
    let renderer = Renderer::new().with_color(
        std::env::var_os("NO_COLOR").is_none()
            && nvs_runtime::terminal::interprets_escapes(nvs_runtime::terminal::Stream::Err),
    );
    let mut out = Vec::new();
    renderer
        .render_all(diags.iter(), map, &mut out)
        .expect("rendering to an in-memory buffer cannot fail");
    eprint!("{}", String::from_utf8_lossy(&out));
}

/// Reports a source file [`SourceMap::load`] could not read, into `sink`.
///
/// A file that is not UTF-8 is `E0006`, pointed at its first byte that is not,
/// in a map of its own that holds the file's text with each such byte replaced
/// by U+FFFD — the caller's map never sees that text. Every other read error,
/// and a file too large to load, is the uncoded `could not read` line.
fn report_unreadable(path: &std::path::Path, err: &std::io::Error, sink: Sink) {
    let fits = |len: usize| len <= nvs_diagnostics::MAX_SOURCE_LEN;
    if err.kind() == std::io::ErrorKind::InvalidData
        && std::fs::metadata(path).is_ok_and(|meta| usize::try_from(meta.len()).is_ok_and(fits))
        && let Ok(bytes) = std::fs::read(path)
        && let Err(bad) = std::str::from_utf8(&bytes)
        && let text = String::from_utf8_lossy(&bytes).into_owned()
        && fits(text.len())
        && let Ok(at) = u32::try_from(bad.valid_up_to())
    {
        let mut map = SourceMap::new();
        let id = map.add(path.display().to_string(), text);
        // U+FFFD, the character the bad byte was replaced by, is three bytes.
        let replacement = 3;
        let mut diags = Diagnostics::new();
        diags.report(
            nvs_diagnostics::Diagnostic::error(
                nvs_diagnostics::code::E_INVALID_UTF8,
                format!("`{}` is not valid UTF-8", path.display()),
            )
            .with_primary(
                nvs_diagnostics::Span::new(id, at, at + replacement),
                "this byte is not UTF-8",
            ),
        );
        emit_diagnostics(&mut diags, &map, sink);
        return;
    }
    eprintln!("error: could not read {}: {err}", path.display());
}

/// Renders an internal compiler error on standard error as `E0901`, with
/// `message` as its text.
///
/// Every [`nvs_codegen::CodegenError`] comes here, `Unsupported` among them: a
/// construct the checker accepted and the compiler cannot lower is a bug in
/// Novis, never in the program, and `E0901` is the one code for that.
fn report_internal(message: impl Into<String>) {
    render_diagnostics(&mut internal_error(message), &SourceMap::new());
}

/// [`report_internal`]'s diagnostic, which has no span because the program's
/// source is not where the fault is.
fn internal_error(message: impl Into<String>) -> Diagnostics {
    let mut diags = Diagnostics::new();
    diags.report(nvs_diagnostics::Diagnostic::error(
        nvs_diagnostics::code::E_INTERNAL,
        message,
    ));
    diags
}

#[cfg(test)]
mod tests {
    use super::{Cli, inbound_of, initializes, prepares, unaccepted};
    use clap::{CommandFactory as _, Parser as _};

    /// A command line as the words a shell would hand over: split on spaces,
    /// with a double-quoted run kept as one word.
    pub(crate) fn words(line: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut word = String::new();
        let mut quoted = false;
        for character in line.chars() {
            match character {
                '"' => quoted = !quoted,
                ' ' if !quoted => {
                    if !word.is_empty() {
                        out.push(std::mem::take(&mut word));
                    }
                }
                other => word.push(other),
            }
        }
        if !word.is_empty() {
            out.push(word);
        }
        out
    }

    /// The banner's first line is `README.md`'s H1, word for word, as
    /// `rule:packaging/the-banner-states-the-build` says. The underline is the
    /// only thing the two may differ by.
    #[test]
    fn the_banner_opens_with_the_readme_title() {
        let readme = include_str!("../../../README.md");
        let title = readme
            .lines()
            .find_map(|line| line.strip_prefix("# "))
            .expect("README.md has an H1");
        let header = super::header();
        let first = header.lines().next().expect("a banner line");
        let name = super::Style::new().effects(super::Effects::UNDERLINE);
        let plain = first
            .replace(&name.render().to_string(), "")
            .replace(&name.render_reset().to_string(), "");
        assert_eq!(plain, title);
    }

    /// A stored argv this binary would answer with a usage error is refused at
    /// install, because a service manager starts it with no console to write
    /// that error to. `serve` with no entry file is a command line this binary
    /// takes, and whether it has anything to serve is the installer's question
    /// of the configuration.
    #[test]
    fn an_argv_this_binary_would_not_run_is_named_as_unaccepted() {
        let argv = |line: &str| words(line);
        let why = unaccepted(&argv("run --config /srv/shop/nvs.toml")).expect("no entry file");
        assert!(why.contains("<FILE>"), "{why}");
        assert!(!why.contains("Usage"), "{why}");
        assert_eq!(unaccepted(&argv("serve --config /srv/shop/nvs.toml")), None);
        assert_eq!(
            unaccepted(&argv("serve --help")).as_deref(),
            Some("it prints help and exits")
        );
        assert_eq!(
            unaccepted(&argv(
                "serve /srv/shop/index.nvs --config /srv/shop/nvs.toml"
            )),
            None
        );
    }

    /// The half of [`initializes`]'s table that writes no configuration file, read through the
    /// parser so the case names the command line rather than a variant: `nvs config check` and
    /// `nvs config dump` audit a tree, and an audit that creates the file it is auditing reports
    /// on its own output; `nvs lsp` resolves a tree per document and never writes one.
    ///
    /// [`prepares`] is asserted beside it: the project commands and `nvs lsp` create the data
    /// folder, and the read-only commands never do. The project commands are asserted too, because
    /// the decision this pins is the **split** — a table that silently lost a row would pass a case
    /// that only checked one side.
    #[test]
    fn config_check_and_dump_and_lsp_never_write() {
        let command = |argv: &[&str]| {
            Cli::try_parse_from(argv)
                .expect("the fixture is a command line `nvs` takes")
                .command
                .expect("a subcommand was named")
        };
        let writes = |argv: &[&str]| initializes(&command(argv));
        let creates = |argv: &[&str]| prepares(&command(argv));

        assert!(!writes(&["nvs", "config", "check"]));
        assert!(!writes(&["nvs", "config", "dump"]));
        assert!(!writes(&["nvs", "lsp"]));
        // The explicit door writes the file itself and resolves no tree, so it reaches no step 4
        // to be a project command at.
        assert!(!writes(&["nvs", "init"]));

        for project in [
            &["nvs", "run", "app.nvs"][..],
            &["nvs", "serve", "app.nvs"],
            &["nvs", "test", "app.nvs"],
            &["nvs", "build", "--openapi", "app.nvs"],
            &["nvs", "check", "app.nvs"],
            &["nvs", "dap"],
        ] {
            assert!(writes(project), "{project:?}");
            assert!(creates(project), "{project:?}");
        }

        assert!(creates(&["nvs", "lsp"]));
        // `nvs init` sets the data folder up with the same call `nvs run` makes.
        assert!(creates(&["nvs", "init"]));
        assert!(creates(&["nvs", "debug"]));
        assert!(!writes(&["nvs", "debug"]));
        for read_only in [
            &["nvs", "config", "check"][..],
            &["nvs", "config", "dump"],
            &["nvs", "tmp", "clean"],
            &["nvs", "service", "status", "shop"],
        ] {
            assert!(!creates(read_only), "{read_only:?}");
        }
    }

    /// `--data` is global, so it parses before or after the subcommand, and a relative path
    /// resolves against the working directory while an absolute one is kept as it is.
    #[test]
    fn the_data_flag_resolves_against_the_working_directory() {
        let data = |argv: &[&str]| {
            Cli::try_parse_from(argv)
                .expect("the fixture is a command line `nvs` takes")
                .data
        };
        let cwd = std::path::PathBuf::from(if cfg!(windows) { r"C:\work" } else { "/work" });
        let absolute = cwd.join("elsewhere").join("data");

        let before = data(&["nvs", "--data", "local", "run", "app.nvs"]);
        assert_eq!(before.as_deref(), Some(std::path::Path::new("local")));
        let after = data(&["nvs", "run", "--data", "local", "app.nvs"]);
        assert_eq!(after, before, "the flag is global");
        let located = nvs_config::data::Folder::locate(before.as_deref(), &cwd)
            .expect("a named folder is always located");
        assert_eq!(located.root(), cwd.join("local"));
        assert_eq!(located.config_file(), cwd.join("local").join("nvs.toml"));

        let named = data(&[
            "nvs",
            "--data",
            absolute.to_str().expect("a UTF-8 fixture"),
            "check",
            "app.nvs",
        ]);
        let located = nvs_config::data::Folder::locate(named.as_deref(), &cwd)
            .expect("a named folder is always located");
        assert_eq!(located.root(), absolute, "an absolute path is kept");

        assert_eq!(data(&["nvs", "run", "app.nvs"]), None, "no flag, no path");
    }

    /// One field line off the carrier, as text, so the assertions below read as
    /// the case's own lines.
    fn field(inbound: &nvs_runtime::Inbound, name: &str) -> Option<String> {
        inbound
            .headers()
            .find(|(field, _)| *field == name)
            .map(|(_, value)| String::from_utf8_lossy(value).into_owned())
    }

    /// A case's request sections become a carrier through
    /// [`nvs_runtime::InboundSpec`], and every section it wrote is answerable
    /// off the result.
    ///
    /// The whole crossing in one call, because this is the only place it is
    /// visible: `nvs_test::case::parse` reads the sections, `request::render`
    /// writes the file a runner would leave beside the case, and
    /// [`inbound_of`] builds it. It is asked here rather than in `nvs-test`,
    /// which has no dependencies on purpose and so can never name the builder,
    /// and rather than through the built binary, which would report a program's
    /// output instead of the carrier's fields.
    ///
    /// The two the file *states* — the peer's address and the scheme — are
    /// asserted beside the two the body *derives*, since a builder that filled
    /// a carrier in itself would have had to derive the second pair a second
    /// time and could disagree with the renderer about it.
    #[test]
    fn the_request_sections_build_an_inbound_spec() {
        let case = nvs_test::case::parse(
            std::path::Path::new("sections.nvst"),
            "--TEST--\nevery request section at once\n--FILE--\n<?nvs\necho 1;\n\
             --GET--\nq=novis\n--POST--\nname=ada\n--COOKIE--\nsid=abc123\n\
             --HEADERS--\nAccept: application/json\n--CLIENT_IP--\n203.0.113.9\n\
             --SCHEME--\nhttps\n--EXPECT--\n1\n",
        )
        .expect("the case parses");
        let request = case.request.as_ref().expect("the case describes a request");
        let inbound =
            inbound_of(&nvs_test::request::render(request), None).expect("the file reads back");

        assert_eq!(inbound.method(), "POST", "a case with a body sends one");
        assert_eq!(inbound.path(), "/");
        assert_eq!(inbound.query(), "q=novis", "`--GET--` is the query string");
        assert_eq!(
            field(&inbound, "accept").as_deref(),
            Some("application/json"),
            "`--HEADERS--` arrives lower-cased, which is how a served request carries a field"
        );
        assert_eq!(
            field(&inbound, "cookie").as_deref(),
            Some("sid=abc123"),
            "`--COOKIE--` is what the case describes and one field line is how it travels"
        );
        assert_eq!(
            field(&inbound, "content-type").as_deref(),
            Some("application/x-www-form-urlencoded"),
            "`--POST--` says what it encodes to by being pairs"
        );
        assert_eq!(
            field(&inbound, "content-length").as_deref(),
            Some("8"),
            "and the octets say how many of them there are"
        );
        assert!(
            inbound.has_body(),
            "the body reaches the carrier as a body, not as a field line"
        );
        assert_eq!(
            inbound.client(),
            Some("203.0.113.9".parse().expect("a literal address")),
            "`--CLIENT_IP--` is the address the walk settled on, stated rather than derived"
        );
        assert_eq!(
            inbound.scheme(),
            nvs_runtime::Scheme::Https,
            "`--SCHEME--` is a claim only a section can make"
        );
        assert_eq!(inbound.mount_prefix(), "", "a case names no mount");
        assert!(inbound.mount_captures().is_empty());
    }

    /// A file naming a mount reaches the carrier with the prefix and the
    /// captures a served request's door would have written, which is what
    /// `Core\Request::mount()` reads.
    #[test]
    fn a_request_file_naming_a_mount_carries_it_to_the_inbound() {
        let inbound = inbound_of(
            "--METHOD--\nGET\n--PATH--\n/orders\n--MOUNT--\n/shop\nacme\n",
            None,
        )
        .expect("the file reads");
        assert_eq!(inbound.mount_prefix(), "/shop");
        assert_eq!(
            inbound
                .mount_captures()
                .iter()
                .map(AsRef::as_ref)
                .collect::<Vec<&str>>(),
            ["acme"]
        );
        assert_eq!(inbound.path(), "/orders", "the path stays the stripped one");
    }

    /// Help text with every run of whitespace collapsed to one space.
    ///
    /// `clap`'s `wrap_help` breaks a line wherever the terminal width falls, so
    /// a token asserted against the rendering as written would fail for the
    /// width of the box it was rendered in rather than for the sentence.
    fn one_line(text: &str) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// `serve`'s help names all three subsystems the one process runs, in the
    /// listing line and in the command's own `--help` alike.
    ///
    /// `rule:concurrency/one-process-serves-requests-schedules-and-jobs` is what
    /// has to be readable here: an operator who reads the accept loop alone goes
    /// looking for a second thing to install for their schedules and their jobs,
    /// and there is nothing to find. Both renderings are asserted because they
    /// are read at different moments — the listing line is what `nvs --help`
    /// prints before anyone has decided this is the command, and the long help
    /// only afterwards, so a paragraph naming the three under a first line that
    /// does not is still the wrong sentence in the place it is read.
    #[test]
    fn the_serve_help_names_requests_schedules_and_queue_workers() {
        /// One subsystem, and the word the help has to carry for it.
        const NAMED: [(&str, &str); 4] = [
            ("the accept loop", "requests"),
            ("the ticker", "[[schedule]]"),
            ("the queue the workers drain", "[queue]"),
            ("the tasks that drain it", "workers"),
        ];

        let mut cli = Cli::command();
        let serve = cli
            .find_subcommand_mut("serve")
            .expect("`nvs serve` is a subcommand");
        let listing = one_line(
            &serve
                .get_about()
                .expect("the subcommand is listed with a description")
                .to_string(),
        );
        let long = one_line(&serve.render_long_help().to_string());

        for (rendering, text) in [("the listing line", &listing), ("`serve --help`", &long)] {
            for (subsystem, word) in NAMED {
                assert!(
                    text.contains(word),
                    "{rendering} does not name {subsystem}: no `{word}` in {text:?}"
                );
            }
        }
    }

    /// The command is spelled `serve`, and `service` is the platform's
    /// service-manager namespace beside it rather than a second name for it.
    ///
    /// `rule:concurrency/one-process-serves-requests-schedules-and-jobs`
    /// settles the question the sentence above raises: naming three subsystems is what a rename would have been asked to
    /// buy, and it buys it for free. `service` is already taken by
    /// `rule:packaging/a-service-is-one-stored-argv`, whose argv is written into
    /// units on disk, so a rename into it would invalidate deployments as well
    /// as collide. The two are told apart by shape rather than by name here: one
    /// takes the file every request runs, the other takes a verb.
    #[test]
    fn the_command_is_still_spelled_serve_and_service_is_still_the_other_namespace() {
        let cli = Cli::command();
        let names: Vec<&str> = cli.get_subcommands().map(clap::Command::get_name).collect();

        assert!(
            names.contains(&"serve"),
            "the command is `nvs serve` and nothing else: {names:?}"
        );
        assert!(
            !names.contains(&"daemon"),
            "`daemon` is a noun in a list of verbs: {names:?}"
        );

        let serve = cli.find_subcommand("serve").expect("`nvs serve` is listed");
        assert!(
            serve.get_positionals().any(|arg| arg.get_id() == "file"),
            "`serve` takes the file every request runs"
        );
        assert!(
            serve.get_subcommands().next().is_none(),
            "`serve` is the whole command, not a namespace of verbs"
        );

        let service = cli
            .find_subcommand("service")
            .expect("`nvs service` is the platform service manager's namespace");
        assert!(
            service.get_subcommands().next().is_some(),
            "`service` is a namespace, so the work is in its verbs"
        );
        assert!(
            service.get_positionals().all(|arg| arg.get_id() != "file"),
            "`service` acts on a registered server, never on a file to serve"
        );
    }

    /// An internal compiler error renders as `E0901` with the error's text, and
    /// ends with the `nvs agent show` line every coded diagnostic ends with.
    #[test]
    fn an_internal_compiler_error_is_e0901() {
        let diags = super::internal_error("the script frame was not compiled");
        let mut out = Vec::new();
        nvs_diagnostics::Renderer::new()
            .with_color(false)
            .render_all(diags.iter(), &nvs_diagnostics::SourceMap::new(), &mut out)
            .expect("rendering to an in-memory buffer cannot fail");
        let text = String::from_utf8(out).expect("the rendering is UTF-8");
        assert!(
            text.starts_with("error[E0901]: the script frame was not compiled\n"),
            "{text}"
        );
        assert!(text.contains(nvs_diagnostics::AGENT_SHOW_LINE), "{text}");
    }
}
