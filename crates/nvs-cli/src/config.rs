//! `nvs config` — `rule:config/check-and-dump-audit-the-tree-offline`'s offline audit of the configuration tree, and
//! the two readers this binary resolves that tree through: [`ServedFiles`] for `nvs serve` and
//! each reload it runs, and [`LocalFiles`] for every other command.
//!
//! `rule:config/check-and-dump-audit-the-tree-offline` puts `check` beside `dump` for one stated reason: `rule:config/later-wins-and-every-override-is-recorded`'s
//! later-wins precedence "is only safe while it is auditable", so the reporting
//! is part of that decision rather than tooling around it. [`check`] answers
//! whether a tree resolves at all and what it holds in summary; [`dump`] answers
//! what every key resolved to and where it was written, which is the obligation
//! `rule:config/later-wins-and-every-override-is-recorded` attaches to letting an include override the file that pulled it in. Both
//! are offline and need no server, which is what lets a tree be validated in CI
//! before it is deployed.
//!
//! ## The ownership check runs only with `--as`
//!
//! `rule:config/the-ownership-check-runs-where-it-can-be-answered` asks whether
//! a file is owned by **the account the runtime runs as** and unwritable by
//! anyone else. The account running `nvs config check` is usually not that
//! account, so plain `check` reads through [`LocalFiles`], without the check,
//! and reports what is decidable offline: syntax, unknown keys, a duplicate key
//! within one file, an include cycle, a missing include, and the precedence the
//! tree flattens to. A check judged for the auditor would refuse trees the
//! server accepts and pass trees it refuses.
//!
//! `check --as <account>` names the account the question is about, and reads
//! through `nvs_config::resolve::JudgedFor` that account: the same
//! `trust::check_as` that `nvs serve` runs at boot, so the two cannot drift. It
//! judges the files on this machine as they are now, and the rule names what
//! that does not see. `dump` takes no `--as`: it lists keys, and `check` is the
//! verdict.
//!
//! # What it costs
//!
//! [`install_tls_client`] runs at every start of `nvs run`, with or without an
//! `[tls.client]` table. Counted on a one-line program in a debug build, it
//! is 18 allocations and 33 KB, under 0.1% of the start's allocations, with no
//! file read and no thread. Building the client at its first handshake would
//! save no more than that, so the client is built at the start.
//!

use std::ffi::OsStr;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use nvs_diagnostics::{Diagnostic, Diagnostics, SourceMap};

use crate::render_diagnostics;

/// Audit the configuration tree without running anything.
///
/// A namespace of its own rather than part of `nvs check`, which checks
/// *source*: a configuration tree and a program are audited separately.
// `rule:config/check-and-dump-audit-the-tree-offline` separates the two.
#[derive(clap::Args)]
pub(crate) struct Args {
    #[command(subcommand)]
    command: Command,
}

/// `nvs config`'s own subcommands.
///
/// `rule:config/check-and-dump-audit-the-tree-offline` names `check` and `dump`, and this enum
/// holds both. `host-key` is here because its output is a line of `nvs.toml`. It is the one
/// subcommand that reads the network, and it reads no configuration file.
#[derive(clap::Subcommand)]
enum Command {
    /// Resolve the configuration tree and report what it holds, exiting
    /// non-zero on any refusal.
    ///
    /// Offline: it reads the files and nothing else, so a tree is validated in
    /// CI before it is deployed.
    // What the audit deliberately does not assert is this module's doc.
    Check {
        /// The files to read, in order. This is the same list `--config` takes.
        /// With no file named, `./nvs.toml` is read. If there is none, the data
        /// folder's `nvs.toml` is read. If there is neither, the default
        /// settings are used.
        // `rule:config/the-root-is-config-else-nvs-toml-else-the-shipped-defaults`
        // steps 1 to 4.
        files: Vec<PathBuf>,
        /// Also check that the files are safe for this account to use. Give the
        /// account that runs the server, such as `www-data` or `LocalSystem`.
        /// The check fails when another account owns a file, or when another
        /// account can change a file or its folder. It checks the files on this
        /// machine as they are now.
        // `rule:config/the-ownership-check-runs-where-it-can-be-answered`'s pre-flight.
        #[arg(long = "as", value_name = "ACCOUNT")]
        account: Option<String>,
        /// Also read this program when checking which settings and secrets
        /// are used. Give it once per program that the configuration does not
        /// name in `[[app]]` or `[[server.mount]]`.
        // `rule:config/settings-and-secrets-are-a-programs-own-values`'s `W1028`.
        #[arg(long = "program", value_name = "FILE")]
        programs: Vec<PathBuf>,
        /// Also print the mount table. Each line is one mount: its prefix, its
        /// host, the file it runs and the `[[server.mount]]` block it comes
        /// from. The word `canonical` follows a block that sets
        /// `canonical = true`. Under a mount, each link to another module is
        /// printed with the mount that link uses.
        // `rule:http-server/a-mount-table-expands-at-boot` and
        // `rule:routing/a-link-reaches-another-module`.
        #[arg(long)]
        mounts: bool,
    },
    /// Print every key in force, one per line, in dotted-key order.
    ///
    /// The list has every key that a file sets. It also has the default value
    /// of every key that no file sets. A default is the value that `nvs serve`
    /// uses. When a file replaces a key from an earlier file, `--origin` names
    /// both files.
    // `rule:config/later-wins-and-every-override-is-recorded` and
    // `rule:config/check-and-dump-audit-the-tree-offline`. What is printed, and
    // why `--toml` has no defaults, is [`dump`]'s own doc comment.
    Dump {
        /// The root files to read. This is the same list `check` takes, read
        /// the same way.
        files: Vec<PathBuf>,
        /// Also print where each value comes from: the file that sets the key,
        /// and the file it replaced. A default value prints `default`. When the
        /// mode chooses the value, it prints `default (production)` or
        /// `default (development)`.
        #[arg(long)]
        origin: bool,
        /// Print the keys that the files set as one TOML document instead.
        /// The document has no default values, so it reads back as the same
        /// configuration. Use it to compare two environments.
        #[arg(long, conflicts_with = "origin")]
        toml: bool,
    },
    /// Print the host keys of an SFTP server, and the `host_key` line that pins them.
    ///
    /// A `[file_transfer.<name>]` block with `protocol = "sftp"` needs `host_key`. This
    /// command connects to the server and prints the SHA-256 fingerprint of each host key.
    /// It does not sign in. Compare each fingerprint with the one your provider publishes.
    /// Then copy the `host_key` line into the block.
    // `rule:core-classes/file-transfer`; how it reads the keys is `crate::host_key`'s doc.
    HostKey {
        /// The server's host name or address, as the block's `host` names it.
        host: String,
        /// The server's SSH port.
        #[arg(long, default_value_t = 22)]
        port: u16,
    },
}

impl Args {
    /// Runs the `nvs config` subcommand clap parsed, over the run's `--config` list.
    pub(crate) fn run(self, config: &[PathBuf]) -> ExitCode {
        match self.command {
            Command::Check {
                files,
                account,
                programs,
                mounts,
            } => check(config, &files, account.as_deref(), &programs, mounts),
            Command::Dump {
                files,
                origin,
                toml,
            } => dump(config, &files, origin, toml),
            Command::HostKey { host, port } => crate::host_key::run(&host, port),
        }
    }
}

/// The reader every command but `nvs serve` resolves the configuration tree
/// through: `nvs run`, `nvs check`, `nvs config check` and `dump`, the project
/// commands and the language server. It is the real filesystem, with
/// `rule:config/ownership-is-the-trust-boundary`'s **ownership check not applied**.
///
/// `nvs_config::resolve::Files` exists for exactly this split — its own doc
/// says `rule:config/the-ownership-check-runs-where-it-can-be-answered`'s check belongs on the reader so that "a caller that has one and a
/// caller that does not are two implementations of one interface rather than a
/// flag threaded through the resolver". This is the caller that does not, and
/// that is the split itself rather than a weakening of the boundary:
///
/// - `rule:config/the-ownership-check-runs-where-it-can-be-answered` defends a runtime that grants **configured capabilities to requests
///   nobody at the keyboard wrote**. `nvs serve` and its reloads are that
///   runtime and they use `Disk`, which checks.
/// - A `nvs run` has no such boundary to defend. The program is named on argv
///   and executed as the invoking account, and the configuration is `./nvs.toml`
///   in a working directory that same person chose. Whoever can write that file
///   is in a position to be writing the program too.
/// - And the check would refuse nearly every Windows checkout. `rule:config/the-ownership-check-runs-where-it-can-be-answered` names the
///   reason itself: Windows grants `Authenticated Users` modify rights by
///   default on a non-system drive's root and on everything inheriting from it,
///   so a repository on `D:` fails the check until an operator breaks that
///   inheritance. That is the right price for a served host and the wrong one
///   for `nvs run examples/hello.nvs`.
///
/// [`check`] reads through it without `--as` for a reason of its own, which is
/// this module's own doc comment.
///
/// **Where a capability is checked is not this reader's concern.** The check
/// sits inside the function that performs each effect, so that no member can
/// route around it (`rule:security/capability-check-at-the-door`). The split
/// above decides only which file a CLI run's configuration may come from, not
/// where a grant in it is checked.
///
/// The language server reads a document's tree through the same type, for the
/// same reason: the editor is the developer's own.
pub(crate) use nvs_config::resolve::Unowned as LocalFiles;

/// The reader `nvs serve` resolves every configuration file through, at boot,
/// at each reload and at each `[[app]]` fold a request or a worker asks for: the
/// real filesystem, with `rule:config/ownership-is-the-trust-boundary`'s check
/// on every file and its directory.
///
/// Development mode reads through it too. The mode is written in the same file,
/// so a check the mode could skip is a check whoever writes the file can skip
/// (`rule:config/the-ownership-check-runs-where-it-can-be-answered`).
pub(crate) use nvs_config::resolve::Disk as ServedFiles;

/// The working directory, as the diagnostic a caller reports when it cannot be
/// read.
///
/// Both entry points below need it — `rule:config/a-relative-path-resolves-against-the-file-it-is-written-in` resolves a `--config` against
/// it and `rule:config/the-root-is-config-else-nvs-toml-else-the-shipped-defaults` step 2 looks for `./nvs.toml` in it — and neither can proceed
/// without it, so the failure is one shape rather than two.
pub(crate) fn working_directory() -> Result<PathBuf, Diagnostic> {
    std::env::current_dir().map_err(|err| {
        Diagnostic::error(
            nvs_diagnostics::code::E_UNREADABLE_CONFIG,
            format!("the working directory could not be read: {err}"),
        )
    })
}

/// Whether reaching step 4 of `rule:config/the-root-is-config-else-nvs-toml-else-the-shipped-defaults`
/// writes step 3's file before resolving.
///
/// The lookup itself is [`nvs_config::resolve::roots`]'s and does not change here. What a project
/// command adds is that arriving at step 4 creates the data folder's `nvs.toml` — the file step 3
/// looks for — and then reads it. **The working directory is never written to**: a file there is
/// only ever one somebody put there, or `nvs init` wrote on request. **Which commands write is one
/// table in [`crate::initializes`]**, so this type is what that table produces rather than a
/// decision taken here: a subcommand's arm hands it down, and every path that never resolves a tree
/// for a program to run on hands down [`Never`](Self::Never).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Init {
    /// Write the shipped default file into the data folder and resolve that.
    Write,
    /// Take step 4's shipped defaults and write nothing.
    Never,
}

/// The environment variable that disables the write, beside `--no-init`.
///
/// A container image built by running the binary once must not bake in a configuration file nobody
/// wrote, and the build step that runs it is usually not in a position to add a flag. It disables
/// the file only: the data folder and its subfolders are still created.
pub(crate) const NO_INIT: &str = "NOVIS_NO_INIT";

/// [`Init`] for this run: a project command writes unless something asked it not to.
///
/// The variable disables on **presence**, whatever it is set to — `NO_COLOR`'s convention, and the
/// fail-closed direction. A shell that exports it unconditionally then leaves the data folder
/// without a file, where a `NOVIS_NO_INIT=0` that wrote after all would be a surprise nobody can
/// see in the environment they set.
///
/// A named `--config` is not tested here: naming files makes step 1 the answer whether or not they
/// exist, so step 4 is never reached and there is nothing to gate.
pub(crate) fn init_gate(project_command: bool, no_init: bool, environment: Option<&OsStr>) -> Init {
    if project_command && !no_init && environment.is_none() {
        Init::Write
    } else {
        Init::Never
    }
}

