//! The data folder: the one directory Novis keeps its own files in.
//!
//! It is `.nvsdata` beside the running binary — [`std::env::current_exe`], canonicalized through
//! [`trust::canonical`], its parent — unless the command line names another one, and a relative
//! name resolves against the working directory like every other command-line path. Inside it are
//! [`Folder::config_file`], [`Folder::cache`], [`Folder::tmp`], [`Folder::lsp`],
//! [`Folder::logs`] and [`Folder::sessions_root`]; each of those has a configuration key that moves it
//! or replaces it, and this module only owns the default. [`Folder::failed_tests`] has no key: it
//! is a fact about one machine's last test run, and so is [`Folder::reached_tests`]. `logs/` is the default only for a service: `nvs_cli`'s hosted entry point reads it
//! when the resolved tree sets no `[log] target`, and the command line keeps `stderr`.
//! [`Folder::registry`] has no key either: it is a copy of what each registry last said.
//! [`Folder::tokens`] has none: a publish token belongs to the user who runs `nvs`.
//! [`Folder::spool`] and [`Folder::debug_index`] are under `debug/`, which a run with
//! `[debug] store` on creates ([`Folder::prepare_spool`]), and so does a service install that
//! grants its account write on it.
//!
//! **The developer's folder is not the data folder.** [`developer`] is the platform's configuration
//! folder and `nvs` in it, and holds what belongs to a person: the private key `nvs debug key`
//! makes ([`DEVELOPER_KEY`]) and the debug viewer's token ([`DEVELOPER_TOKEN`]). [`user_cache`]
//! is the platform's cache folder and `nvs` in it, and holds what a user's `nvs` can rebuild where the data folder cannot be written: the
//! editor's index file `nvs code` saves. These are the two folders per user `nvs` keeps.
//!
//! **One value per process.** The CLI names the folder once at startup through [`set`], and every
//! reader asks [`current`]. A process that never set one — an in-process test, a library caller —
//! gets the folder beside its own binary, computed the first time anything asks. A failed [`prepare`]
//! withdraws it: from then on [`current`] is `None`, so nothing writes into a folder that could not
//! be made or failed `rule:config/ownership-is-the-trust-boundary`'s check.
//!
//! **The default folder is checked alone.** A folder the command line names gets [`trust::check`],
//! which examines the folder and the directory containing it. The default one gets
//! [`trust::check_alone`]: its parent is the binary's own directory, and [`trust::check_alone`]'s
//! doc owns why that directory is left out. [`check`] is the one place that choice is made for a
//! directory something is about to write into.
//!
//! **Private creation is written once, here**, and the runtime's temporary directories use it too
//! ([`create_private_root`], [`create_private_dir`]). On Unix every directory it creates is `0700`
//! from the moment it exists. On Windows the topmost directory a [`create_private_root`] call creates
//! gets a protected DACL — full control for this account, `SYSTEM` and `Administrators`, inherited by
//! everything below it — and every directory under it inherits that. Only the top one carries its
//! own DACL because a grant added to the root later, such as the service installer's grant to the
//! service account, has to reach the subfolders, and a protected DACL on each of them would block
//! it. A directory that already exists is never re-permissioned; [`prepare`] checks it instead.
//! The owner of what this creates is whatever the token names. A service account trusts an owner
//! that is a member of `Administrators`, so the folder an administrator creates passes the
//! service's check at boot, from an elevated prompt or a normal one.
//!
//! **The `nvs.toml` Novis writes here is refreshed while nobody has changed it.** It starts with
//! [`mark`]'s line, which names the version that wrote it and a hash of the rest. The first
//! [`config_file`] call in a process replaces a file whose rest still matches that hash with this
//! version's [`config_template`], so a block a later version removed never stops it from starting.
//! A file somebody changed fails the hash and is never touched again.
//!
//! **That read is the start's only read of the file.** [`config_file`] keeps the text it read, or
//! the template it wrote, and the first configuration read of [`crate::resolve::Unowned`] takes it
//! (`take_read`). A read for that path gets the text and every other read goes to the disk. A
//! reader with an ownership check never takes it, because its check runs before its read.
//!
//! Cost: one `current_exe` and one canonicalization per process, and at [`prepare`] one create
//! attempt per folder plus the trust check's two reads, and at the first [`config_file`] one read
//! of `nvs.toml`. The template's hash is a constant `build.rs` computes, so a current file costs
//! one comparison and an older one hash. What it spends: the file's text, held from the first
//! [`config_file`] to the first configuration read, once per process. Nothing here runs per request
//! except [`create_private_dir`], which is the one create a temporary directory always cost.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::Mutex;

use crate::trust;

/// The data folder's name beside the binary.
pub const NAME: &str = ".nvsdata";

/// One data folder, and the paths inside it. Nothing here touches the disk except [`Folder::prepare`]
/// and [`Folder::check`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    root: PathBuf,
    /// `true` for `.nvsdata` beside the binary, which [`Folder::check`] examines without its parent.
    beside_binary: bool,
}