/// Why a write of the shipped default file did not happen.
///
/// None of these is an error for a project command. The shipped defaults are a complete
/// configuration (`rule:config/no-configuration-file-is-a-complete-configuration`), so a folder that
/// would not take the file leaves the run on them — the artifact cache's discipline
/// (`rule:packaging/a-bad-cache-entry-is-a-miss-never-an-error`, which covers the writer), for its
/// reason: a run that refused to start because it could not write a
/// file nobody asked for would be a regression against every deployment that works without one.
/// What the reason buys is that the question can be *asked*: [`init`] renders it as the one line
/// [`Self::note_about`] gives, because there an operator asked for the file and a silent failure
/// would be the whole answer withheld. `nvs serve` prints the same line among its boot lines
/// ([`Root::lines`], `rule:config/the-resolved-root-is-announced-and-stored`), and any other run
/// keeps it to itself.
#[derive(Debug)]
pub(crate) enum Declined {
    /// The directory fails `rule:config/ownership-is-the-trust-boundary`, so a file created there
    /// would be one another local account can rewrite before `nvs serve` reads it back.
    Untrusted(nvs_config::trust::Untrusted),
    /// The directory already holds one, and an operator's own file outranks a template. Reaching
    /// this from a project command means a concurrent `nvs` won the race between step 3's look and
    /// this write, and nothing is wrong either way: the folder holds a tree, and it is the one the
    /// next run reads at step 3.
    Exists,
    /// The filesystem refused — a read-only folder, a full disk, or whatever else it answered
    /// with, in its own words.
    Unwritable(String),
}

impl Declined {
    /// The reason as the one line a run prints before carrying on, which is all a declined write
    /// ever amounts to from outside the process.
    ///
    /// A breach carries the remedy and the explicit door with it, because that is the only one of
    /// these an operator is expected to act on: the others describe a machine's state rather than
    /// a decision anybody made. When `one_level_up` is set, the check covered the directory the
    /// file goes into **and the one containing it** (the data folder's write, through
    /// `nvs_config::data::check`), and the note says so, because a breach naming the parent
    /// otherwise reads as the file having been aimed at the wrong place. [`init`] checks the
    /// directory alone, so its note has no such line.
    ///
    /// A directory that could not be examined at all gets neither: the remedy is an answer to a
    /// DACL or a mode that was read, and what stopped this one is whatever the reader said.
    ///
    /// `target` is the file that was to be written, named in full so that a note about a
    /// `--config` path and one about `./nvs.toml` read the same way.
    pub(crate) fn note_about(&self, target: &Path, one_level_up: bool) -> String {
        let file = target.display();
        match self {
            Self::Untrusted(nvs_config::trust::Untrusted::Unreadable(why)) => {
                format!("`{file}` was not written: its directory could not be examined: {why}")
            }
            Self::Untrusted(nvs_config::trust::Untrusted::Breach { message, help, .. }) => {
                let note = if one_level_up {
                    "\n  note: the ownership check covers the directory the file goes into and \
                     the directory that contains it"
                } else {
                    ""
                };
                format!(
                    "`{file}` was not written: {message}{note}\n  \
                     help: {help}\n  \
                     help: then run `nvs init` again",
                )
            }
            Self::Exists => {
                format!("`{file}` was not written: it already exists, and it is never overwritten")
            }
            Self::Unwritable(why) => format!("`{file}` was not written: {why}"),
        }
    }
}

/// `text` written at `target` — [`nvs_config::data::config_template`] into the data folder's
/// `nvs.toml` for a project command, [`nvs_config::default_file`] into `./nvs.toml` or the one
/// `--config` path for [`init`] — and the path it now holds, or the [`Declined`] reason it does not.
///
/// `rule:config/ownership-is-the-trust-boundary` is asked first and about the **directory**, because
/// this is the one place in the binary that creates a file a later `nvs serve` will read as
/// configuration: writing into a directory another local account can write manufactures exactly the
/// surface that check exists to close, so refusing is the fail-closed direction and costs an
/// operator one explicit write. That directory has to exist: creating it here would create it with
/// whatever the directory above it lets every child inherit, which is the state the check refuses.
/// The data folder is created privately by `nvs_config::data::prepare` before any of this runs, and
/// `nvs_config::data::check` is the check, so the default data folder is examined without the
/// binary's directory above it and a `--data` folder with it.
fn write_default_at(target: &Path, text: &str) -> Result<PathBuf, Declined> {
    write_checked(target, text, nvs_config::data::check)
}

/// `text` written at `target` once `check` passes the directory it goes into, as
/// [`write_default_at`] and [`init`] both write.
fn write_checked(
    target: &Path,
    text: &str,
    check: fn(&Path) -> Result<PathBuf, nvs_config::trust::Untrusted>,
) -> Result<PathBuf, Declined> {
    let (Some(dir), Some(name)) = (target.parent(), target.file_name()) else {
        return Err(Declined::Unwritable(format!(
            "`{}` does not name a file",
            target.display()
        )));
    };
    let dir = check(dir).map_err(Declined::Untrusted)?;
    write_template(dir.join(name), text)
}

/// [`nvs_config::data::config_template`] written as `folder`'s `nvs.toml`, checked with
/// [`nvs_config::data::Folder::check`] rather than with this process's own data folder in mind.
/// The service installer writes the file a service will read, and that service's data folder need
/// not be the installer's.
pub(crate) fn write_default_in(folder: &nvs_config::data::Folder) -> Result<PathBuf, Declined> {
    let dir = folder.check().map_err(Declined::Untrusted)?;
    write_template(
        dir.join(nvs_config::resolve::LOCAL_FILE),
        &nvs_config::data::config_template(),
    )
}

/// `text` written as the new file `path`, in a directory the caller has already checked.
fn write_template(path: PathBuf, text: &str) -> Result<PathBuf, Declined> {
    // `create_new` is the whole of never overwriting: the file is created by this call or it is not,
    // with no window between asking whether one exists and writing it, so a second `nvs` in the same
    // directory loses the race rather than landing on top of the winner.
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|err| match err.kind() {
            std::io::ErrorKind::AlreadyExists => Declined::Exists,
            _ => Declined::Unwritable(err.to_string()),
        })?;
    if let Err(err) = file.write_all(text.as_bytes()) {
        // A half-written template is a tree that refuses to parse, which would turn a failed write
        // into a refusal to start. What this run had a moment ago is no file, so that is what it
        // gets back, and the leftovers are this process's own.
        drop(std::fs::remove_file(&path));
        return Err(Declined::Unwritable(err.to_string()));
    }
    Ok(path)
}

/// `nvs init` — the setup command: the data folder and the project's own `nvs.toml`, one summary
/// line for each, and exit `0` only when both are usable. Running it again creates nothing,
/// overwrites nothing, and prints the same summary with `kept` in place of `created`.
///
/// **The data folder is `main`'s [`nvs_config::data::prepare`]**, the same call every command in
/// [`crate::prepares`] makes, so the folder is the same whichever command runs first. `data` is its
/// result, which this prints as a line of the summary instead of the warning other commands print.
///
/// **The file is the shipped default file with no marker line**, because it is the operator's to
/// edit from the start and Novis never refreshes it
/// ([`nvs_config::data::Folder::refresh_config`]). With no `--config` it is step 2's `nvs.toml` in
/// this process's working directory, never the data folder. With one it is that path, resolved
/// against the working directory as step 1 resolves it, so `nvs init --config <path>` and
/// `nvs serve --config <path>` name the same file. More than one is refused: the flag is repeatable
/// because a tree may have several roots, and a template is one file.
///
/// **The ownership check is `nvs serve`'s, and no wider.** The folder the file goes into gets
/// [`nvs_config::trust::check_alone`] before the write, and a file already there gets
/// [`nvs_config::trust::check`], the file and its folder, which is what `serve` reads. The folder
/// above is not this file's: `nvs serve` never looks at it, and refusing over it would send an
/// operator to change a shared folder such as `D:\srv`, which every project under it inherits from.
///
/// **A folder another account may write is offered a repair, and no other folder is.** When the
/// check's breach carries a [`nvs_config::trust::Repair`] for that folder, [`restrict_folder`]
/// asks on a terminal, or takes `yes` as the answer, and applies the same commands the help prints.
/// Then the check runs again from the start, so a second group with a write right is offered the
/// same repair. Without a terminal, or with the answer no, the refusal is today's: the help's
/// commands, an `error:` line, and exit `1`.
///
/// It is not a project command and is not in [`crate::initializes`]: it resolves no tree and runs
/// nothing, so there is no step 4 to reach.
pub(crate) fn init(
    config: &[PathBuf],
    data: Result<
        (
            &'static nvs_config::data::Folder,
            nvs_config::data::Prepared,
        ),
        nvs_config::data::Unusable,
    >,
    yes: bool,
) -> ExitCode {
    let mut failed = false;
    match data {
        Ok((folder, prepared)) => println!(
            "{} the data folder `{}`",
            done(prepared == nvs_config::data::Prepared::Created),
            folder.root().display()
        ),
        Err(unusable) => {
            failed = true;
            let head = match unusable.folder() {
                Some(folder) => format!(
                    "error: Novis cannot use its data folder `{}`: {}",
                    folder.display(),
                    unusable.reason()
                ),
                None => format!(
                    "error: Novis cannot find its data folder: {}",
                    unusable.reason()
                ),
            };
            let help = unusable.help().unwrap_or(
                "pass `--data <folder>` to use a folder that only your account can change.",
            );
            eprintln!("{head}\n  help: {help}");
        }
    }
    let cwd = match working_directory() {
        Ok(cwd) => cwd,
        Err(diagnostic) => {
            let mut diags = Diagnostics::new();
            diags.report(diagnostic);
            render_diagnostics(&mut diags, &SourceMap::new());
            return ExitCode::FAILURE;
        }
    };
    let target = match config {
        [] => cwd.join(nvs_config::resolve::LOCAL_FILE),
        [named] => cwd.join(named),
        several => {
            eprintln!(
                "error: `nvs init` writes one file, and {} `--config` paths were given",
                several.len()
            );
            return ExitCode::FAILURE;
        }
    };
    match project_file(&target, yes) {
        Ok((path, created)) => println!("{} the project file `{}`", done(created), path.display()),
        Err(Unfinished::Elsewhere(code)) => return code,
        Err(Unfinished::Failed(error)) => {
            failed = true;
            eprintln!("error: {error}");
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// The first word of a summary line.
fn done(created: bool) -> &'static str {
    if created { "created" } else { "kept" }
}

/// Why [`project_file`] has no file to report.
enum Unfinished {
    /// The text of the one `error:` line that says why the file cannot be used.
    Failed(String),
    /// `nvs init` ran again with admin rights, and this is its exit code
    /// (`rule:packaging/a-command-that-needs-admin-rights-asks-for-them`).
    Elsewhere(ExitCode),
}

impl From<String> for Unfinished {
    fn from(line: String) -> Self {
        Self::Failed(line)
    }
}

/// [`init`]'s project file at `target`: its path and whether this call created it.
fn project_file(target: &Path, yes: bool) -> Result<(PathBuf, bool), Unfinished> {
    let (Some(dir), Some(name)) = (target.parent(), target.file_name()) else {
        return Err(Unfinished::Failed(
            Declined::Unwritable(format!("`{}` does not name a file", target.display()))
                .note_about(target, false),
        ));
    };
    let dir = restrict_folder(dir, yes).map_err(|refused| match refused {
        Restricting::Elsewhere(code) => Unfinished::Elsewhere(code),
        Restricting::Declined(declined) => {
            let mut note = declined.note_about(target, false);
            if matches!(&declined, Declined::Untrusted(why) if why.repair().is_some()) {
                note.push_str("\n  help: `nvs init --yes` runs these commands for you");
            }
            Unfinished::Failed(note)
        }
    })?;
    match write_template(dir.join(name), nvs_config::default_file()) {
        Ok(path) => Ok((path, true)),
        // `create_new` lost to a file that is there, so it is kept and checked as `nvs serve`
        // checks it.
        Err(Declined::Exists) => {
            let path = dir.join(name);
            match nvs_config::trust::check(&path) {
                Ok(path) => Ok((path, false)),
                Err(nvs_config::trust::Untrusted::Unreadable(why)) => Err(format!(
                    "`{}` is kept, and it could not be examined: {why}",
                    path.display()
                )
                .into()),
                Err(why) => Err(format!(
                    "`{}` is kept, and `nvs serve` will not read it: {}\n  help: {}",
                    path.display(),
                    why.message(),
                    why.help().unwrap_or_default()
                )
                .into()),
            }
        }
        Err(declined) => Err(declined.note_about(target, false).into()),
    }
}

/// `dir`, canonical, once [`nvs_config::trust::check_alone`] passes it, repairing on the way each
/// write right another account has on `dir` itself when the operator agrees. Never changes another
/// folder: a repair for any path but `dir` is returned as the refusal it came with.
///
/// When the system denies the change, `nvs init` asks for admin rights and runs again with
/// `--yes`, because the operator has already agreed
/// (`rule:packaging/a-command-that-needs-admin-rights-asks-for-them`).
fn restrict_folder(dir: &Path, yes: bool) -> Result<PathBuf, Restricting> {
    let mut applied: Vec<nvs_config::trust::Repair> = Vec::new();
    loop {
        let why = match nvs_config::trust::check_alone(dir) {
            Ok(dir) => return Ok(dir),
            Err(why) => why,
        };
        let Some(repair) = why.repair().cloned() else {
            return Err(Restricting::Declined(Declined::Untrusted(why)));
        };
        let own = nvs_config::trust::canonical(dir).is_ok_and(|dir| dir == repair.path());
        // A repair already applied that did not remove the breach is not applied twice.
        if !own || applied.contains(&repair) {
            return Err(Restricting::Declined(Declined::Untrusted(why)));
        }
        if applied.is_empty() && !yes && !agreed(repair.path()) {
            return Err(Restricting::Declined(Declined::Untrusted(why)));
        }
        if let Err(unrestricted) = restrict(&repair) {
            if unrestricted.denied
                && let Some(code) = crate::elevate::before(&["--yes"])
            {
                return Err(Restricting::Elsewhere(code));
            }
            return Err(Restricting::Declined(Declined::Unwritable(format!(
                "`{}` could not be restricted: {}",
                repair.path().display(),
                unrestricted.why
            ))));
        }
        println!(
            "restricted `{}` so only you and {} can change it",
            repair.path().display(),
            ADMINISTRATORS
        );
        applied.push(repair);
    }
}

/// Why [`restrict_folder`] returned no folder.
enum Restricting {
    /// The folder stays as it is, for this reason.
    Declined(Declined),
    /// `nvs init` ran again with admin rights, and this is its exit code.
    Elsewhere(ExitCode),
}

/// Why [`restrict`] did not change a folder.
struct Unrestricted {
    /// The system denied this account the change.
    denied: bool,
    /// What failed, in the system's or the tool's own words.
    why: String,
}

impl Unrestricted {
    /// A failure that admin rights would not fix.
    fn other(why: impl Into<String>) -> Self {
        Self {
            denied: false,
            why: why.into(),
        }
    }
}

/// Who may still change a folder [`restrict`] changed, in the summary and the question.
#[cfg(windows)]
const ADMINISTRATORS: &str = "administrators";
#[cfg(not(windows))]
const ADMINISTRATORS: &str = "root";

/// Whether the operator agrees to [`restrict`] `folder`. Asked only when standard input and
/// standard error are both a terminal, and an empty answer is yes. Without a terminal the answer
/// is no, so a script never waits.
fn agreed(folder: &Path) -> bool {
    use std::io::{BufRead as _, IsTerminal as _};
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return false;
    }
    eprint!(
        "Restrict `{}` so only you and {ADMINISTRATORS} can change it? [Y/n] ",
        folder.display()
    );
    let _ = std::io::stderr().flush();
    let mut answer = String::new();
    if std::io::stdin().lock().read_line(&mut answer).is_err() {
        return false;
    }
    let answer = answer.trim();
    answer.is_empty() || answer.eq_ignore_ascii_case("y") || answer.eq_ignore_ascii_case("yes")
}

/// Applies `repair`: `chmod go-w` on Unix, and on Windows the two `icacls` commands the breach's
/// help names, `/inheritance:d` and then `/remove:g` for the group. The second also removes the
/// group's right to read, as the help says.
fn restrict(repair: &nvs_config::trust::Repair) -> Result<(), Unrestricted> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let path = repair.path();
        let mode = std::fs::metadata(path)
            .map_err(|err| Unrestricted::other(err.to_string()))?
            .permissions()
            .mode();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode & !0o022)).map_err(
            |err| Unrestricted {
                denied: err.kind() == std::io::ErrorKind::PermissionDenied,
                why: err.to_string(),
            },
        )
    }
    #[cfg(windows)]
    {
        let Some(group) = repair.group() else {
            return Err(Unrestricted::other("the check named no group"));
        };
        icacls(repair.path(), &["/inheritance:d"])?;
        icacls(repair.path(), &["/remove:g", group])
    }
}

/// One `icacls` edit of `path`, run from the system folder by its full path, so a program named
/// `icacls` in the working directory or on `PATH` is never the one that runs. Its exit status is
/// the Windows error code, so `5` is access denied.
#[cfg(windows)]
fn icacls(path: &Path, edit: &[&str]) -> Result<(), Unrestricted> {
    let system =
        std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    let ran = std::process::Command::new(system.join("System32").join("icacls.exe"))
        .arg(path)
        .args(edit)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|err| Unrestricted::other(format!("`icacls` did not start: {err}")))?;
    if ran.status.success() {
        return Ok(());
    }
    let said = String::from_utf8_lossy(&ran.stdout);
    let said = said
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("")
        .trim();
    Err(Unrestricted {
        denied: ran.status.code() == Some(5),
        why: format!("`icacls {}` failed: {said}", edit.join(" ")),
    })
}

/// The snapshot this run's request reads — `rule:config/the-root-is-config-else-nvs-toml-else-the-shipped-defaults`'s roots, `rule:config/later-wins-and-every-override-is-recorded`'s ordered
/// stream, `rule:config/every-matching-app-block-applies-least-specific-first`'s `[[app]]` fold for `entry`, and `rule:config/the-config-is-an-immutable-snapshot`'s
/// immutable result.
///
/// `rule:routing/an-absolute-link-takes-a-configured-origin`'s origin arrives
/// through that `[[app]]` fold rather than out of any single block in the file,
/// so nothing in this binary scans `nvs.toml` for a key of its own.
///
/// `sources` is the caller's so that a refusal can be rendered with the line it
/// came from: a `nvs.toml` diagnostic carries a span into a file this map is
/// the only holder of.
///
/// Beside the snapshot is the map of **where each key was written**. A snapshot
/// is the effective tree and holds no spans, so a boot pass that has to refuse a
/// value — `nvs_config::server::waits_for`, `listen_on`, and
/// `nvs_config::mount::expand`, which resolves a relative `[server] root`
/// against the file that wrote it — needs this beside it, and so does an
/// `[[extension]]` entry that does not load.
///
/// `entry` is `None` for `nvs serve` started with no file named, and the
/// snapshot is then [`nvs_config::Snapshot::host`]'s: the global tree with no
/// `[[app]]` block folded.
pub(crate) fn boot_origins(
    config: &[PathBuf],
    entry: Option<&Path>,
    sources: &mut SourceMap,
    init: Init,
) -> Result<
    (
        Arc<nvs_config::Snapshot>,
        std::collections::BTreeMap<String, nvs_config::resolve::Origin>,
    ),
    Diagnostic,
> {
    let cwd = working_directory()?;
    let data = nvs_config::data::config_file();
    boot_in(&cwd, data.as_deref(), config, entry, sources, init)
}

/// `rule:config/the-root-is-config-else-nvs-toml-else-the-shipped-defaults`'s roots for `cwd`, with
/// this process's data folder as step 3 — what every command that reads a tree without booting a
/// program resolves, and what [`grants`] asks before a write can change the answer.
pub(crate) fn roots_in(config: &[PathBuf], cwd: &Path) -> nvs_config::Roots {
    let data = nvs_config::data::config_file();
    nvs_config::resolve::roots(config, cwd, data.as_deref(), &LocalFiles)
}

/// Builds the process's one outbound TLS client from `[tls.client]` and
/// installs it, so the first `https` call a program makes verifies against the
/// anchors this deployment chose (`rule:security/one-tls-client`).
///
/// **Every run site that starts a program calls this, and no other caller
/// does.** It is not folded into [`boot_in`], which resolves the tree for
/// `nvs check` and `nvs config dump` as well: those open no socket, and one of
/// them creating a key log file would be the audit writing secrets nobody
/// asked it for. `nvs_host::tls::configure` reports `AlreadyExists` to a second
/// call rather than replacing anything, and putting the call where a process is
/// owned is what keeps it a single one. A reload replaces the client through
/// `nvs_host::tls::install` instead, from `crate::reload`.
///
/// The block has already been checked — an empty `roots` (`E0638`), a floor
/// this build cannot speak (`E0639`) and a `keylog` on a `production` host
/// (`E0640`) are all refused while the tree resolves, and every `roots` file
/// is absolute and trust-checked by then (`nvs_config::http::canonicalize`).
/// What is left for here is the files themselves.
///
/// It also reports what the tree relaxed: [`relaxed_grants`]'s line for every
/// `[capabilities.tls]` grant and host, every start, because a weakening nobody is
/// reminded of outlives the incident it was added for
/// (`rule:security/tls-trust-is-relaxed-only-under-a-host-grant`). The lines go out
/// once the client is built, so a boot that refuses to start reports the refusal
/// alone.
///
/// # Errors
///
/// `E0641`, naming the file, when an anchor bundle will not open or holds no
/// certificate, or the key log will not open.
pub(crate) fn install_tls_client(snapshot: &nvs_config::Snapshot) -> Result<(), Diagnostic> {
    nvs_host::tls::configure(&policy_of(snapshot)).map_err(|err| {
        Diagnostic::error(
            nvs_diagnostics::code::E_TLS_CLIENT_UNBUILDABLE,
            format!("`[tls.client]` does not build an outbound TLS client: {err}"),
        )
    })?;
    for line in relaxed_grants(snapshot) {
        eprintln!("{line}");
    }
    Ok(())
}

/// One line per `[capabilities.tls]` grant and host, naming the grant in the
/// spelling an operator writes it in.
///
/// Split from [`install_tls_client`] for [`policy_of`]'s reason: what a tree
/// relaxed is assertable on its own, where installing changes the process's one
/// client. Which hosts a grant names is
/// `nvs_config::tree::Capabilities::tls_relaxations`, so the boot's reading of a
/// grant is the same one the call that asks for it is measured against.
fn relaxed_grants(snapshot: &nvs_config::Snapshot) -> Vec<String> {
    let Some(caps) = snapshot.config.capabilities.as_ref() else {
        return Vec::new();
    };
    caps.tls_relaxations()
        .into_iter()
        .map(|(cap, host)| {
            format!(
                "note: [capabilities.tls] {} relaxes outbound TLS verification for {host}",
                cap.name()
            )
        })
        .collect()
}

/// `[tls.client]` as `nvs_host` asks for it.
///
/// Split from [`install_tls_client`] so the reading can be asserted on its own,
/// since installing changes the process's one client, and so a reload can build
/// the client its tree names before it publishes (`crate::reload`).
pub(crate) fn policy_of(snapshot: &nvs_config::Snapshot) -> nvs_host::tls::ClientPolicy {
    let block = snapshot
        .config
        .tls
        .as_ref()
        .and_then(|tls| tls.client.as_ref());
    nvs_host::tls::ClientPolicy {
        roots: block.and_then(|tls| tls.roots.clone()).unwrap_or_default(),
        min_version: block.and_then(|tls| tls.min_version.clone()),
        keylog: block.and_then(|tls| tls.keylog.as_ref()).map(PathBuf::from),
    }
}

/// [`boot_origins`] against a stated directory and data file rather than this process's own.
///
/// Both are parameters because `rule:config/the-root-is-config-else-nvs-toml-else-the-shipped-defaults` reads them — step 2 looks for `cwd`'s `nvs.toml`, step 3 for
/// `data`, and step 4's write creates `data` — and a process has exactly one of each, which is a
/// fact about the process and not about the tree being resolved. `data` is the data folder's
/// `nvs.toml`, and `None` when there is no usable data folder.
pub(crate) fn boot_in(
    cwd: &Path,
    data: Option<&Path>,
    config: &[PathBuf],
    entry: Option<&Path>,
    sources: &mut SourceMap,
    init: Init,
) -> Result<
    (
        Arc<nvs_config::Snapshot>,
        std::collections::BTreeMap<String, nvs_config::resolve::Origin>,
    ),
    Diagnostic,
> {
    let (resolved, _) = resolved_in(cwd, data, config, sources, init, &LocalFiles)?;
    let snapshot = match entry {
        Some(entry) => nvs_config::Snapshot::build(&resolved, entry, &LocalFiles)?,
        None => nvs_config::Snapshot::host(&resolved, &LocalFiles)?,
    };
    Ok((snapshot, resolved.origins))
}

/// [`boot_set`]'s and [`stored_set`]'s host snapshot, roster and the origin of every key.
pub(crate) type BootSet = (
    Arc<nvs_config::Snapshot>,
    nvs_config::AppBlocks,
    std::collections::BTreeMap<String, nvs_config::resolve::Origin>,
);