impl Folder {
    /// The data folder at `root`, as given: a folder the command line named, checked with its parent.
    #[must_use]
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            beside_binary: false,
        }
    }

    /// The default folder, `.nvsdata` in `dir`, where `dir` is the running binary's directory.
    fn beside(dir: &Path) -> Self {
        Self {
            root: dir.join(NAME),
            beside_binary: true,
        }
    }

    /// The folder the command line's `flag` names, resolved against `cwd` when it is relative, or
    /// [`Folder::beside_exe`] when there is no flag.
    ///
    /// # Errors
    ///
    /// [`Folder::beside_exe`]'s, and only when `flag` is `None`.
    pub fn locate(flag: Option<&Path>, cwd: &Path) -> std::io::Result<Self> {
        match flag {
            Some(flag) => Ok(Self::new(cwd.join(flag))),
            None => Self::beside_exe(),
        }
    }

    /// `.nvsdata` in the directory of the running binary, with symlinks resolved, so a binary
    /// reached through a link in `/usr/local/bin` uses the folder beside the file it really is.
    ///
    /// # Errors
    ///
    /// When the running binary's path cannot be read or canonicalized.
    pub fn beside_exe() -> std::io::Result<Self> {
        Self::beside_binary(&std::env::current_exe()?)
    }

    /// The default folder of the binary at `exe`: `.nvsdata` in its directory, with symlinks
    /// resolved. [`Folder::beside_exe`] is this for the running binary; the service installer asks
    /// it about the binary a service will run.
    ///
    /// # Errors
    ///
    /// When `exe` cannot be canonicalized.
    pub fn beside_binary(exe: &Path) -> std::io::Result<Self> {
        let exe = trust::canonical(exe)?;
        let dir = exe.parent().ok_or_else(|| {
            std::io::Error::other(format!("`{}` has no parent folder", exe.display()))
        })?;
        Ok(Self::beside(dir))
    }

    /// The folder itself.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Whether this is the default folder beside the binary, as opposed to one `--data` named.
    #[must_use]
    pub fn is_default(&self) -> bool {
        self.beside_binary
    }

    /// `nvs.toml`: the configuration file read when the working directory has none.
    #[must_use]
    pub fn config_file(&self) -> PathBuf {
        self.root.join(crate::resolve::LOCAL_FILE)
    }

    /// `cache/`: the compiled-code cache when `[opcache] file_cache_dir` names none.
    #[must_use]
    pub fn cache(&self) -> PathBuf {
        self.root.join("cache")
    }

    /// `run/`: one reload endpoint per running `nvs serve` that uses this folder, named
    /// `serve-<pid>-<start>` (`rule:config/a-reload-command-checks-now-and-waits`). It has no key: a
    /// command reaches the servers of a data folder by this path alone. [`Folder::prepare`] creates
    /// it privately, so only this account, `SYSTEM` and `Administrators` can list it.
    #[must_use]
    pub fn run(&self) -> PathBuf {
        self.root.join("run")
    }

    /// `cache/lsp-index/`: the language server's on-disk symbol index, one file per workspace
    /// root. The compiled-code cache under `cache/` sweeps only its own shard directories and
    /// `.nvsc` files, so it never deletes a file here. Deleting the directory costs the next
    /// editor start one analysis of the whole workspace.
    #[must_use]
    pub fn lsp_index(&self) -> PathBuf {
        self.cache().join("lsp-index")
    }

    /// `tmp/`: the temporary-directory root when `[io] temp_root` names none.
    #[must_use]
    pub fn tmp(&self) -> PathBuf {
        self.root.join("tmp")
    }

    /// `sessions/`: the private folder of [`Folder::sessions`]. SQLite creates its files with the
    /// process's ordinary mode, so a folder of their own is what keeps every live session id from
    /// the other accounts of the machine where the data folder itself may be read.
    #[must_use]
    pub fn sessions_root(&self) -> PathBuf {
        self.root.join("sessions")
    }

    /// `sessions/session.sqlite`: the session store when no `[session] backend` is written
    /// (`rule:http-server/no-session-block-means-the-data-folder-store`). Every server process that
    /// shares this folder reads the same file, and a row is keyed by its `[[app]]` block's path and
    /// its id, so each application finds only its own sessions there. What opens it runs
    /// [`prepare_private_file`] first.
    #[must_use]
    pub fn sessions(&self) -> PathBuf {
        self.sessions_root().join("session.sqlite")
    }

    /// `lsp/<version>/`: the language server's stub tree when the client names none. One per
    /// server version, so two installed versions never read each other's stubs; `version` is the
    /// caller's own `CARGO_PKG_VERSION`.
    #[must_use]
    pub fn lsp(&self, version: &str) -> PathBuf {
        self.lsp_root().join(version)
    }

    /// `lsp/`, which [`Folder::prepare`] creates; the versioned tree under it is the server's to write.
    #[must_use]
    pub fn lsp_root(&self) -> PathBuf {
        self.root.join("lsp")
    }

    /// `registry/`: the last root file `nvs pkg` read from each registry, so it still finds the
    /// registry's file hosts when the registry's URL does not answer
    /// (`rule:packaging/registry-hosting-is-configuration`), and the newest checkpoint of each
    /// registry's log it saw, which every later one must extend
    /// (`rule:packaging/the-registry-keeps-an-append-only-log`). `nvs pkg` creates it and reads
    /// the checkpoints only once it passes the ownership check.
    #[must_use]
    pub fn registry(&self) -> PathBuf {
        self.root.join("registry")
    }

    /// `downloads/`: every file a package's `[[download]]` names, once, under its SHA-256 hash
    /// (`rule:packaging/an-external-file-is-pinned-by-url-sha256-and-size`). `nvs pkg` creates it.
    #[must_use]
    pub fn downloads(&self) -> PathBuf {
        self.root.join("downloads")
    }

    /// `tokens/`: the publish token `nvs pkg login` stored for each registry, one file per
    /// registry (`rule:packaging/a-publish-token-is-scoped-and-expires`). `nvs pkg login` creates
    /// it privately, and `nvs pkg` reads a token only once it passes the ownership check.
    #[must_use]
    pub fn tokens(&self) -> PathBuf {
        self.root.join("tokens")
    }

    /// `failed-tests/`: one file per tested program, with the tests its last `nvs test` run
    /// failed, which `nvs test --rerun-failed` reads
    /// (`rule:testing/a-run-can-stop-early-rerun-failures-and-shuffle`). The run creates it.
    #[must_use]
    pub fn failed_tests(&self) -> PathBuf {
        self.root.join("failed-tests")
    }

    /// `reached/`: one file per tested program, with the functions each test reached in the
    /// last `nvs test` run that measured coverage, which `nvs test --since` reads
    /// (`rule:testing/a-run-can-stop-early-rerun-failures-and-shuffle`). The run creates it.
    #[must_use]
    pub fn reached_tests(&self) -> PathBuf {
        self.root.join("reached")
    }

    /// `logs/`: where a service writes `nvs.log` when its configuration sets no `[log] target`.
    #[must_use]
    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }

    /// `logs/nvs.log`: the file a service's default `[log] target` names.
    #[must_use]
    pub fn service_log(&self) -> PathBuf {
        self.logs().join("nvs.log")
    }

    /// `debug/`: the debug service's directory, holding [`Folder::spool`] and
    /// [`Folder::debug_index`].
    #[must_use]
    pub fn debug(&self) -> PathBuf {
        self.root.join("debug")
    }

    /// `debug/spool/`: one file per writer of debug records, which `nvs debug` ingests and deletes
    /// (`rule:testing/the-debug-stream-reaches-the-service-through-the-disk`).
    #[must_use]
    pub fn spool(&self) -> PathBuf {
        self.debug().join("spool")
    }

    /// `debug/index.sqlite`: what `nvs debug` ingested from the spool
    /// (`rule:testing/the-debug-index-holds-what-the-viewer-reads-for-a-bounded-time`).
    #[must_use]
    pub fn debug_index(&self) -> PathBuf {
        self.debug().join("index.sqlite")
    }

    /// `debug/viewer.json`: the debug viewer's settings and saved filters, kept outside the index
    /// so discarding the index keeps them
    /// (`rule:testing/the-viewer-searches-every-record-and-saves-a-filter`).
    #[must_use]
    pub fn viewer_settings(&self) -> PathBuf {
        self.debug().join("viewer.json")
    }

    /// `debug/viewer.crt`, `debug/viewer.key` and `debug/viewer.token`: the certificate, its key
    /// that `nvs debug` generates to serve the viewer off loopback, and the token it needs on every
    /// bind, in that order
    /// (`rule:testing/the-viewer-shows-the-stream-and-hands-off-every-artifact`). They are kept so
    /// a restart serves the same link and the same certificate.
    #[must_use]
    pub fn viewer_secrets(&self) -> [PathBuf; 3] {
        let debug = self.debug();
        ["viewer.crt", "viewer.key", "viewer.token"].map(|name| debug.join(name))
    }

    /// `debug/remote.crt` and `debug/remote.key`: the certificate the remote debug service
    /// presents where `[debug] tls_cert_file` names none, generated once and kept, so the
    /// fingerprint a project pins stays the same across restarts
    /// (`rule:testing/a-server-is-reached-by-listed-keys-only`).
    #[must_use]
    pub fn remote_secrets(&self) -> [PathBuf; 2] {
        let debug = self.debug();
        ["remote.crt", "remote.key"].map(|name| debug.join(name))
    }

    /// `debug/service.lock`: the lock the one `nvs debug` of this folder holds while it runs, which
    /// [`crate::viewer::probe`] reads.
    #[must_use]
    pub fn service_lock(&self) -> PathBuf {
        self.debug().join("service.lock")
    }

    /// Creates [`Folder::debug`] and [`Folder::spool`] privately, checks the folder, `debug/` and
    /// `debug/spool/` as [`Folder::prepare`] checks the folder, and answers the spool's canonical
    /// path. [`Folder::prepare`] does not create them, because only a run with `[debug] store` on
    /// writes a spool, and it asks for this once.
    ///
    /// The records in the spool are request data at rest, so a spool directory another account can
    /// change is refused and nothing is written into it
    /// (`rule:config/ownership-is-the-trust-boundary`).
    ///
    /// # Errors
    ///
    /// [`SpoolUnusable`], when a create failed or a check did, with the check's repair where it
    /// named one.
    pub fn prepare_spool(&self) -> Result<PathBuf, SpoolUnusable> {
        let spool = self.spool();
        let unusable = |reason: String, help: Option<&str>| SpoolUnusable {
            reason,
            help: help.map(str::to_owned),
        };
        create_private_root(&spool)
            .map_err(|err| unusable(format!("{}: {err}", spool.display()), None))?;
        self.check()
            .map_err(|why| unusable(why.message().to_owned(), why.help()))?;
        // `trust::check` reads the directory and the one containing it, so this covers `debug/`.
        trust::check(&spool).map_err(|why| unusable(why.message().to_owned(), why.help()))
    }

    /// `rule:config/ownership-is-the-trust-boundary`'s check on the folder, and its canonical path:
    /// [`trust::check_alone`] for the default folder, [`trust::check`] for any other.
    ///
    /// # Errors
    ///
    /// The check's [`trust::Untrusted`].
    pub fn check(&self) -> Result<PathBuf, trust::Untrusted> {
        if self.beside_binary {
            trust::check_alone(&self.root)
        } else {
            trust::check(&self.root)
        }
    }

    /// Creates the folder and `cache/`, `tmp/`, `lsp/`, `logs/`, `run/` and `sessions/` in it, privately,
    /// and checks the folder with [`Folder::check`]. Anything that already exists is left as it is.
    ///
    /// The check runs after the root exists and before anything is created inside it, so a folder
    /// another account can write never gains subfolders from this call. It does not write
    /// `nvs.toml`. The result says whether this call created the folder itself, which `nvs init`
    /// prints.
    ///
    /// # Errors
    ///
    /// [`Unusable`] naming this folder, when a create failed or the check did.
    pub fn prepare(&self) -> Result<Prepared, Unusable> {
        let unusable = |reason: String, help: Option<&str>| Unusable {
            folder: Some(self.root.clone()),
            reason,
            help: help.map(str::to_owned),
        };
        let prepared = if self.root.is_dir() {
            Prepared::Kept
        } else {
            Prepared::Created
        };
        create_private_root(&self.root).map_err(|err| unusable(err.to_string(), None))?;
        self.check()
            .map_err(|why| unusable(why.message().to_owned(), why.help()))?;
        for sub in [
            self.cache(),
            self.tmp(),
            self.lsp_root(),
            self.logs(),
            self.run(),
            self.sessions_root(),
        ] {
            create_private_root(&sub)
                .map_err(|err| unusable(format!("{}: {err}", sub.display()), None))?;
        }
        Ok(prepared)
    }
}