/// What `nvs serve` boots from: the host's snapshot, with no `[[app]]` block folded, and the
/// roster each served entry's own snapshot is folded from
/// (`rule:http-server/the-served-file-is-optional`). Beside them is the [`Root`] the tree was read
/// from, which `nvs serve` announces and each reload it runs reads again through [`stored_set`].
/// Every file is read through [`ServedFiles`], so a file another account can write stops the boot
/// with `E0607`.
///
/// # Errors
///
/// As [`boot_origins`].
pub(crate) fn boot_set(
    config: &[PathBuf],
    sources: &mut SourceMap,
    init: Init,
) -> Result<(BootSet, Root), Diagnostic> {
    let data = nvs_config::data::config_file();
    let (resolved, root) = resolved_in(
        &working_directory()?,
        data.as_deref(),
        config,
        sources,
        init,
        &ServedFiles,
    )?;
    Ok((set_of(resolved)?, root))
}

/// [`boot_set`] for roots a boot already chose and stored ([`Root::stored`]), which is how a
/// reload resolves: the same files, and never the working directory or the data folder again.
/// It reads through [`ServedFiles`] as the boot does, so a file another account can write refuses
/// the reload and the running tree keeps serving.
///
/// # Errors
///
/// As [`boot_origins`].
pub(crate) fn stored_set(
    roots: &nvs_config::Roots,
    sources: &mut SourceMap,
) -> Result<BootSet, Diagnostic> {
    let mut resolved = nvs_config::resolve::resolve(roots, sources, &ServedFiles)?;
    crate::bundle::carry_extensions(&mut resolved);
    set_of(resolved)
}

/// Whether this process serves under `nvs dap`, which starts every application of the tree in
/// `development` ([`nvs_config::resolve::Resolved::start_in_development`]). Set once, before the
/// boot resolves, and read by the boot and by every reload.
static IN_DEVELOPMENT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Starts every tree this process serves from now on in `development`, whatever it writes
/// (`rule:ide/the-debug-adapter-does-not-wait-for-an-editor`).
pub(crate) fn serve_in_development() {
    IN_DEVELOPMENT.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// The host's snapshot, the roster and the origins of a resolved tree, for `nvs serve`.
fn set_of(mut resolved: nvs_config::resolve::Resolved) -> Result<BootSet, Diagnostic> {
    if IN_DEVELOPMENT.load(std::sync::atomic::Ordering::Relaxed) {
        resolved.start_in_development();
    }
    let snapshot = nvs_config::Snapshot::host(&resolved, &ServedFiles)?;
    Ok((
        snapshot,
        nvs_config::AppBlocks::of(&resolved),
        resolved.origins,
    ))
}

/// `rule:config/the-resolved-root-is-announced-and-stored`: the roots a boot chose, each absolute
/// and as given, and what `nvs serve` prints about them.
///
/// Cost, as `rule:programs/memory-priority` requires: one per process, holding two paths per root
/// and one per file the tree reached. Nothing per request.
#[derive(Clone, Debug, Default)]
pub(crate) struct Root {
    /// Each root as it was named — a `--config` as typed, `./nvs.toml`, or the data folder's file —
    /// then the absolute path a reload resolves again, then the canonical path the boot read for
    /// it. Empty for the shipped defaults.
    named: Vec<(String, PathBuf, PathBuf)>,
    /// Every file the tree reached, in the order it read them.
    files: Vec<PathBuf>,
    /// Why step 4's write into the data folder did not happen, as [`Declined::note_about`] renders
    /// it, where a command asked for that write.
    declined: Option<String>,
}

impl Root {
    /// The roots a reload resolves: the absolute paths this boot was given, so each reload follows
    /// their links again.
    pub(crate) fn stored(&self) -> nvs_config::Roots {
        if self.named.is_empty() {
            nvs_config::Roots::Defaults
        } else {
            nvs_config::Roots::Files(self.named.iter().map(|(_, path, _)| path.clone()).collect())
        }
    }

    /// The boot lines: a declined write, then each root and its canonical path and every file the
    /// tree reached, or the one line that says the shipped defaults apply.
    pub(crate) fn lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = self
            .declined
            .iter()
            .map(|why| format!("info: {why}"))
            .collect();
        if self.named.is_empty() {
            lines.push(
                "info: configuration: no file was found, so the shipped defaults apply".to_owned(),
            );
            return lines;
        }
        for (named, _, reached) in &self.named {
            lines.push(format!(
                "info: configuration {named} -> {}",
                reached.display()
            ));
        }
        let count = self.files.len();
        lines.push(format!(
            "info: resolved from {count} file{}",
            if count == 1 { "" } else { "s" }
        ));
        lines.extend(
            self.files
                .iter()
                .map(|file| format!("info:   {}", file.display())),
        );
        lines
    }
}

/// The boot line that says where log records go: the global `[log] target`, as the tree wrote it or
/// as `nvs_config::log::service_default` filled it in for a service, else
/// [`nvs_config::defaults::LOG_TARGET`]. A `file:` target is printed as it is written, which is
/// the path the log file is opened at.
///
/// `nvs serve` prints it beside [`Root::lines`], and again after a reload that moved the target,
/// so an operator who reads standard error learns where the records went. An `[[app]]` block's
/// own `[app.log] target` is not in this line.
pub(crate) fn log_destination(config: &nvs_config::Config) -> String {
    let target = config
        .log
        .as_ref()
        .and_then(|log| log.target.as_deref())
        .unwrap_or(nvs_config::defaults::LOG_TARGET);
    format!("info: log records go to {target}")
}

/// How many trees [`resolved_in`] has read in this process. A debug build counts them so that
/// `nvs run` can assert it reads its tree once (`crate::run_run`): reading one parses every file
/// in it, comments included, and is among the largest fixed costs of a warm start.
#[cfg(debug_assertions)]
static TREES_READ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// How many trees this process has read through [`boot_origins`], [`boot_set`] and their callers.
#[cfg(debug_assertions)]
pub(crate) fn trees_read() -> usize {
    TREES_READ.load(std::sync::atomic::Ordering::Relaxed)
}

/// The tree [`boot_in`] and [`boot_set`] build their snapshots from, in `cwd`, with `data` as the
/// data folder's `nvs.toml`, read through `files`, and the [`Root`] it was read from.
fn resolved_in(
    cwd: &Path,
    data: Option<&Path>,
    config: &[PathBuf],
    sources: &mut SourceMap,
    init: Init,
    files: &dyn nvs_config::resolve::Files,
) -> Result<(nvs_config::resolve::Resolved, Root), Diagnostic> {
    #[cfg(debug_assertions)]
    TREES_READ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // `rule:config/the-root-is-config-else-nvs-toml-else-the-shipped-defaults`: every `--config` in
    // the order given, else `./nvs.toml`, else the data folder's `nvs.toml`, else the shipped
    // defaults. `roots` owns all four steps, so this call is the whole of the CLI's part in
    // choosing what is read.
    let mut roots = nvs_config::resolve::roots(config, cwd, data, files);
    // Step 4, reached by a project command: write step 3's file into the data folder and then
    // resolve the file just written, so what the run reads is what the folder now holds and what
    // the next run will find at step 3. Nothing is ever written into `cwd`. A file that already
    // exists means a concurrent `nvs` wrote it first, and it is read the same way. A write that
    // declines changes nothing: `roots` still says `Defaults`, the run takes them, and the reason
    // joins the boot lines. An unusable data folder has already been reported, once, by the
    // warning `nvs_config::data::prepare` gives the command.
    let mut declined = None;
    if init == Init::Write
        && matches!(roots, nvs_config::Roots::Defaults)
        && let Some(data) = data
    {
        match write_default_at(data, &nvs_config::data::config_template()) {
            Ok(_) | Err(Declined::Exists) => {
                roots = nvs_config::resolve::roots(config, cwd, Some(data), files);
            }
            Err(why) => declined = Some(why.note_about(data, true)),
        }
    }
    // Each root is stored as `roots` gives it, absolute and never canonical, so a reload follows its
    // links again: a swapped `current` link or a changed Kubernetes ConfigMap is read without a
    // restart. Only the announcement shows the file it reached now.
    let named = match &roots {
        nvs_config::Roots::Defaults => Vec::new(),
        nvs_config::Roots::Files(paths) => {
            let local = files.exists(&cwd.join(nvs_config::resolve::LOCAL_FILE));
            paths
                .iter()
                .enumerate()
                .map(|(index, path)| {
                    let named = match (config.get(index), data) {
                        (Some(flag), _) => flag.display().to_string(),
                        (None, Some(data)) if !local => data.display().to_string(),
                        (None, _) => format!("./{}", nvs_config::resolve::LOCAL_FILE),
                    };
                    let reached =
                        nvs_config::trust::canonical(path).unwrap_or_else(|_| path.clone());
                    (named, path.clone(), reached)
                })
                .collect()
        }
    };
    let mut resolved = nvs_config::resolve::resolve(&roots, sources, files)?;
    crate::bundle::carry_extensions(&mut resolved);
    let root = Root {
        named,
        files: resolved.files.clone(),
        declined,
    };
    Ok((resolved, root))
}

/// The `[capabilities]` block the machine that is **compiling** reads — `rule:core-classes/db-compile-time-query-checking`'s second sentence, which is what makes a literal `Core\Db::open` host
/// matching no `db.open` grant a check-time diagnostic rather than only a
/// refusal at the door.
///
/// The tree is resolved exactly as [`boot_origins`] resolves it for a run: `rule:config/the-root-is-config-else-nvs-toml-else-the-shipped-defaults`'s
/// roots in the same order, `rule:config/later-wins-and-every-override-is-recorded`'s later-wins, and `rule:config/every-matching-app-block-applies-least-specific-first`'s `[[app]]` blocks
/// folded for this entry file — so the answer `nvs check` gives is the one this
/// deployment would give the same program. A tree that does not resolve is
/// reported here and stops the check, because a capability question answered
/// against half a tree is worse than one not asked.
///
/// **An empty tree answers `None`, and `None` is not an empty grant set.**
/// `nvs_types::check_program_granted`'s own doc owns that distinction: a program
/// checked outside any project root has no configuration to be measured against,
/// and refusing it would make deny-by-default mean "deny with nothing written".
/// **A file this very run wrote is that case and not the other one**, which is why the question
/// below is asked of the roots as they were *found* rather than of the snapshot's file list: step
/// 4's write manufactures a tree, and a program measured against a file created by the command
/// measuring it is measured against nobody's decision. `nvs_config::default_file`'s own doc is the
/// claim that keeps — a file in which nothing is uncommented resolves to what a host with no file
/// at all resolves to, so writing one does not change the run that takes it.
/// A tree that *was* read and simply grants nothing is the other case — the
/// operator wrote a configuration and it says no — so it answers
/// `Some(Capabilities::default())`.
///
/// `rule:config/a-secret-file-is-checked-for-integrity-and-advised-on-exposure`'s advisories are deliberately not printed here. They are an audit of the
/// tree, which is `nvs check`'s subject; this call's subject is the
/// program, and the tree is only being asked what it grants and loads.
///
/// The second half is the manifests of the tree's extension set
/// ([`crate::extensions::manifests`]), which the program's extension calls are
/// typed against. The last is the resolved configuration itself. The caller
/// opens the store it places ([`crate::cache::from_config`]) after this phase,
/// because opening the store checks the folder's owner, which is not the
/// tree's work.
///
/// # Errors
///
/// The exit code to return when the tree does not resolve or an extension's
/// manifest does not read. The diagnostic is rendered before it comes back,
/// against the source map this call owns.
pub(crate) fn grants(config: &[PathBuf], entry: &Path, init: Init) -> Result<Granted, ExitCode> {
    let mut sources = SourceMap::new();
    // Asked before the call below, because that call may create the very file this is asking
    // about. A working directory that cannot be read answers "no tree" here and is reported as the
    // refusal it is a line later, by the resolve that hits the same failure.
    let found_a_tree = matches!(
        working_directory().map(|cwd| roots_in(config, &cwd)),
        Ok(nvs_config::Roots::Files(_))
    );
    let refuse = |diagnostic: Diagnostic, sources: &SourceMap| {
        let mut diags = Diagnostics::new();
        diags.report(diagnostic);
        render_diagnostics(&mut diags, sources);
        ExitCode::FAILURE
    };
    let (snapshot, origins) = boot_origins(config, Some(entry), &mut sources, init)
        .map_err(|diagnostic| refuse(diagnostic, &sources))?;
    let manifests = crate::extensions::manifests(&snapshot.config, &origins, &sources)
        .map_err(|diagnostic| refuse(diagnostic, &sources))?;
    let capabilities =
        found_a_tree.then(|| snapshot.config.capabilities.clone().unwrap_or_default());
    let backtracking = nvs_config::regex::Backtracking::of_config(&snapshot.config);
    Ok((capabilities, manifests, backtracking, Some(snapshot)))
}

/// What [`grants`] reads from the tree: its grants, its extensions' manifests, its
/// backtracking policy and the snapshot, whose configuration places the store.
pub(crate) type Granted = (
    Option<nvs_config::tree::Capabilities>,
    Vec<nvs_ext::manifest::Manifest>,
    nvs_config::regex::Backtracking,
    Option<Arc<nvs_config::Snapshot>>,
);