/// What [`Folder::prepare`] did with the folder itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prepared {
    /// The folder did not exist, and this call created it.
    Created,
    /// The folder was already there, and passed the check.
    Kept,
}

/// Why the data folder cannot be used. The caller prints [`Unusable::warning`] once and carries on:
/// an unusable data folder never stops a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unusable {
    /// `None` when the folder could not even be located.
    folder: Option<PathBuf>,
    reason: String,
    /// The repair the ownership check named, when it named one.
    help: Option<String>,
}

impl Unusable {
    /// The repair, when the ownership check named one.
    #[must_use]
    pub fn help(&self) -> Option<&str> {
        self.help.as_deref()
    }

    /// The folder, when it was located.
    #[must_use]
    pub fn folder(&self) -> Option<&Path> {
        self.folder.as_deref()
    }

    /// What went wrong, in the words of the call that failed.
    #[must_use]
    pub fn reason(&self) -> &str {
        &self.reason
    }

    /// The one warning a command prints for this, with no trailing newline.
    #[must_use]
    pub fn warning(&self) -> String {
        let head = match &self.folder {
            Some(folder) => format!(
                "warning: Novis cannot use its data folder `{}`: {}",
                folder.display(),
                self.reason
            ),
            None => format!(
                "warning: Novis cannot find its data folder: {}",
                self.reason
            ),
        };
        format!(
            "{head}\n  \
             note: programs run without the compile cache, and `Core\\IO::createTemporaryDirectory` throws an \
             error.\n  \
             help: pass `--data <folder>` to use a folder that only this account can change."
        )
    }
}

/// Why the debug spool cannot be used, from [`Folder::prepare_spool`]. While it cannot, no request
/// is recorded, so `nvs debug` has nothing to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpoolUnusable {
    /// What went wrong, naming the directory it is about.
    reason: String,
    /// The repair the ownership check named, when it named one.
    help: Option<String>,
}

impl SpoolUnusable {
    /// What went wrong, in the words of the call that failed.
    #[must_use]
    pub fn reason(&self) -> &str {
        &self.reason
    }

    /// The repair, when the ownership check named one.
    #[must_use]
    pub fn help(&self) -> Option<&str> {
        self.help.as_deref()
    }

    /// One line for a log record: what is lost, then why.
    #[must_use]
    pub fn message(&self) -> String {
        format!(
            "Novis cannot record requests for `nvs debug`: {}",
            self.reason
        )
    }

    /// The warning a process prints for this once, with no trailing newline.
    #[must_use]
    pub fn warning(&self) -> String {
        match &self.help {
            Some(help) => format!("warning: {}\n  help: {help}", self.message()),
            None => format!("warning: {}", self.message()),
        }
    }
}

/// The process's data folder, or the reason there is none.
static CURRENT: OnceLock<Result<Folder, String>> = OnceLock::new();

/// Set by a failed [`prepare`]: the folder exists in [`CURRENT`] but must not be used.
static WITHDRAWN: AtomicBool = AtomicBool::new(false);

/// Names this process's data folder. The CLI calls it once, at startup, before anything reads it.
///
/// Returns `false` and changes nothing when a folder was already set, or already read through
/// [`current`] or [`prepare`]: a folder some code has used is the folder for the whole process.
#[must_use]
pub fn set(folder: Folder) -> bool {
    CURRENT.set(Ok(folder)).is_ok()
}

/// This process's data folder: the one [`set`] named, else [`Folder::beside_exe`].
///
/// `None` when the binary's own path could not be read, or after [`prepare`] found the folder
/// unusable.
#[must_use]
pub fn current() -> Option<&'static Folder> {
    if WITHDRAWN.load(Ordering::Relaxed) {
        return None;
    }
    located().as_ref().ok()
}

/// [`Folder::config_file`] of [`current`]: the file step 3 of
/// `rule:config/the-root-is-config-else-nvs-toml-else-the-shipped-defaults` reads, as
/// [`crate::resolve::roots`] takes it. `None` exactly when [`current`] is.
///
/// The first call in a process runs [`Folder::refresh_config`] on the file before handing it back,
/// so every lookup reads this version's template where the file is one an older version wrote and
/// nobody changed. Every lookup in the CLI and the language server takes the file from here, which
/// is what makes this the one place the refresh happens; what it found is not reported.
#[must_use]
pub fn config_file() -> Option<PathBuf> {
    static REFRESHED: std::sync::Once = std::sync::Once::new();
    let folder = current()?;
    REFRESHED.call_once(|| {
        if let (_, Some(text)) = folder.refresh_reading() {
            *READ.lock() = Some((folder.config_file(), text));
        }
    });
    Some(folder.config_file())
}