/// The `[capabilities]` the working directory's tree writes, for a command that
/// reaches the network on a URL somebody else wrote, as `nvs pkg fetch` does.
/// `None` where no tree is found, so only the shipped refusals apply. Nothing is
/// written into the data folder.
///
/// The tree's `[tls.client]` builds the process's one outbound TLS client
/// here too, as [`install_tls_client`] builds it for a run, so a registry, a
/// clone or a download behind a private certificate authority is reached with
/// the anchors the operator wrote. `ca_file` adds one more anchor to those, for
/// `nvs registry build --ca-file`, an operator's flag, and is checked by the
/// ownership check a configured anchor gets.
///
/// # Errors
///
/// The exit code to return when the tree does not resolve, `ca_file` is not
/// trusted, or the TLS client does not build. The reason is printed before it
/// comes back.
pub(crate) fn package_network(
    ca_file: Option<&Path>,
) -> Result<Option<nvs_config::tree::Capabilities>, ExitCode> {
    let mut sources = SourceMap::new();
    let found_a_tree = matches!(
        working_directory().map(|cwd| roots_in(&[], &cwd)),
        Ok(nvs_config::Roots::Files(_))
    );
    let (snapshot, _) =
        boot_origins(&[], None, &mut sources, Init::Never).map_err(|diagnostic| {
            let mut diags = Diagnostics::new();
            diags.report(diagnostic);
            render_diagnostics(&mut diags, &sources);
            ExitCode::FAILURE
        })?;
    if let Some(ca_file) = ca_file {
        if let Err(why) = nvs_config::trust::check(ca_file) {
            eprintln!(
                "error: `--ca-file {}` cannot be used: {}.",
                ca_file.display(),
                why.message()
            );
            return Err(ExitCode::FAILURE);
        }
        let mut policy = policy_of(&snapshot);
        if policy.roots.is_empty() {
            policy.roots.push(nvs_host::tls::BUNDLED.to_owned());
        }
        policy.roots.push(ca_file.to_string_lossy().into_owned());
        nvs_host::tls::configure(&policy).map_err(|err| {
            eprintln!(
                "error: `--ca-file {}` does not build a TLS client: {err}",
                ca_file.display()
            );
            ExitCode::FAILURE
        })?;
    } else if found_a_tree {
        install_tls_client(&snapshot).map_err(|diagnostic| {
            let mut diags = Diagnostics::new();
            diags.report(diagnostic);
            render_diagnostics(&mut diags, &sources);
            ExitCode::FAILURE
        })?;
    }
    Ok(found_a_tree.then(|| snapshot.config.capabilities.clone().unwrap_or_default()))
}

/// What `nvs build --compile` reads from the tree for `entry`: the manifests of the extension
/// set, its `[regex] backtracking`, the store it places, and the file each key came from.
pub(crate) struct ExtensionSet {
    pub(crate) manifests: Vec<nvs_ext::manifest::Manifest>,
    pub(crate) backtracking: nvs_config::regex::Backtracking,
    pub(crate) store: Option<crate::cache::Cache>,
    /// Where each key was written, and the files it was read from. Empty where the tree does not
    /// resolve.
    pub(crate) origins: std::collections::BTreeMap<String, nvs_config::resolve::Origin>,
    pub(crate) sources: SourceMap,
}

/// The [`ExtensionSet`] the tree resolves to for `entry`, for a compile that asks the tree
/// nothing else, as `nvs build --compile` does.
///
/// A tree that does not resolve is no set, `allow` and no store here, and the
/// run's own read of the tree reports it.
///
/// # Errors
///
/// The exit code to return when an extension's manifest does not read. The
/// diagnostic is rendered before it comes back.
pub(crate) fn extension_set(config: &[PathBuf], entry: &Path) -> Result<ExtensionSet, ExitCode> {
    let mut sources = SourceMap::new();
    let Ok((snapshot, origins)) = boot_origins(config, Some(entry), &mut sources, Init::Never)
    else {
        return Ok(ExtensionSet {
            manifests: Vec::new(),
            backtracking: nvs_config::regex::Backtracking::Allow,
            store: None,
            origins: std::collections::BTreeMap::new(),
            sources: SourceMap::new(),
        });
    };
    let manifests = crate::extensions::manifests(&snapshot.config, &origins, &sources).map_err(
        |diagnostic| {
            let mut diags = Diagnostics::new();
            diags.report(diagnostic);
            render_diagnostics(&mut diags, &sources);
            ExitCode::FAILURE
        },
    )?;
    Ok(ExtensionSet {
        manifests,
        backtracking: nvs_config::regex::Backtracking::of_config(&snapshot.config),
        store: crate::cache::from_config(&snapshot.config),
        origins,
        sources,
    })
}

/// A resolved tree folded for one entry: the snapshot, where each key was written, and the files
/// it was read from, which a refusal is rendered against.
pub(crate) struct Tree {
    pub(crate) snapshot: Arc<nvs_config::Snapshot>,
    pub(crate) origins: std::collections::BTreeMap<String, nvs_config::resolve::Origin>,
    pub(crate) sources: SourceMap,
}

/// [`boot_origins`] for `entry`, kept whole as a [`Tree`].
///
/// # Errors
///
/// The exit code after the tree's refusal is rendered.
pub(crate) fn boot_tree(config: &[PathBuf], entry: &Path, init: Init) -> Result<Tree, ExitCode> {
    let mut sources = SourceMap::new();
    match boot_origins(config, Some(entry), &mut sources, init) {
        Ok((snapshot, origins)) => Ok(Tree {
            snapshot,
            origins,
            sources,
        }),
        Err(diagnostic) => Err(rendered(diagnostic, &sources)),
    }
}

/// The tree `nvs ext test` runs a project's tests under, folded for `entry`: the files `config`
/// names and never `./nvs.toml`, else the shipped defaults, with the `.nvsx` at `file` in its
/// extension set under the pin `sha256`.
///
/// An entry of `config` that names `file` is kept with its grants. With none, an entry granting
/// nothing is added after the others, so a test run with no `--config` holds no I/O.
///
/// # Errors
///
/// The exit code after the tree's refusal is rendered, or after one line naming an entry of
/// `config` that pins `file` to another digest.
pub(crate) fn extension_test_tree(
    config: &[PathBuf],
    entry: &Path,
    file: &Path,
    sha256: &str,
) -> Result<Tree, ExitCode> {
    let mut sources = SourceMap::new();
    let roots = if config.is_empty() {
        nvs_config::Roots::Defaults
    } else {
        roots_in(
            config,
            &working_directory().map_err(|d| rendered(d, &sources))?,
        )
    };
    let mut resolved = nvs_config::resolve::resolve(&roots, &mut sources, &LocalFiles)
        .map_err(|diagnostic| rendered(diagnostic, &sources))?;
    let canonical = |path: &Path| std::fs::canonicalize(path).ok();
    let built = canonical(file);
    let mut listed = false;
    for (index, written) in resolved.config.extension.iter().enumerate() {
        let path = nvs_config::extension::file(
            index,
            written.path.as_deref().unwrap_or_default(),
            &resolved.origins,
        );
        if built.is_none() || canonical(&path) != built {
            continue;
        }
        let pinned = written.sha256.as_deref().unwrap_or_default();
        if !pinned.eq_ignore_ascii_case(sha256) {
            eprintln!(
                "error: {}: the configuration pins it to sha256 \"{pinned}\", and the built file is \"{sha256}\". Run `nvs ext pin` and copy its `sha256` into the configuration.",
                file.display()
            );
            return Err(ExitCode::FAILURE);
        }
        listed = true;
    }
    if !listed {
        // The snapshot is typed again from the table, so the entry is added there.
        let mut added = toml::Table::new();
        added.insert("path".into(), file.display().to_string().into());
        added.insert("sha256".into(), sha256.into());
        let entries = resolved
            .table
            .entry("extension")
            .or_insert_with(|| toml::Value::Array(Vec::new()));
        if let toml::Value::Array(entries) = entries {
            entries.push(toml::Value::Table(added));
        }
    }
    let snapshot = nvs_config::Snapshot::build(&resolved, entry, &LocalFiles)
        .map_err(|diagnostic| rendered(diagnostic, &sources))?;
    Ok(Tree {
        snapshot,
        origins: resolved.origins,
        sources,
    })
}

/// The exit code after `diagnostic` is rendered against `sources`.
fn rendered(diagnostic: Diagnostic, sources: &SourceMap) -> ExitCode {
    let mut diags = Diagnostics::new();
    diags.report(diagnostic);
    render_diagnostics(&mut diags, sources);
    ExitCode::FAILURE
}

/// `nvs config check [<file>...]` — resolve the tree and report what it holds,
/// exiting non-zero on any refusal.
///
/// The paths are `rule:config/the-root-is-config-else-nvs-toml-else-the-shipped-defaults` step 1's root list given positionally: naming one
/// disables step 2 exactly as `--config` does, so an audit of `/etc/nvs` on a
/// developer's machine never quietly merges the `./nvs.toml` beside the
/// checkout. With none named, `rule:config/the-root-is-config-else-nvs-toml-else-the-shipped-defaults`'s own search runs — step 2's `./nvs.toml`,
/// else step 3's data-folder `nvs.toml`, else step 4's shipped defaults, which
/// resolve and are reported as a tree of no files rather than as a failure to
/// find one. Like every read-only command, it never creates the data folder.
///
/// It stops at the **first** refusal, because that is what `resolve` reports:
/// the tree is an ordered stream and a file that does not parse has no keys to
/// carry into the rest of it, so a second refusal found after the first would
/// be a guess about a tree that was never built.
///
/// The summary line is `rule:config/check-and-dump-audit-the-tree-offline`'s, and its counts are the ones that make `rule:config/later-wins-and-every-override-is-recorded`'s
/// precedence auditable: how many files the tree reached, how many keys are in
/// force, how many of those overrode an earlier assignment, and how many
/// advisories (`rule:config/a-secret-file-is-checked-for-integrity-and-advised-on-exposure`'s readable secret file today) were raised. `dump --origin`
/// is where each override is named; this line is what CI reads.
///
/// With `--as <account>` it resolves through
/// [`JudgedFor`](nvs_config::resolve::JudgedFor) that account instead of
/// [`LocalFiles`], so the first file the account's `nvs serve` would refuse is
/// refused here with the same `E0607` and help. A name this machine cannot
/// resolve is `E0662`, before any file is read.
///
/// A tree that writes a key in one of the four open blocks also compiles the
/// programs that might read it, and warns about each key none of them reads
/// ([`unread_keys`]). Those warnings count on the summary line.
///
/// A tree that writes `[[server.mount]]` compiles each mounted entry as the
/// boot does, and resolves each link to another module the way the boot does
/// ([`mount_links`]). A tie a link needs is an error, as it fails the boot. A
/// link no mount serves and a mount that does not compile are warnings, as the
/// boot logs them. With `show_mounts`, the table is printed ([`mount_lines`]).
pub(crate) fn check(
    config: &[PathBuf],
    paths: &[PathBuf],
    account: Option<&str>,
    programs: &[PathBuf],
    show_mounts: bool,
) -> ExitCode {
    let judged;
    let files: &dyn nvs_config::resolve::Files = match account {
        None => &LocalFiles,
        Some(name) => match nvs_config::trust::Account::named(name) {
            Ok(account) => {
                judged = nvs_config::resolve::JudgedFor(account);
                &judged
            }
            Err(why) => return rendered(no_such_account(&why), &SourceMap::new()),
        },
    };
    let mut sources = SourceMap::new();
    let named = named_roots(config, paths);
    let resolved = working_directory().and_then(|cwd| {
        let roots = roots_in(&named, &cwd);
        nvs_config::resolve::resolve(&roots, &mut sources, files)
    });
    let resolved = match resolved {
        Ok(resolved) => resolved,
        Err(diagnostic) => {
            let mut diags = Diagnostics::new();
            diags.report(diagnostic);
            render_diagnostics(&mut diags, &sources);
            return ExitCode::FAILURE;
        }
    };
    // The verdict is about every block of the roster, not the blocks one entry file matches.
    nvs_config::app::record_roster(&resolved.config);

    // An advisory is printed in full and does not change the verdict — `rule:config/a-secret-is-a-file-whose-content-is-the-value`
    // says so, and `Resolved::warnings`' own doc says a refusal is never
    // here. The count on the summary line is so a green run still says one was
    // raised.
    if !resolved.warnings.is_empty() {
        let mut diags = Diagnostics::new();
        for warning in &resolved.warnings {
            diags.report(warning.clone());
        }
        render_diagnostics(&mut diags, &sources);
    }
    let unread = match unread_keys(&resolved, programs, files) {
        Ok(unread) => unread,
        Err(refused) => return rendered(refused, &sources),
    };
    if !unread.is_empty() {
        let mut diags = Diagnostics::new();
        for warning in &unread {
            diags.report(warning.clone());
        }
        render_diagnostics(&mut diags, &sources);
    }
    let linked = match mount_links(&resolved, files) {
        Ok(linked) => linked,
        Err(refused) => return rendered(refused, &sources),
    };
    let mut linking = 0_usize;
    let mut tied = false;
    if let Some(linked) = &linked {
        for message in &linked.uncompiled {
            eprintln!("warning: {message}");
            linking += 1;
        }
        for unlinked in &linked.unlinked {
            if unlinked.tie {
                eprintln!("error: {}", unlinked.sentence);
                tied = true;
            } else {
                eprintln!("warning: {}", unlinked.sentence);
                linking += 1;
            }
        }
        if show_mounts {
            for line in mount_lines(&linked.rows) {
                println!("{line}");
            }
        }
    } else if show_mounts {
        println!("no `[[server.mount]]` block is written, so there is no mount table");
    }
    if tied {
        return ExitCode::FAILURE;
    }
    let warnings = resolved.warnings.len() + unread.len() + linking;

    let set = nvs_config::audit::Audit::of_files(&resolved)
        .listing()
        .len();
    println!(
        "ok: {} file{}, {} directive{} set, {} override{}, {} warning{}",
        resolved.files.len(),
        plural(resolved.files.len()),
        set,
        plural(set),
        resolved.overrides.len(),
        plural(resolved.overrides.len()),
        warnings,
        plural(warnings),
    );
    ExitCode::SUCCESS
}

/// The mount table `check` resolved, with each row's links to other modules.
struct MountLinks {
    /// The expanded rows, each linking row with its [`nvs_config::mount::Mounted::links`].
    rows: Vec<nvs_config::mount::Mounted>,
    /// Each link that found no row, from [`crate::serve::link_rows`].
    unlinked: Vec<crate::serve::Unlinked>,
    /// One sentence per row whose entry does not compile. Such a row serves no link.
    uncompiled: Vec<String>,
}

/// `rule:routing/a-link-reaches-another-module`'s resolution, as `nvs serve`'s boot runs it:
/// the table expanded, each entry compiled through the compile cache, and
/// [`crate::serve::link_rows`] over the result. `None` when the tree writes no
/// `[[server.mount]]`, because the implicit mount names a file nobody asked to check.
///
/// Cost: one compile per mounted entry, which the compile cache may already hold.
///
/// # Errors
///
/// The mount table's own refusal, which `nvs serve` makes on the same tree.
fn mount_links(
    resolved: &nvs_config::resolve::Resolved,
    files: &dyn nvs_config::resolve::Files,
) -> Result<Option<MountLinks>, Diagnostic> {
    let written = resolved
        .config
        .server
        .as_ref()
        .is_some_and(|server| !server.mount.is_empty());
    if !written {
        return Ok(None);
    }
    let mut rows = nvs_config::mount::expand(&resolved.config, &resolved.origins, files)?;
    let compiler = crate::script::Compiler::new(&resolved.config);
    let mut uncompiled = Vec::new();
    let routes: Vec<_> = rows
        .iter()
        .map(
            |row| match compiler.compiled(&row.entry.to_string_lossy()) {
                Ok((_program, routes)) => Some(routes),
                Err(message) => {
                    uncompiled.push(format!(
                        "the mount at `{}` serves `{}`, which does not compile, so it serves no \
                     link: {message}",
                        row.prefix,
                        row.entry.display()
                    ));
                    None
                }
            },
        )
        .collect();
    let unlinked = crate::serve::link_rows(&mut rows, &routes);
    Ok(Some(MountLinks {
        rows,
        unlinked,
        uncompiled,
    }))
}

/// What `nvs config check --mounts` prints: one line per row, and under a row
/// one line per link to another module, in handler order.
fn mount_lines(rows: &[nvs_config::mount::Mounted]) -> Vec<String> {
    let mut lines = Vec::new();
    for row in rows {
        let host = row
            .host
            .as_deref()
            .map_or_else(|| "any host".to_owned(), |host| format!("host `{host}`"));
        let canonical = if row.canonical { ", canonical" } else { "" };
        lines.push(format!(
            "mount `{}` on {host}: `{}` (block {}{canonical})",
            row.prefix,
            row.entry.display(),
            row.block + 1,
        ));
        let Some(links) = &row.links else {
            continue;
        };
        let mut handlers: Vec<_> = links.iter().collect();
        handlers.sort_by(|a, b| a.0.cmp(b.0));
        for (handler, link) in handlers {
            let at = link
                .elsewhere
                .as_deref()
                .map_or_else(String::new, |origin| format!(" at `{origin}`"));
            lines.push(format!(
                "  link `{handler}` goes through `{}`{at}",
                link.prefix
            ));
        }
    }
    lines
}

/// One key of the four open blocks, as `check` judges it.
struct OpenKey {
    /// `settings.page_size`, `secrets.token`, or `app.0.settings.page_size` for an `[[app]]`
    /// block's own: the key as `dump` lists it.
    shown: String,
    /// The name a program passes to read it: `page_size`.
    name: String,
    /// Whether `Core\Config::secret` reads it, rather than `setting`.
    secret: bool,
}

/// `W1028` for every key in `[settings]`, `[secrets]`, `[app.settings]` and `[app.secrets]` that
/// no program reads (`rule:config/settings-and-secrets-are-a-programs-own-values`).
///
/// The programs are each `[[app]] entry`, each entry a `[[server.mount]]` reaches, and each
/// `--program`, compiled as `nvs check` compiles them, and one name read by any of them counts
/// for every block. A tree that writes none of the four blocks compiles nothing. When a program
/// does not compile, computes a name, or there is no program at all, no key is judged, and one
/// line on standard error says why: a warning about a key such a program may read would be wrong.
///
/// # Errors
///
/// The mount table's own refusal, which `nvs serve` makes on the same tree.
fn unread_keys(
    resolved: &nvs_config::resolve::Resolved,
    programs: &[PathBuf],
    files: &dyn nvs_config::resolve::Files,
) -> Result<Vec<Diagnostic>, Diagnostic> {
    let keys = open_keys(resolved);
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    let mut entries: Vec<PathBuf> = resolved
        .config
        .app
        .iter()
        .filter_map(|app| app.entry.as_ref().map(PathBuf::from))
        .collect();
    if resolved
        .config
        .server
        .as_ref()
        .is_some_and(|server| !server.mount.is_empty())
    {
        let mounts = nvs_config::mount::expand(&resolved.config, &resolved.origins, files)?;
        entries.extend(mounts.into_iter().map(|mount| mount.entry));
    }
    entries.extend(programs.iter().cloned());
    entries.sort();
    entries.dedup();
    if entries.is_empty() {
        eprintln!(
            "note: no program is named, so no setting or secret is checked. Give one with \
             `--program <file>`"
        );
        return Ok(Vec::new());
    }

    let mut read = nvs_types::setting_names::SettingNames::default();
    for entry in &entries {
        let Ok(checked) = crate::front_end_stored(entry) else {
            eprintln!(
                "note: `{}` does not compile, so no setting or secret is checked",
                entry.display()
            );
            return Ok(Vec::new());
        };
        read.extend(checked.exprs.setting_names());
    }
    if read.computed() {
        eprintln!(
            "note: a program computes the name it passes to `Core\\Config::setting` or \
             `Core\\Config::secret`, so no setting or secret is checked"
        );
        return Ok(Vec::new());
    }

    Ok(keys
        .into_iter()
        .filter(|key| match key.secret {
            true => !read.reads_secret(&key.name),
            false => !read.reads_setting(&key.name),
        })
        .map(|key| {
            let reader = match key.secret {
                true => "Core\\Config::secret",
                false => "Core\\Config::setting",
            };
            let written = resolved
                .origins
                .get(&key.shown)
                .or_else(|| resolved.origins.get(&format!("{}_file", key.shown)));
            let mut warning = Diagnostic::warning(
                nvs_diagnostics::code::W_SETTING_NOT_READ,
                format!(
                    "`{}` is not read by any program. No program calls `{reader}('{}')`",
                    key.shown, key.name
                ),
            )
            .with_help(
                "check the name for a typo. If a program that the configuration does not name \
                 reads it, give that program with `--program <file>`"
                    .to_owned(),
            );
            if let Some(origin) = written {
                warning = warning.with_note(format!("written in `{}`", origin.path.display()));
            }
            warning
        })
        .collect())
}

/// Every key the four open blocks of `resolved` write, global blocks first and then each
/// `[[app]]` block's, in key order.
fn open_keys(resolved: &nvs_config::resolve::Resolved) -> Vec<OpenKey> {
    use nvs_config::settings::{SECRETS, SETTINGS};

    let mut keys = Vec::new();
    let blocks = std::iter::once((
        String::new(),
        &resolved.config.settings,
        &resolved.config.secrets,
    ))
    .chain(
        resolved
            .config
            .app
            .iter()
            .enumerate()
            .map(|(index, app)| (format!("app.{index}."), &app.settings, &app.secrets)),
    );
    for (prefix, settings, secrets) in blocks {
        if let Some(settings) = settings {
            let mut leaves = Vec::new();
            setting_leaves(settings, "", &mut leaves);
            keys.extend(leaves.into_iter().map(|name| OpenKey {
                shown: format!("{prefix}{SETTINGS}.{name}"),
                name,
                secret: false,
            }));
        }
        // A secret written inline or from a file is one name. The file half is `<name>_file` in
        // the table, and the value itself is in `resolved.secrets` alone.
        let block = format!("{prefix}{SECRETS}.");
        let mut names: Vec<String> = secrets
            .iter()
            .flat_map(|table| table.keys())
            .map(|key| key.strip_suffix("_file").unwrap_or(key).to_owned())
            .chain(
                resolved
                    .secrets
                    .keys()
                    .filter_map(|key| key.strip_prefix(&block).map(str::to_owned)),
            )
            .collect();
        names.sort();
        names.dedup();
        keys.extend(names.into_iter().map(|name| OpenKey {
            shown: format!("{block}{name}"),
            name,
            secret: true,
        }));
    }
    keys
}

/// The dotted name of every value under `table` that is not itself a table, as `setting` reads it.
fn setting_leaves(table: &toml::Table, above: &str, leaves: &mut Vec<String>) {
    for (key, value) in table {
        let name = match above {
            "" => key.clone(),
            _ => format!("{above}.{key}"),
        };
        match value {
            toml::Value::Table(inner) => setting_leaves(inner, &name, leaves),
            _ => leaves.push(name),
        }
    }
}

/// `E0662` for an `--as` account that `Account::named` could not find for `why`.
pub(crate) fn no_such_account(why: &str) -> Diagnostic {
    Diagnostic::error(
        nvs_diagnostics::code::E_CHECK_NO_SUCH_ACCOUNT,
        why.to_owned(),
    )
    .with_help(
        "give the name of an account that exists on this machine. On Linux, a user ID number \
         also works. On Windows, `LocalSystem` and `NT SERVICE\\<service>` always work"
            .to_owned(),
    )
}

/// `nvs config dump [--origin] [--toml] [<file>...]` — every key in force, one
/// per line, in dotted-key order: each key a file wrote, and the default of every
/// key no file wrote.
///
/// The roots are read exactly as [`check`] reads them. This is `rule:config/check-and-dump-audit-the-tree-offline`'s other
/// offline half and `rule:config/later-wins-and-every-override-is-recorded`'s own condition: later-wins is acceptable *because*
/// every override is recoverable, and `--origin` is where it is recovered in
/// full rather than summarized.
///
/// What a row looks like, what each column means and which defaults are listed is
/// [`nvs_config::audit`]'s. What is decided *here* is only the stream:
/// `--toml` is one canonical file for diffing two environments, so it carries
/// the written table and nothing else, while the listing carries the default
/// rows and the origin column an audit is read for. The document leaves the
/// defaults out because writing one down changes the tree: a written mode row no
/// longer follows the mode, a written `[limits.hard]` ceiling bounds every
/// `[[app]]` block, and a core count or a data-folder path pins the document to
/// one machine. So the document read back as a tree lists the same rows.
pub(crate) fn dump(config: &[PathBuf], paths: &[PathBuf], origin: bool, as_toml: bool) -> ExitCode {
    let files = LocalFiles;
    let mut sources = SourceMap::new();
    let named = named_roots(config, paths);
    let resolved = working_directory().and_then(|cwd| {
        let roots = roots_in(&named, &cwd);
        nvs_config::resolve::resolve(&roots, &mut sources, &files)
    });
    let resolved = match resolved {
        Ok(resolved) => resolved,
        Err(diagnostic) => {
            let mut diags = Diagnostics::new();
            diags.report(diagnostic);
            render_diagnostics(&mut diags, &sources);
            return ExitCode::FAILURE;
        }
    };
    // The dump prints every block of the roster, not the blocks one entry file matches.
    nvs_config::app::record_roster(&resolved.config);

    // `--toml` is one canonical file for diffing two environments, so it is the
    // table serialized and nothing else: no origins, no alignment, no advisory
    // on standard output. Anything added to that stream is something the diff
    // reports as a change.
    if as_toml {
        // An inline secret left the table at the merge. It is written back as `"<secret>"`, so
        // the diff shows the key is set and never the value.
        let mut table = resolved.table.clone();
        nvs_config::secret::redact_inline(&mut table, &resolved.config, &resolved.secrets);
        return match toml::to_string(&table) {
            Ok(text) => {
                print!("{text}");
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("error: the resolved configuration could not be written as TOML: {err}");
                ExitCode::FAILURE
            }
        };
    }

    let defaults = nvs_config::audit::defaults_of(&resolved.table);
    print!(
        "{}",
        nvs_config::audit::Audit::of_files(&resolved)
            .with_defaults(&defaults)
            .render(origin)
    );
    ExitCode::SUCCESS
}