/// The text of [`config_file`]'s file as its first call read or wrote it, until `take_read`.
static READ: Mutex<Option<(PathBuf, String)>> = Mutex::new(None);

/// The text [`config_file`] kept, when `path` is its file. The first call empties the slot
/// whatever `path` is, so the text is read at most once and never outlives the start's first
/// configuration read.
pub(crate) fn take_read(path: &Path) -> Option<String> {
    let kept = READ.lock().take()?;
    (kept.0 == path).then_some(kept.1)
}

/// The hash in [`config_template`]'s marker line: `build.rs` hashes [`crate::default_file`].
const DEFAULT_HASH: &str = include!(concat!(env!("OUT_DIR"), "/default_hash.rs"));

/// The data folder's `nvs.toml` as Novis writes it: [`mark`]'s line for this version, then
/// [`crate::default_file`]. `nvs init` writes the template without the line, because that file is
/// the operator's to edit from the start.
#[must_use]
pub fn config_template() -> String {
    format!(
        "{MARK_HEAD}{}{MARK_WROTE}{MARK_HASH}{DEFAULT_HASH}\n{}",
        env!("CARGO_PKG_VERSION"),
        crate::default_file()
    )
}

/// Whether `text` is [`config_template`], compared without building it.
fn is_template(text: &str) -> bool {
    let Some((line, body)) = text.split_once('\n') else {
        return false;
    };
    body == crate::default_file()
        && line
            .strip_prefix(MARK_HEAD)
            .and_then(|rest| rest.strip_prefix(env!("CARGO_PKG_VERSION")))
            .and_then(|rest| rest.strip_prefix(MARK_WROTE))
            .and_then(|rest| rest.strip_prefix(MARK_HASH))
            == Some(DEFAULT_HASH)
}

/// `body` under the marker line that says Novis `version` wrote it: one comment line of plain text
/// ending in ` blake3:<hex>`, the hash of `body`'s bytes. [`unedited`] is the reading of it.
#[must_use]
pub fn mark(version: &str, body: &str) -> String {
    format!(
        "{MARK_HEAD}{version}{MARK_WROTE}{MARK_HASH}{}\n{body}",
        blake3::hash(body.as_bytes()).to_hex()
    )
}

/// How [`mark`]'s line starts.
const MARK_HEAD: &str = "# Novis ";
/// What comes after the version in [`mark`]'s line.
const MARK_WROTE: &str =
    " wrote this file. Novis updates it when you update Novis, unless you change it.";
/// What comes before the hash at the end of [`mark`]'s line.
const MARK_HASH: &str = " blake3:";

/// Whether `text` is [`mark`]'s output for some version, with nothing after the line changed: the
/// first line starts as the marker does and ends with the hash of everything after it. A file
/// without the line, or whose rest no longer matches the hash, is the operator's.
#[must_use]
pub fn unedited(text: &str) -> bool {
    let Some((line, body)) = text.split_once('\n') else {
        return false;
    };
    line.starts_with(MARK_HEAD)
        && line
            .strip_suffix(blake3::hash(body.as_bytes()).to_hex().as_str())
            .is_some_and(|head| head.ends_with(MARK_HASH))
}

/// What [`Folder::refresh_config`] found, and did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refresh {
    /// The file was an unedited template another version wrote, and is now [`config_template`].
    Replaced,
    /// The file is already [`config_template`], and was not written.
    Current,
    /// The file is not an unedited template, so it is the operator's and was not touched.
    Edited,
    /// Nothing was replaced, for the reason given: there is no file, the folder or the file fails
    /// the trust check, the file is a link or read-only, or the replacement could not be written.
    Skipped(String),
}

impl Folder {
    /// Replaces [`Folder::config_file`] with [`config_template`] when it is an unedited template of
    /// another version, so a file Novis wrote never stops a later version from reading its own
    /// configuration. A file somebody changed is never touched, and neither is one in a folder or
    /// with a file check that fails `rule:config/ownership-is-the-trust-boundary`, a link, or a
    /// read-only file.
    ///
    /// The replacement is atomic: the new text goes into a sibling file created only by this call,
    /// with the old file's mode and, on Unix, its owner and group, and is renamed over the old one,
    /// so a reader sees the old file or the new one and never part of either. Any failure leaves the
    /// old file as it was and is returned rather than printed: a service whose `nvs.toml` is
    /// read-only to it reads the file as it is, every start.
    pub fn refresh_config(&self) -> Refresh {
        self.refresh_reading().0
    }

    /// [`Folder::refresh_config`], and the file's text after it: the text it read, or the template
    /// it wrote. `None` when it skipped the file.
    fn refresh_reading(&self) -> (Refresh, Option<String>) {
        let file = self.config_file();
        let Ok(text) = std::fs::read_to_string(&file) else {
            let why = format!("`{}` cannot be read", file.display());
            return (Refresh::Skipped(why), None);
        };
        if is_template(&text) {
            return (Refresh::Current, Some(text));
        }
        if !unedited(&text) {
            return (Refresh::Edited, Some(text));
        }
        if let Err(why) = self.check().and_then(|_| trust::check(&file)) {
            return (Refresh::Skipped(why.message().to_owned()), None);
        }
        let old = match std::fs::symlink_metadata(&file) {
            Ok(old) if !old.is_file() => {
                let why = format!("`{}` is not a plain file", file.display());
                return (Refresh::Skipped(why), None);
            }
            Ok(old) if old.permissions().readonly() => {
                let why = format!("`{}` is read-only", file.display());
                return (Refresh::Skipped(why), None);
            }
            Ok(old) => old,
            Err(err) => return (Refresh::Skipped(err.to_string()), None),
        };
        let template = config_template();
        match replace(&file, &template, &old) {
            Ok(()) => (Refresh::Replaced, Some(template)),
            Err(err) => (Refresh::Skipped(err.to_string()), None),
        }
    }
}

/// Writes `text` into a new sibling of `file` with `old`'s permissions and renames it over `file`.
/// The sibling is deleted again when anything fails.
fn replace(file: &Path, text: &str, old: &std::fs::Metadata) -> std::io::Result<()> {
    use std::io::Write as _;

    let name = format!(".{}.{}.tmp", crate::resolve::LOCAL_FILE, std::process::id());
    let temp = file.with_file_name(name);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut out = options.open(&temp)?;
    let written = (|| {
        out.write_all(text.as_bytes())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};

            std::os::unix::fs::fchown(&out, Some(old.uid()), Some(old.gid()))?;
            out.set_permissions(std::fs::Permissions::from_mode(old.mode() & 0o7777))?;
        }
        #[cfg(not(unix))]
        let _ = old;
        out.sync_all()
    })();
    // Closed before the rename, which Windows refuses for a file this process still has open.
    drop(out);
    let renamed = written.and_then(|()| std::fs::rename(&temp, file));
    if renamed.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    renamed
}

/// [`CURRENT`], computed on first use.
fn located() -> &'static Result<Folder, String> {
    CURRENT.get_or_init(|| Folder::beside_exe().map_err(|err| err.to_string()))
}

/// The ownership check for `dir`, a directory something is about to write a file into: the
/// process's own default data folder gets [`Folder::check`], so its parent is not examined, and
/// every other directory gets [`trust::check`]. The paths are compared as spelled, so the same
/// directory named another way takes the full check.
///
/// # Errors
///
/// The check's [`trust::Untrusted`].
pub fn check(dir: &Path) -> Result<PathBuf, trust::Untrusted> {
    match current() {
        Some(folder) if folder.beside_binary && folder.root == dir => folder.check(),
        _ => trust::check(dir),
    }
}