/// The root list an audit reads: every `--config` in the order given, then
/// every file named positionally.
///
/// Two spellings for one of `rule:config/the-root-is-config-else-nvs-toml-else-the-shipped-defaults`'s steps, because the audit and the
/// runtime are asking about the same files from different directions. `--config`
/// is the runtime's, so `nvs config check --config /etc/nvs/nvs.toml` audits
/// exactly the argv the server will be given — `rule:config/check-and-dump-audit-the-tree-offline`'s own example is that
/// spelling. The positional list is the shorthand a person types at a prompt.
/// Naming both reads both, flag first, because that is the order a copied
/// server argv wants to keep.
pub(crate) fn named_roots(config: &[PathBuf], paths: &[PathBuf]) -> Vec<PathBuf> {
    config.iter().chain(paths).cloned().collect()
}

/// The `s` on a count, so the one-file case does not read as a template.
fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use nvs_diagnostics::SourceMap;

    use super::{
        Declined, Init, boot_in, log_destination, policy_of, relaxed_grants, write_default_at,
    };
    use crate::testing::{open_to_the_world, refuse_new_files};

    /// A directory of this test's own, locked to this account, because
    /// [`super::write_default_at`] runs `rule:config/ownership-is-the-trust-boundary`'s check on
    /// the directory it writes into and on its parent.
    fn scratch(name: &str) -> nvs_repo::Scratch {
        nvs_repo::scratch_private(name)
    }

    /// A data folder inside `dir`, created the way the scratch directory was so it inherits the
    /// same private permissions, and the `nvs.toml` path in it that step 3 reads and step 4 writes.
    fn data_folder(dir: &std::path::Path) -> (PathBuf, PathBuf) {
        let data = dir.join("data");
        fs::create_dir(&data).expect("a scratch directory takes a folder");
        let file = data.join("nvs.toml");
        (data, file)
    }

    /// Whether a file a snapshot read is the one in [`data_folder`]'s folder.
    fn in_data(file: &std::path::Path) -> bool {
        file.parent().is_some_and(|parent| parent.ends_with("data"))
    }

    /// A program for the snapshot to be folded for: `Snapshot::build` examines its entry, so a
    /// path that does not exist is `E0605` before anything this module is about is reached.
    fn entry(dir: &std::path::Path) -> PathBuf {
        let path = dir.join("app.nvs");
        fs::write(&path, "<?nvs\n").expect("a scratch directory takes a file");
        path
    }

    /// What the run sites hand `nvs_host::tls::configure`: the three keys of `[tls.client]`,
    /// off the booted snapshot rather than off the file.
    ///
    /// The `roots` assertion is the one worth making twice. `bundled` names no file and survives
    /// the boot verbatim, while a PEM entry is resolved against the file that wrote it — so a
    /// policy carrying the spelling an operator typed would be one that made `nvs serve` believe a
    /// bundle relative to whatever directory it was started from.
    #[test]
    fn the_tls_block_reaches_the_host_policy_with_its_roots_resolved() {
        let dir = scratch("tls");
        let entry = entry(&dir);
        let keylog = dir.join("keys.log");
        fs::write(dir.join("corp.pem"), "").expect("a scratch directory takes a file");
        fs::write(
            dir.join("nvs.toml"),
            format!(
                "[mode]\ndefault = \"development\"\n\n[tls.client]\n\
                 roots = [\"bundled\", \"corp.pem\"]\nmin_version = \"1.3\"\nkeylog = {}\n",
                toml::Value::from(keylog.to_string_lossy().into_owned())
            ),
        )
        .expect("a scratch directory takes a file");

        let mut sources = SourceMap::new();
        let (snapshot, _) = boot_in(&dir, None, &[], Some(&entry), &mut sources, Init::Never)
            .expect("the tree names a readable bundle and a mode that allows a key log");
        let policy = policy_of(&snapshot);

        let [bundled, corp] = policy.roots.as_slice() else {
            panic!(
                "both `roots` entries survive the boot, not {:?}",
                policy.roots
            );
        };
        assert_eq!(
            bundled,
            nvs_host::tls::BUNDLED,
            "the compiled-in set is named, not resolved"
        );
        assert!(
            std::path::Path::new(corp).is_absolute() && corp.ends_with("corp.pem"),
            "the PEM entry is resolved against the file that wrote it, not left as `{corp}`"
        );
        assert_eq!(policy.min_version.as_deref(), Some("1.3"));
        assert_eq!(policy.keylog.as_deref(), Some(keylog.as_path()));
    }

    /// The boot line about the log names `stderr` for a tree that writes no `[log] target`, and
    /// the target as written for a tree that writes one.
    #[test]
    fn the_boot_line_names_where_log_records_go() {
        let dir = scratch("log-destination");
        let entry = entry(&dir);
        let line = |text: &str| {
            fs::write(dir.join("nvs.toml"), text).expect("a scratch directory takes a file");
            let mut sources = SourceMap::new();
            let (snapshot, _) = boot_in(&dir, None, &[], Some(&entry), &mut sources, Init::Never)
                .expect("the tree resolves");
            log_destination(&snapshot.config)
        };
        assert_eq!(line(""), "info: log records go to stderr");
        assert_eq!(
            line("[log]\ntarget = \"file:logs/shop.log\"\n"),
            "info: log records go to file:logs/shop.log"
        );
        assert_eq!(
            line("[log]\ntarget = \"stderr\"\n"),
            "info: log records go to stderr"
        );
    }

    /// The reminder the boot writes: one line per `[capabilities.tls]` grant and host, in the
    /// spelling the operator granted it under.
    ///
    /// `insecure = true` is not here: it is the spelling these grants do not have
    /// (`nvs_config::Cap::takes_true_spelling`), and the resolve refuses it before a boot could
    /// report it (`nvs_config::capability::validate`).
    #[test]
    fn the_boot_reports_one_line_per_relaxed_tls_grant_and_host() {
        let dir = scratch("relaxed");
        let entry = entry(&dir);
        fs::write(
            dir.join("nvs.toml"),
            "[capabilities.tls]\nanchors = [\"corp.internal\"]\n\
             any_name = [\"a.example\", \"b.example\"]\n",
        )
        .expect("a scratch directory takes a file");

        let mut sources = SourceMap::new();
        let (snapshot, _) = boot_in(&dir, None, &[], Some(&entry), &mut sources, Init::Never)
            .expect("a tree that is one capability block resolves");

        assert_eq!(
            relaxed_grants(&snapshot),
            [
                "note: [capabilities.tls] tls.anchors relaxes outbound TLS verification for corp.internal",
                "note: [capabilities.tls] tls.any_name relaxes outbound TLS verification for a.example",
                "note: [capabilities.tls] tls.any_name relaxes outbound TLS verification for b.example",
            ],
            "one line per grant and host, in roster order"
        );
    }

    /// `rule:config/the-root-is-config-else-nvs-toml-else-the-shipped-defaults` step 4 for a
    /// project command: the file is written into the data folder, where step 3 looks, and the same
    /// call then reads it back — so what the run holds is the tree on disk rather than the shipped
    /// defaults that were about to answer. The working directory is never written to.
    ///
    /// The `files` assertion is the whole of "and then resolves it": a snapshot built from step 4's
    /// defaults reaches no files at all (`rule:config/no-configuration-file-is-a-complete-configuration`),
    /// so a `files` list naming the written path is the only thing that distinguishes a run that
    /// wrote and read from a run that wrote and carried on regardless.
    #[test]
    fn a_run_with_no_config_writes_one_into_the_data_folder_and_then_resolves_it() {
        let dir = scratch("writes");
        let entry = entry(&dir);
        let (data, written) = data_folder(&dir);
        assert!(!written.exists(), "the data folder starts with no tree");

        let mut sources = SourceMap::new();
        let (snapshot, _) = boot_in(
            &dir,
            Some(&written),
            &[],
            Some(&entry),
            &mut sources,
            Init::Write,
        )
        .expect("the file this call writes is a file it can read");

        assert!(
            written.exists(),
            "a project command with no tree writes one into the data folder"
        );
        assert!(
            !dir.join("nvs.toml").exists(),
            "and never into the working directory"
        );
        assert_eq!(
            snapshot.files.len(),
            1,
            "the run resolved the file it just wrote, not the shipped defaults"
        );
        assert!(
            snapshot.files[0].ends_with("nvs.toml") && in_data(&snapshot.files[0]),
            "the one file read is the one written into `{}`: {:?}",
            data.display(),
            snapshot.files[0]
        );
    }

    /// Step 3 on its own: a data folder that already holds `nvs.toml` is read when the working
    /// directory has none, and the working directory's file wins when it has one.
    #[test]
    fn the_data_folder_s_file_is_read_unless_the_working_directory_has_one() {
        let dir = scratch("data-read");
        let entry = entry(&dir);
        let (_, data_file) = data_folder(&dir);
        fs::write(&data_file, "[mode]\ndefault = \"development\"\n")
            .expect("a scratch directory takes a file");

        let mut sources = SourceMap::new();
        let (snapshot, _) = boot_in(
            &dir,
            Some(&data_file),
            &[],
            Some(&entry),
            &mut sources,
            Init::Never,
        )
        .expect("the data folder's file resolves");
        assert_eq!(snapshot.files.len(), 1, "{:?}", snapshot.files);
        assert!(
            in_data(&snapshot.files[0]),
            "the data folder's file is the one read: {:?}",
            snapshot.files[0]
        );

        fs::write(dir.join("nvs.toml"), "").expect("a scratch directory takes a file");
        let mut sources = SourceMap::new();
        let (snapshot, _) = boot_in(
            &dir,
            Some(&data_file),
            &[],
            Some(&entry),
            &mut sources,
            Init::Never,
        )
        .expect("the working directory's file resolves");
        assert_eq!(snapshot.files.len(), 1, "{:?}", snapshot.files);
        assert!(
            !in_data(&snapshot.files[0]),
            "the working directory's file wins: {:?}",
            snapshot.files[0]
        );
    }

    /// A process with no usable data folder writes nothing and runs on the shipped defaults: the
    /// working directory is not a fallback for the write.
    #[test]
    fn no_data_folder_writes_nothing_and_takes_the_shipped_defaults() {
        let dir = scratch("no-data");
        let entry = entry(&dir);

        let mut sources = SourceMap::new();
        let (snapshot, _) = boot_in(&dir, None, &[], Some(&entry), &mut sources, Init::Write)
            .expect("no data folder is still a run");

        assert!(
            !dir.join("nvs.toml").exists(),
            "the working directory is not written to"
        );
        assert!(snapshot.files.is_empty(), "{:?}", snapshot.files);
    }

    /// The goal's first standing decision, on disk: every key is commented out, so the file a
    /// project command leaves behind is the shipped template and not a rendering of today's
    /// values. A byte-for-byte comparison is what keeps it that way — anything that formats,
    /// filters or fills in the template fails here rather than in a deployment that finds its
    /// defaults frozen at the version that wrote them.
    #[test]
    fn the_written_file_is_the_shipped_template_byte_for_byte() {
        let dir = scratch("template");
        let entry = entry(&dir);
        let (_, data_file) = data_folder(&dir);

        let mut sources = SourceMap::new();
        boot_in(
            &dir,
            Some(&data_file),
            &[],
            Some(&entry),
            &mut sources,
            Init::Write,
        )
        .expect("a tree it wrote itself");

        let written = fs::read(&data_file).expect("the write happened");
        assert_eq!(
            written,
            nvs_config::data::config_template().as_bytes(),
            "the file written is the marker line and `nvs_config::default_file`, and nothing else"
        );
    }

    /// A file already in the working directory is step 2's answer and is read, never replaced, and
    /// the data folder gets no file either: the write exists to create the file that is missing,
    /// and an operator's own `nvs.toml` being silently overwritten by a `nvs run` would be the
    /// worst version of this stage. The same holds for a file already in the data folder.
    #[test]
    fn an_existing_nvs_toml_is_never_touched() {
        let dir = scratch("existing");
        let entry = entry(&dir);
        let (_, data_file) = data_folder(&dir);
        let existing = dir.join("nvs.toml");
        let hand_written = "# an operator's own, and the only key it sets is none\n";
        fs::write(&existing, hand_written).expect("a scratch directory takes a file");

        let mut sources = SourceMap::new();
        let (snapshot, _) = boot_in(
            &dir,
            Some(&data_file),
            &[],
            Some(&entry),
            &mut sources,
            Init::Write,
        )
        .expect("a comment-only file is a tree that resolves");

        assert_eq!(
            fs::read_to_string(&existing).expect("the file is still there"),
            hand_written,
            "the file in the directory is the one the operator wrote"
        );
        assert!(
            !data_file.exists(),
            "a tree was found, so the data folder gets no file"
        );

        fs::remove_file(&existing).expect("the scratch file goes");
        fs::write(&data_file, hand_written).expect("a scratch directory takes a file");
        let mut sources = SourceMap::new();
        boot_in(
            &dir,
            Some(&data_file),
            &[],
            Some(&entry),
            &mut sources,
            Init::Write,
        )
        .expect("a comment-only file is a tree that resolves");
        assert_eq!(
            fs::read_to_string(&data_file).expect("the file is still there"),
            hand_written,
            "the data folder's file is the one the operator wrote"
        );
        assert_eq!(
            snapshot.files.len(),
            1,
            "and it is the file the run read: {:?}",
            snapshot.files
        );
    }

    /// A data folder any local account can write gets no file. Creating one there is what
    /// `rule:config/ownership-is-the-trust-boundary` exists to stop — a `nvs serve` reads its
    /// capability grants back out of a file anybody on the machine can rewrite first — so
    /// [`super::write_default_at`] asks about the folder before it creates anything.
    ///
    /// The run still starts, on step 4's shipped defaults, which reach no files at all
    /// (`rule:config/no-configuration-file-is-a-complete-configuration`): a declined write is
    /// silent, so an empty `files` list is what separates this from the folder that was written
    /// to and read back.
    #[test]
    fn a_data_folder_that_fails_the_ownership_check_is_not_written_to() {
        let dir = scratch("untrusted");
        let entry = entry(&dir);
        let (data, data_file) = data_folder(&dir);
        open_to_the_world(&data);

        let mut sources = SourceMap::new();
        let (snapshot, _) = boot_in(
            &dir,
            Some(&data_file),
            &[],
            Some(&entry),
            &mut sources,
            Init::Write,
        )
        .expect("a folder that may not be written into is still no reason to stop");

        assert!(
            !data_file.exists(),
            "the folder another account can write is the one folder never written into"
        );
        assert!(
            snapshot.files.is_empty(),
            "and the run carries on with the shipped defaults: {:?}",
            snapshot.files
        );
    }

    /// A directory that will not take the file is not a failure to start
    /// (`rule:config/the-root-is-config-else-nvs-toml-else-the-shipped-defaults`): the run keeps the shipped defaults it was about to take anyway — no diagnostic, no non-zero exit,
    /// and nothing on stderr that a deployment which has always run read-only now has to expect.
    ///
    /// Ownership is untouched here on purpose, so what refuses is the filesystem rather than
    /// `rule:config/ownership-is-the-trust-boundary`'s check in front of it — the two are different
    /// reasons and the next case is the one that separates them.
    #[test]
    fn a_read_only_data_folder_leaves_the_run_green_on_the_shipped_defaults() {
        let dir = scratch("read-only");
        let entry = entry(&dir);
        let (data, data_file) = data_folder(&dir);
        refuse_new_files(&data);

        let mut sources = SourceMap::new();
        let (snapshot, _) = boot_in(
            &dir,
            Some(&data_file),
            &[],
            Some(&entry),
            &mut sources,
            Init::Write,
        )
        .expect("a folder that will not take the file is still no reason to stop");

        assert!(
            !data_file.exists(),
            "the write could not happen, and nothing pretended otherwise"
        );
        assert!(
            !dir.join("nvs.toml").exists(),
            "and nothing fell back to the working directory"
        );
        assert!(
            snapshot.files.is_empty(),
            "and the run has the shipped defaults, which is what it came in with: {:?}",
            snapshot.files
        );
    }

    /// A declined write says **which** reason applied, so an operator who expected a file and has
    /// none is not left comparing an empty directory against the documentation. [`super::init`] is what reports it today; the boot line will carry it
    /// once `rule:config/the-resolved-root-is-announced-and-stored` ships.
    ///
    /// The three reasons are the three things that can answer this call, and only the breach is
    /// something anybody decided — so only its note carries the remedy and the explicit door.
    #[test]
    fn a_declined_write_says_which_reason_applied() {
        let untrusted = scratch("reason-untrusted");
        open_to_the_world(&untrusted);
        let text = nvs_config::default_file();
        let breach = write_default_at(&untrusted.join("nvs.toml"), text)
            .expect_err("a directory any local account can write is refused");
        assert!(
            matches!(breach, Declined::Untrusted(_)),
            "the ownership check answered first: {breach:?}"
        );
        let breach_note = breach.note_about(&untrusted.join("nvs.toml"), true);
        assert!(
            breach_note.contains("nvs init"),
            "and it points at the one explicit door: {breach_note}"
        );
        assert!(
            breach_note.contains("the directory that contains it"),
            "and says the check reaches one directory further up than the file's own, so a breach \
             naming the parent is not read as the file having gone to the wrong place: \
             {breach_note}"
        );

        let refusing = scratch("reason-unwritable");
        refuse_new_files(&refusing);
        let refused = write_default_at(&refusing.join("nvs.toml"), text)
            .expect_err("a directory that takes no new file writes none");
        assert!(
            matches!(refused, Declined::Unwritable(_)),
            "the filesystem's own answer, not the ownership check's: {refused:?}"
        );

        let occupied = scratch("reason-exists");
        fs::write(occupied.join("nvs.toml"), "").expect("a scratch directory takes a file");
        let already = write_default_at(&occupied.join("nvs.toml"), text)
            .expect_err("the file is already there");
        assert!(
            matches!(already, Declined::Exists),
            "a file that is already there is its own reason: {already:?}"
        );

        for note in [
            breach_note,
            refused.note_about(&refusing.join("nvs.toml"), true),
            already.note_about(&occupied.join("nvs.toml"), true),
        ] {
            assert!(
                note.contains("nvs.toml"),
                "every note names the file that is missing: {note}"
            );
        }
    }

    /// Step 1's precedent, carried to step 4: an operator who named files never gets a surprise
    /// write, **even when every named file is missing**. Naming one makes step 1 the answer
    /// whatever is on disk, so step 4 is not reached and there is nothing to write — the refusal
    /// the run gets is the missing file's, and both folders are as they were.
    #[test]
    fn a_config_flag_disables_the_write_even_when_every_named_file_is_missing() {
        let dir = scratch("named");
        let entry = entry(&dir);
        let (_, data_file) = data_folder(&dir);
        let absent = dir.join("absent.toml");

        let mut sources = SourceMap::new();
        boot_in(
            &dir,
            Some(&data_file),
            &[absent],
            Some(&entry),
            &mut sources,
            Init::Write,
        )
        .expect_err("a `--config` naming a file that does not exist is a hard refusal");

        assert!(
            !dir.join("nvs.toml").exists() && !data_file.exists(),
            "naming a tree disables the write, missing or not"
        );
    }

    /// The two opt-outs, each on its own: `--no-init` for a person and `NOVIS_NO_INIT` for a build
    /// step that cannot add a flag. The variable is read for **presence**, so the last case is the
    /// one that matters — an empty value is still a request not to write.
    ///
    /// Against [`super::init_gate`] rather than the environment, because a process has one
    /// environment and tests share it: what is being pinned is which answers the two inputs
    /// produce, and that is a question with no process state in it.
    #[test]
    fn no_init_and_the_environment_variable_each_disable_the_write() {
        use std::ffi::OsStr;

        use super::init_gate;

        assert_eq!(init_gate(true, false, None), Init::Write);
        assert_eq!(init_gate(true, true, None), Init::Never);
        assert_eq!(init_gate(true, false, Some(OsStr::new("1"))), Init::Never);
        assert_eq!(init_gate(true, false, Some(OsStr::new(""))), Init::Never);
        assert_eq!(
            init_gate(false, false, None),
            Init::Never,
            "and a command that is not a project command never writes"
        );
    }

    /// `rule:config/the-resolved-root-is-announced-and-stored`: the reason a data-folder write
    /// declined is the first boot line, and the shipped-defaults line follows it.
    #[test]
    fn a_declined_data_folder_write_joins_the_boot_lines() {
        let root = super::Root {
            declined: Some("`nvs.toml` was not written: the disk is full".to_owned()),
            ..super::Root::default()
        };
        assert_eq!(
            root.lines(),
            [
                "info: `nvs.toml` was not written: the disk is full",
                "info: configuration: no file was found, so the shipped defaults apply",
            ]
        );
        assert_eq!(root.stored(), nvs_config::Roots::Defaults);
    }

    /// `nvs config check` resolves a link to another module as the boot does. `Blog` links to a
    /// route of `Shop`, and `Shop` is mounted twice on one host. Without `canonical` the link
    /// ties, which is the error the boot would fail on. With `canonical` on one block, `--mounts`
    /// prints the link going through that block's prefix.
    #[test]
    fn config_check_resolves_each_link_to_another_module() {
        let dir = nvs_repo::scratch("config-check-links");
        let view = dir.join("Shop").join("src").join("View");
        fs::create_dir_all(&view).expect("the target's folder is writable");
        fs::write(
            view.join("Index.nvs"),
            "<?nvs\nnamespace Framework\\Shop\\View;\n\nclass Index\n{\n    \
             #[Core\\Route(path: '/item/{id}', method: Core\\Http\\Method::Get)]\n    \
             #[Core\\Access(allow: Core\\Audience::Public)]\n    \
             public static function show(int $id): string { return 'item'; }\n}\n",
        )
        .expect("the target is writable");
        for (module, source) in [
            (
                "Shop",
                "<?nvs\nautoload('../src', {prefix: 'Framework\\Shop', code: true, routes: true, commands: true, tests: true, discoverable: true, links: true});\n\n\
                 echo Core\\Router::url(Framework\\Shop\\View\\Index::show, ['id' => 1]);\n",
            ),
            (
                "Blog",
                "<?nvs\nautoload('../../Shop/src', {prefix: 'Framework\\Shop', links: true});\n\n\
                 echo Core\\Router::url(Framework\\Shop\\View\\Index::show, ['id' => 3]);\n",
            ),
        ] {
            let public = dir.join(module).join("public");
            fs::create_dir_all(&public).expect("the module's folder is writable");
            fs::write(public.join("index.nvs"), source).expect("the entry is writable");
        }
        let table = |canonical: &str| {
            let file = dir.join("nvs.toml");
            fs::write(
                &file,
                format!(
                    "[server]\nroot = \".\"\n\n\
                     [[server.mount]]\nprefix = \"/blog\"\nentry = \"Blog/public/index.nvs\"\n\n\
                     [[server.mount]]\nprefix = \"/old-shop\"\nentry = \"Shop/public/index.nvs\"\n\n\
                     [[server.mount]]\nprefix = \"/shop\"\nentry = \"Shop/public/index.nvs\"\n\
                     {canonical}"
                ),
            )
            .expect("the configuration is writable");
            let mut sources = SourceMap::new();
            let roots = super::roots_in(&[file], &dir);
            let resolved = nvs_config::resolve::resolve(&roots, &mut sources, &super::LocalFiles)
                .expect("the configuration resolves");
            super::mount_links(&resolved, &super::LocalFiles)
                .expect("the mount table expands")
                .expect("the tree writes a mount table")
        };

        let tied = table("");
        assert!(tied.uncompiled.is_empty(), "{:?}", tied.uncompiled);
        let [tie] = tied.unlinked.as_slice() else {
            panic!("the tie was not reported once: {:?}", tied.unlinked);
        };
        assert!(tie.tie && tie.row == 0, "the tie is not an error: {tie:?}");
        for named in ["/old-shop", "/shop", "canonical"] {
            assert!(
                tie.sentence.contains(named),
                "the error does not name `{named}`: {}",
                tie.sentence
            );
        }

        let broken = table("canonical = true\n");
        assert!(broken.unlinked.is_empty(), "{:?}", broken.unlinked);
        let lines = super::mount_lines(&broken.rows);
        assert!(
            lines
                .iter()
                .any(|line| line
                    == "  link `Framework\\Shop\\View\\Index::show` goes through `/shop`"),
            "the link is not printed through the canonical block: {lines:#?}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with("mount `/shop` on any host:")
                    && line.ends_with("(block 3, canonical)")),
            "the canonical row is not printed: {lines:#?}"
        );
    }
}