/// [`Folder::prepare`] on this process's data folder. A failure withdraws the folder, so [`current`]
/// is `None` from then on.
///
/// # Errors
///
/// [`Unusable`], for the caller to print as one warning.
pub fn prepare() -> Result<(&'static Folder, Prepared), Unusable> {
    let folder = located().as_ref().map_err(|reason| Unusable {
        folder: None,
        reason: reason.clone(),
        help: None,
    })?;
    folder
        .prepare()
        .map(|prepared| (folder, prepared))
        .inspect_err(|_| {
            WITHDRAWN.store(true, Ordering::Relaxed);
        })
}

/// Creates `path` and every missing directory above it, privately; an existing directory is
/// success and is left as it is.
///
/// On Unix each directory this creates is `0700` from the moment it exists. On Windows the topmost
/// one it creates gets the protected DACL the module doc describes, and the rest inherit it.
///
/// # Errors
///
/// The error of the create that failed, including a path that exists and is not a directory.
pub fn create_private_root(path: &Path) -> std::io::Result<()> {
    let mut missing = Vec::new();
    let mut at = Some(path);
    while let Some(dir) = at {
        if dir.as_os_str().is_empty() || dir.is_dir() {
            break;
        }
        missing.push(dir);
        at = dir.parent();
    }
    for (index, dir) in missing.iter().rev().enumerate() {
        match platform::create(dir, index == 0) {
            Ok(()) => {}
            // Another process made it between the walk and this create.
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists && dir.is_dir() => {}
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

/// Makes `file`'s folder with [`create_private_root`] where it is missing, and runs
/// [`trust::check`] before anything opens `file`: on the file and its folder where the file is
/// there, and on the folder where it is not. A file another account planted while the folder was
/// open to it is refused after the folder is repaired too.
///
/// Cost: the trust check's few reads, once per open of a file that stays open.
///
/// # Errors
///
/// The create's error, or the check's message with its repair where it named one.
pub fn prepare_private_file(file: &Path) -> std::io::Result<()> {
    let folder = file
        .parent()
        .ok_or_else(|| std::io::Error::other(format!("{} names no file", file.display())))?;
    create_private_root(folder)?;
    // Not `exists`, which follows a link: one that leads nowhere is an entry to judge as well.
    let judged = if std::fs::symlink_metadata(file).is_ok() {
        file
    } else {
        folder
    };
    trust::check(judged).map(drop).map_err(|why| {
        let help = why.help().map(|help| format!(". {help}"));
        std::io::Error::other(format!("{}{}", why.message(), help.unwrap_or_default()))
    })
}

/// Creates the one directory `path`, whose parent exists. On Unix it is `0700` from the moment it
/// exists; on Windows it inherits its parent's DACL.
///
/// # Errors
///
/// The create's error, and `AlreadyExists` when anything is at `path` already, which is what lets
/// a caller choosing a fresh name retry with another.
pub fn create_private_dir(path: &Path) -> std::io::Result<()> {
    platform::create(path, false)
}

/// The file in [`developer`]'s folder that holds the developer's private debug key
/// (`rule:testing/a-server-is-reached-by-listed-keys-only`).
pub const DEVELOPER_KEY: &str = "debug-key.pem";

/// The file in [`developer`]'s folder that holds the developer's debug viewer token, which every
/// local `nvs debug` of that person admits ([`crate::viewer::own_token_file`]).
pub const DEVELOPER_TOKEN: &str = "debug-viewer.token";

/// The developer's own Novis folder, outside every project and every data folder: the platform's
/// configuration folder and `nvs` in it. `None` where the environment names no such folder.
///
/// It holds what belongs to a person and not to a deployment: the private key `nvs debug key`
/// makes ([`DEVELOPER_KEY`]) and the debug viewer's token ([`DEVELOPER_TOKEN`]). Nothing creates
/// it but the code that writes into it, with [`create_private_root`].
#[must_use]
pub fn developer() -> Option<PathBuf> {
    developer_for(std::env::consts::OS, |name| std::env::var_os(name))
}

/// [`developer`] on the platform `os` names, reading the environment through `env`:
/// `%APPDATA%\nvs` on Windows, `~/Library/Application Support/nvs` on macOS, and elsewhere
/// `$XDG_CONFIG_HOME/nvs`, or `~/.config/nvs` where that is unset or not absolute.
#[must_use]
pub fn developer_for(
    os: &str,
    env: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    let absolute = |name: &str| absolute_var(os, &env, name);
    let base = match os {
        "windows" => absolute("APPDATA")?,
        "macos" => absolute("HOME")?
            .join("Library")
            .join("Application Support"),
        _ => match absolute("XDG_CONFIG_HOME") {
            Some(config) => config,
            None => absolute("HOME")?.join(".config"),
        },
    };
    Some(base.join("nvs"))
}

/// The environment variable `name` as a folder, where it names one on the platform `os`.
fn absolute_var(
    os: &str,
    env: &impl Fn(&str) -> Option<std::ffi::OsString>,
    name: &str,
) -> Option<PathBuf> {
    // A relative value names no folder (the XDG specification ignores one), so it is skipped.
    // `has_root` and not `is_absolute`, so a test of one platform's rule runs on every host.
    env(name)
        .map(PathBuf::from)
        .filter(|path| path.has_root() || (os == "windows" && !path.as_os_str().is_empty()))
}

/// The user's own cache folder for Novis: the platform's cache folder and `nvs` in it. `None`
/// where the environment names no such folder.
///
/// It holds what `nvs` can rebuild and keeps per user where the data folder cannot be written,
/// which is the editor's index file `nvs code` saves (`rule:tooling/nvs-code-answers-about-the-project`).
/// Nothing creates it but the code that writes into it, with [`create_private_root`].
#[must_use]
pub fn user_cache() -> Option<PathBuf> {
    user_cache_for(std::env::consts::OS, |name| std::env::var_os(name))
}

/// [`user_cache`] on the platform `os` names, reading the environment through `env`:
/// `%LOCALAPPDATA%\nvs` on Windows, `~/Library/Caches/nvs` on macOS, and elsewhere
/// `$XDG_CACHE_HOME/nvs`, or `~/.cache/nvs` where that is unset or not absolute.
#[must_use]
pub fn user_cache_for(
    os: &str,
    env: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    let absolute = |name: &str| absolute_var(os, &env, name);
    let base = match os {
        "windows" => absolute("LOCALAPPDATA")?,
        "macos" => absolute("HOME")?.join("Library").join("Caches"),
        _ => match absolute("XDG_CACHE_HOME") {
            Some(cache) => cache,
            None => absolute("HOME")?.join(".cache"),
        },
    };
    Some(base.join("nvs"))
}

#[cfg(unix)]
mod platform {
    use std::path::Path;

    /// One directory, `0700` at creation. `_top` is a Windows distinction.
    pub(super) fn create(path: &Path, _top: bool) -> std::io::Result<()> {
        use std::os::unix::fs::DirBuilderExt;

        std::fs::DirBuilder::new().mode(0o700).create(path)
    }
}

#[cfg(windows)]
mod platform {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use windows_sys::Win32::Foundation::{HLOCAL, LocalFree};
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
    use windows_sys::Win32::Storage::FileSystem::CreateDirectoryW;

    /// A security descriptor built from SDDL, freed with `LocalFree` on every path out.
    #[derive(Debug)]
    struct Descriptor(PSECURITY_DESCRIPTOR);

    impl Descriptor {
        /// The descriptor `sddl` describes.
        ///
        /// # Errors
        ///
        /// The OS error when `sddl` does not parse.
        #[expect(
            unsafe_code,
            reason = "one `advapi32` call over a NUL-terminated buffer this frame owns; the \
                      descriptor it allocates is owned by the returned guard, which frees it"
        )]
        fn from_sddl(sddl: &str) -> std::io::Result<Self> {
            let wide: Vec<u16> = sddl.encode_utf16().chain(Some(0)).collect();
            let mut raw: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
            let built = unsafe {
                ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    wide.as_ptr(),
                    SDDL_REVISION_1,
                    &mut raw,
                    std::ptr::null_mut(),
                )
            };
            if built == 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(Self(raw))
        }

        /// The attributes a create call takes, pointing at this descriptor. They must not outlive it.
        fn attributes(&self) -> SECURITY_ATTRIBUTES {
            SECURITY_ATTRIBUTES {
                nLength: u32::try_from(std::mem::size_of::<SECURITY_ATTRIBUTES>())
                    .expect("a Win32 struct is far smaller than a `u32` counts"),
                lpSecurityDescriptor: self.0,
                bInheritHandle: 0,
            }
        }
    }

    impl Drop for Descriptor {
        #[expect(
            unsafe_code,
            reason = "`ConvertStringSecurityDescriptorToSecurityDescriptorW` allocates with \
                      `LocalAlloc`, so this is the documented way to release it"
        )]
        fn drop(&mut self) {
            unsafe { LocalFree(self.0 as HLOCAL) };
        }
    }

    /// One directory: with the protected, inheritable DACL when it is the `top` of what a call
    /// creates, else inheriting its parent's.
    ///
    /// The DACL is set by the create itself, so there is no moment in which the directory exists
    /// with the DACL it would have inherited. The SID and never an account name, because a name
    /// is localized.
    ///
    /// # Errors
    ///
    /// The create's error, and `InvalidInput` for a path with a NUL in it, as [`std::fs`] gives.
    /// Windows would read such a path only up to the NUL and create another folder.
    #[expect(
        unsafe_code,
        reason = "one `CreateDirectoryW` over a NUL-terminated name this frame owns and attributes \
                  whose descriptor is owned by a guard that outlives the call"
    )]
    pub(super) fn create(path: &Path, top: bool) -> std::io::Result<()> {
        if !top {
            return std::fs::create_dir(path);
        }
        let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        if wide.contains(&0) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "the path of a folder has a NUL character in it",
            ));
        }
        wide.push(0);
        let sid = crate::trust::owner_sid().ok_or_else(|| {
            std::io::Error::other(
                "this process's own account could not be read from its token, so a folder only \
                 it can reach cannot be described",
            )
        })?;
        let descriptor = Descriptor::from_sddl(&format!(
            "D:P(A;OICI;FA;;;{sid})(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)"
        ))?;
        let attributes = descriptor.attributes();
        let made = unsafe { CreateDirectoryW(wide.as_ptr(), &attributes) };
        // Read before the descriptor is freed, because that call may set the thread's last error.
        let result = if made == 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        };
        drop(descriptor);
        result
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{Folder, NAME, create_private_root, prepare_private_file};
    use crate::trust;

    fn scratch(name: &str) -> nvs_repo::Scratch {
        nvs_repo::scratch(&format!("data-{name}"))
    }

    // covers: directive:debug.remote
    #[test]
    fn debug_remote_config_puts_the_developer_folder_in_the_platform_configuration_folder() {
        use std::ffi::OsString;
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| OsString::from(value))
            }
        };
        let developer = super::developer_for;
        assert_eq!(
            developer(
                "windows",
                env(&[("APPDATA", r"C:\Users\ana\AppData\Roaming")])
            ),
            Some(PathBuf::from(r"C:\Users\ana\AppData\Roaming").join("nvs"))
        );
        assert_eq!(developer("windows", env(&[])), None);
        assert_eq!(
            developer("macos", env(&[("HOME", "/Users/ana")])),
            Some(PathBuf::from("/Users/ana/Library/Application Support/nvs"))
        );
        assert_eq!(
            developer(
                "linux",
                env(&[("XDG_CONFIG_HOME", "/cfg"), ("HOME", "/home/ana")])
            ),
            Some(PathBuf::from("/cfg/nvs"))
        );
        assert_eq!(
            developer(
                "linux",
                env(&[("XDG_CONFIG_HOME", "cfg"), ("HOME", "/home/ana")])
            ),
            Some(PathBuf::from("/home/ana/.config/nvs")),
            "a relative XDG_CONFIG_HOME is ignored"
        );
        assert_eq!(developer("linux", env(&[])), None);
    }

    // covers: tools:cli/nvs-code
    #[test]
    fn the_user_cache_folder_is_the_platform_cache_folder() {
        use std::ffi::OsString;
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| OsString::from(value))
            }
        };
        let cache = super::user_cache_for;
        assert_eq!(
            cache(
                "windows",
                env(&[("LOCALAPPDATA", r"C:\Users\ana\AppData\Local")])
            ),
            Some(PathBuf::from(r"C:\Users\ana\AppData\Local").join("nvs"))
        );
        assert_eq!(cache("windows", env(&[])), None);
        assert_eq!(
            cache("macos", env(&[("HOME", "/Users/ana")])),
            Some(PathBuf::from("/Users/ana/Library/Caches/nvs"))
        );
        assert_eq!(
            cache(
                "linux",
                env(&[("XDG_CACHE_HOME", "/cache"), ("HOME", "/home/ana")])
            ),
            Some(PathBuf::from("/cache/nvs"))
        );
        assert_eq!(
            cache(
                "linux",
                env(&[("XDG_CACHE_HOME", "cache"), ("HOME", "/home/ana")])
            ),
            Some(PathBuf::from("/home/ana/.cache/nvs")),
            "a relative XDG_CACHE_HOME is ignored"
        );
        assert_eq!(cache("linux", env(&[])), None);
    }

    #[test]
    fn a_relative_flag_resolves_against_the_working_directory() {
        let cwd = scratch("relative");
        let folder = Folder::locate(Some(Path::new("data")), &cwd).expect("a flag never fails");
        assert_eq!(folder.root(), cwd.join("data"));
    }

    #[test]
    fn an_absolute_flag_is_used_as_it_is() {
        let cwd = scratch("cwd");
        let elsewhere = scratch("absolute");
        let folder = Folder::locate(Some(&elsewhere), &cwd).expect("a flag never fails");
        assert_eq!(folder.root(), elsewhere.path());
    }

    #[test]
    fn with_no_flag_the_folder_is_beside_the_running_binary() {
        let exe = trust::canonical(&std::env::current_exe().unwrap()).unwrap();
        let beside = exe.parent().unwrap().join(NAME);
        let cwd = scratch("no-flag");
        assert_eq!(Folder::locate(None, &cwd).unwrap().root(), beside);
        assert_eq!(
            super::current().map(Folder::root),
            Some(beside.as_path()),
            "a process that never set a folder reads the one beside its binary"
        );
    }

    /// The start's text of the configuration file is gone after the first read, also where that
    /// read was for another file.
    #[test]
    fn the_kept_configuration_text_is_empty_after_the_first_read() {
        let kept = Path::new("kept-by-this-test/nvs.toml");
        *super::READ.lock() = Some((kept.to_owned(), "[mode]".to_owned()));
        assert_eq!(super::take_read(Path::new("another/nvs.toml")), None);
        assert_eq!(super::take_read(kept), None, "the first read left the text");
    }

    #[test]
    fn the_paths_are_inside_the_folder() {
        let folder = Folder::new(PathBuf::from("data"));
        let root = Path::new("data");
        assert_eq!(folder.config_file(), root.join("nvs.toml"));
        assert_eq!(folder.cache(), root.join("cache"));
        assert_eq!(folder.tmp(), root.join("tmp"));
        assert_eq!(folder.lsp("1.2.3"), root.join("lsp").join("1.2.3"));
        assert_eq!(
            folder.sessions(),
            root.join("sessions").join("session.sqlite")
        );
        assert_eq!(folder.logs(), root.join("logs"));
        assert_eq!(folder.service_log(), root.join("logs").join("nvs.log"));
        assert_eq!(folder.spool(), root.join("debug").join("spool"));
        assert_eq!(
            folder.debug_index(),
            root.join("debug").join("index.sqlite")
        );
    }

    /// The spool is created private beside a prepared folder, and a spool directory other accounts
    /// can change is refused.
    #[test]
    fn the_spool_is_created_private_and_one_others_can_write_is_refused() {
        let dir = scratch("spool");
        let folder = Folder::new(dir.join("bin").join(NAME));
        folder.prepare().expect("a fresh folder is usable");
        let spool = folder.prepare_spool().expect("a fresh spool is usable");
        assert_eq!(spool, trust::canonical(&folder.spool()).unwrap());
        #[cfg(unix)]
        for path in [folder.debug(), folder.spool()] {
            use std::os::unix::fs::PermissionsExt;

            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700, "{} is private", path.display());
        }
        #[cfg(windows)]
        for path in [folder.debug(), folder.spool()] {
            assert_eq!(
                trust::exposure(&path),
                None,
                "{} is private",
                path.display()
            );
        }

        open_to_others(&folder.spool());
        let unusable = folder
            .prepare_spool()
            .expect_err("a spool other accounts can change is refused");
        assert!(
            unusable.reason().contains(
                &trust::canonical(&folder.spool())
                    .unwrap()
                    .display()
                    .to_string()
            ),
            "the reason names the spool: {}",
            unusable.reason()
        );
    }

    /// The session file's folder is private in a data folder every account may read, which is what
    /// an operator's `mkdir` and systemd's `StateDirectory=` make. A session file or folder that
    /// another account can write is refused before it is opened.
    // covers: tools:config/trust
    #[test]
    fn the_session_file_is_private_and_one_others_can_write_is_refused() {
        let dir = scratch("sessions");
        let folder = Folder::new(dir.join("bin").join(NAME));
        create_private_root(folder.root()).expect("the operator's folder");
        #[cfg(unix)]
        let mode = |path: &Path, bits: u32| {
            use std::os::unix::fs::PermissionsExt;

            std::fs::set_permissions(path, std::fs::Permissions::from_mode(bits)).expect("a mode");
        };
        #[cfg(unix)]
        mode(folder.root(), 0o755);

        folder.prepare().expect("a readable folder is usable");
        assert_eq!(
            trust::exposure(&folder.sessions_root()),
            None,
            "no other account reaches a session id"
        );
        prepare_private_file(&folder.sessions()).expect("a file that is not there yet");
        std::fs::write(folder.sessions(), "").expect("the session file");
        prepare_private_file(&folder.sessions()).expect("this account's own file");

        #[cfg(unix)]
        {
            mode(&folder.sessions(), 0o666);
            let why = prepare_private_file(&folder.sessions())
                .expect_err("a file another account can write is refused");
            assert!(why.to_string().contains("session.sqlite"), "{why}");
            mode(&folder.sessions(), 0o600);
            prepare_private_file(&folder.sessions()).expect("the repaired file");
        }

        open_to_others(&folder.sessions_root());
        prepare_private_file(&folder.sessions())
            .expect_err("a folder another account can write is refused");
    }

    /// A path with a NUL in it is refused, and no folder with the text before the NUL is created.
    #[test]
    fn a_folder_path_with_a_nul_creates_nothing() {
        let dir = scratch("nul");
        for top in [true, false] {
            let error = super::platform::create(&dir.join("cut\0rest"), top)
                .expect_err("no folder has such a name");
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput, "{error}");
            assert!(!dir.join("cut").exists(), "the path was cut at the NUL");
        }
    }

    /// The folder and the directory above it are both created here, because the trust check reads
    /// the parent too and a scratch directory under `target/` may inherit a group's write grant.
    #[test]
    fn prepare_creates_private_folders_that_pass_the_trust_check() {
        let dir = scratch("prepare");
        let folder = Folder::new(dir.join("bin").join(NAME));

        folder.prepare().expect("a fresh folder is usable");
        folder
            .prepare()
            .expect("and an existing one is left as it is");

        let made = [
            dir.join("bin"),
            folder.root().to_path_buf(),
            folder.cache(),
            folder.tmp(),
            folder.root().join("lsp"),
            folder.root().join("logs"),
        ];
        for path in &made {
            assert!(path.is_dir(), "{} was created", path.display());
        }
        trust::check(folder.root()).expect("the folder and its parent pass the trust check");
        trust::check(&folder.cache()).expect("and so does a subfolder");
        #[cfg(unix)]
        for path in &made {
            use std::os::unix::fs::PermissionsExt;

            let mode = std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700, "{} is private", path.display());
        }
        // The DACL read back: no group or world principal may read what the folder contains,
        // which an inherited DACL on a drive's ordinary folders would allow.
        #[cfg(windows)]
        for path in &made {
            assert_eq!(trust::exposure(path), None, "{} is private", path.display());
        }
    }

    /// The folder an administrator creates, and the `nvs.toml` written there, pass the check for
    /// `LocalSystem` and for a virtual account, because their owner is an administrator. An
    /// account that is not an administrator owns them itself, and they pass for that account.
    // covers: tools:server/nvs-service
    #[cfg(windows)]
    #[test]
    fn a_folder_an_administrator_creates_passes_for_the_service_accounts() {
        let dir = scratch("service-owner");
        let folder = Folder::new(dir.join(NAME));
        folder.prepare().expect("a scratch folder is usable");
        let file = folder.config_file();
        std::fs::write(&file, "").unwrap();
        let accounts = if trust::Account::current().unwrap().administrator() {
            vec![
                trust::Account::named("LocalSystem").unwrap(),
                trust::Account::named(r"NT SERVICE\Shop").unwrap(),
            ]
        } else {
            vec![trust::Account::current().unwrap()]
        };
        for account in &accounts {
            trust::check_alone_as(folder.root(), account)
                .unwrap_or_else(|why| panic!("{account:?}: {}", why.message()));
            trust::check_as(&file, account)
                .unwrap_or_else(|why| panic!("{account:?}: {}", why.message()));
        }
    }

    /// Lets every signed-in account change `dir`: mode `0777` on Unix, and on Windows the grant a
    /// drive's stock ACL gives `Authenticated Users` (`S-1-5-11`), inherited by what is created in it.
    fn open_to_others(dir: &Path) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o777)).unwrap();
        }
        #[cfg(windows)]
        {
            let granted = nvs_repo::spawn("icacls", &[])
                .arg(dir)
                .arg("/grant")
                .arg("*S-1-5-11:(OI)(CI)(M)")
                .output()
                .expect("`icacls` ships with every supported Windows");
            assert!(
                granted.status.success(),
                "{}",
                String::from_utf8_lossy(&granted.stderr)
            );
        }
    }

    /// Lets every signed-in account replace what `dir` contains: mode `0777` on Unix, and full
    /// control for `Authenticated Users` on Windows, whose delete-child right the stock `Modify`
    /// grant lacks.
    fn replaceable_by_others(dir: &Path) {
        #[cfg(unix)]
        open_to_others(dir);
        #[cfg(windows)]
        {
            let granted = nvs_repo::spawn("icacls", &[])
                .arg(dir)
                .arg("/grant")
                .arg("*S-1-5-11:(OI)(CI)(F)")
                .output()
                .expect("`icacls` ships with every supported Windows");
            assert!(
                granted.status.success(),
                "{}",
                String::from_utf8_lossy(&granted.stderr)
            );
        }
    }

    /// The default folder is checked without the binary's directory, which other accounts may
    /// change here; the same folder named by `--data` is checked with it and is unusable,
    /// because another account can replace it. The cache and temporary folders inside the
    /// default one pass the full check, because their parent is the private data folder.
    #[test]
    fn the_default_folder_is_checked_without_its_parent_and_a_named_one_with_it() {
        let dir = nvs_repo::scratch_private("data-default-trust");
        let bin = dir.join("bin");
        std::fs::create_dir(&bin).unwrap();
        replaceable_by_others(&bin);
        trust::check(&bin).expect_err("the binary's directory fails the full check");

        let default = Folder::beside(&bin);
        assert!(default.is_default());
        default
            .prepare()
            .expect("the default folder is checked by itself");
        trust::check(&default.cache()).expect("the cache folder passes the full check");
        trust::check(&default.tmp()).expect("and so does the temporary folder");

        let named = Folder::new(bin.join(NAME));
        assert!(!named.is_default());
        let unusable = named
            .prepare()
            .expect_err("a folder `--data` names is checked with its parent");
        assert!(
            unusable
                .reason()
                .contains(&trust::canonical(&bin).unwrap().display().to_string()),
            "the reason names the binary's directory: {}",
            unusable.reason()
        );
    }

    #[test]
    fn a_folder_that_cannot_be_created_gives_one_warning() {
        let dir = scratch("blocked");
        let blocker = dir.join("file");
        std::fs::write(&blocker, "").unwrap();
        let folder = Folder::new(blocker.join(NAME));

        let unusable = folder.prepare().expect_err("a file is in the way");

        assert_eq!(unusable.folder(), Some(folder.root()));
        let warning = unusable.warning();
        assert!(warning.starts_with("warning: "), "{warning}");
        assert!(
            warning.contains(&folder.root().display().to_string()),
            "{warning}"
        );
        assert!(warning.contains("--data <folder>"), "{warning}");
        assert!(!blocker.join(NAME).exists());
    }

    /// An existing folder is checked and never re-permissioned.
    #[cfg(unix)]
    #[test]
    fn an_existing_folder_others_can_write_is_unusable_and_left_alone() {
        use std::os::unix::fs::PermissionsExt;

        let dir = scratch("shared");
        let parent = dir.join("bin");
        super::create_private_root(&parent).unwrap();
        let folder = Folder::new(parent.join(NAME));
        std::fs::create_dir(folder.root()).unwrap();
        std::fs::set_permissions(folder.root(), std::fs::Permissions::from_mode(0o777)).unwrap();

        let unusable = folder
            .prepare()
            .expect_err("a world-writable folder fails the check");

        assert!(
            unusable.reason().contains("writable"),
            "{}",
            unusable.reason()
        );
        let mode = std::fs::metadata(folder.root())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o777, "the folder's mode is not changed");
        assert!(!folder.cache().exists(), "nothing is created inside it");
    }

    /// An older version's template: a block this version does not know, under that version's
    /// marker line.
    const OLD_BODY: &str = "# the template an older Novis shipped\n[control]\n# socket = \"\"\n";

    /// A prepared data folder in a private scratch directory, with `text` as its `nvs.toml`.
    fn data_with(name: &str, text: &str) -> (nvs_repo::Scratch, Folder) {
        let dir = nvs_repo::scratch_private(&format!("data-refresh-{name}"));
        let folder = Folder::new(dir.join("data"));
        folder.prepare().expect("a private folder is usable");
        std::fs::write(folder.config_file(), text).unwrap();
        (dir, folder)
    }

    #[test]
    fn the_marker_line_names_the_version_and_the_hash_of_the_rest() {
        let written = super::mark("0.0.1", OLD_BODY);
        let (line, rest) = written.split_once('\n').unwrap();
        assert!(line.starts_with("# Novis 0.0.1 wrote this file."), "{line}");
        assert!(
            line.ends_with(&format!(
                " blake3:{}",
                blake3::hash(OLD_BODY.as_bytes()).to_hex()
            )),
            "{line}"
        );
        assert_eq!(rest, OLD_BODY);
        assert!(super::unedited(&written));
        assert!(super::unedited(&super::config_template()));
        assert_eq!(
            super::config_template(),
            super::mark(env!("CARGO_PKG_VERSION"), crate::default_file()),
            "the hash `build.rs` wrote is the shipped file's"
        );
        assert!(super::is_template(&super::config_template()));
        assert!(!super::is_template(&written));
        assert!(!super::unedited(&written.replace("# socket", "socket")));
        assert!(!super::unedited(OLD_BODY));
        assert!(!super::unedited(""));
    }

    #[test]
    fn an_unedited_older_template_is_replaced_and_a_current_one_is_not_written() {
        let (_dir, folder) = data_with("old", &super::mark("0.0.1", OLD_BODY));

        assert_eq!(folder.refresh_config(), super::Refresh::Replaced);
        let file = folder.config_file();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            super::config_template()
        );
        trust::check(&file).expect("the replacement passes the trust check");
        let leftovers: Vec<_> = std::fs::read_dir(folder.root())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .filter(|name| name.to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");

        let before = std::fs::metadata(&file).unwrap().modified().unwrap();
        assert_eq!(folder.refresh_config(), super::Refresh::Current);
        assert_eq!(
            std::fs::metadata(&file).unwrap().modified().unwrap(),
            before,
            "a current file is not written"
        );
    }

    #[test]
    fn an_edited_file_and_a_file_without_the_marker_are_never_touched() {
        let edited = super::mark("0.0.1", OLD_BODY).replace("# socket", "socket");
        for (name, text) in [("edited", edited.as_str()), ("unmarked", OLD_BODY)] {
            let (_dir, folder) = data_with(name, text);
            assert_eq!(folder.refresh_config(), super::Refresh::Edited, "{name}");
            assert_eq!(
                std::fs::read_to_string(folder.config_file()).unwrap(),
                text,
                "{name}"
            );
        }
    }

    #[test]
    fn a_read_only_file_is_left_as_it_is() {
        let old = super::mark("0.0.1", OLD_BODY);
        let (_dir, folder) = data_with("read-only", &old);
        let file = folder.config_file();
        let mut permissions = std::fs::metadata(&file).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&file, permissions.clone()).unwrap();

        let refreshed = folder.refresh_config();
        assert!(
            matches!(refreshed, super::Refresh::Skipped(_)),
            "{refreshed:?}"
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), old);

        #[expect(
            clippy::permissions_set_readonly_false,
            reason = "the scratch folder's own file, made writable again so it can be deleted"
        )]
        permissions.set_readonly(false);
        std::fs::set_permissions(&file, permissions).unwrap();
    }
}
