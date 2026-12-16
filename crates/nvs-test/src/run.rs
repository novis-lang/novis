//! Running one [`Case`] and deciding whether it passed.
//!
//! ## Why a subprocess
//!
//! Every program a case names is run by spawning the `nvs` binary, not by
//! calling the compiler in-process. It costs a process launch per case, and
//! buys what is worth more than that: a case that hits a contained
//! engine failure (`rule:errors/escalation-ladder`)
//! reports as one failure instead of taking the runner down with it; the exit
//! status and the two output streams are the same ones a user sees.
//!
//! ## Why the program is always called `case.nvs`
//!
//! A diagnostic renders the path it was given, so an absolute temporary path
//! would put a machine-specific string into every expectation that covers a
//! compile error. The program is written into a fresh directory as
//! `case.nvs`, and the child's working directory is that directory, so the
//! rendered path is exactly `case.nvs` on both CI legs.

use std::ffi::OsStr;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};

use crate::case::{Case, CopiedFile, ExtensionFixture, Subcommand};
use crate::expect::{matches, normalize, shown};

/// How long one case's process may run before the runner gives up on it.
///
/// Not a performance budget. It is the line past which a case has stopped
/// running and started being wedged, and it is set far above what the slowest
/// healthy case costs rather than close to it.
///
/// The headroom is for the handful of cases that spawn child processes, whose
/// cost is set by how contended the machine is and not by what they compute: a
/// pooled suite sharing a machine with a build makes every process creation a
/// scheduling question, and a deadline drawn just above what those cases take
/// on an idle machine reports them as wedged on a busy one. That failure reads
/// as a defect in whatever the case was about, which is the most expensive
/// wrong answer this constant can give.
///
/// It exists because without it one wedged case takes the suite with it, and a
/// suite that hangs reports nothing at all. On a hosted runner that is the
/// difference between a red build and one that burns the whole job budget
/// before anything says why — which this still buys, a wedged case being one
/// that would not have finished at any deadline.
pub const CASE_TIMEOUT: Duration = Duration::from_secs(300);

/// How the runner reaches the binary it drives, and which cases it runs.
#[derive(Debug, Clone)]
pub struct Options {
    /// The `nvs` binary that runs each case.
    pub nvs: PathBuf,
    /// Run only cases whose path or title contains this.
    pub filter: Option<String>,
    /// How many cases are in flight at once. Every case is its own process
    /// in its own directory already, so this only says how many of those
    /// run side by side; [`crate::run()`] owns what the pool buys.
    pub jobs: usize,
    /// How long one case's process may run before it is killed and reported as
    /// a failure. [`CASE_TIMEOUT`] is the default and owns the reasoning.
    pub timeout: Duration,
    /// Run only these case files of the trees, compared by path with either
    /// slash. `None` runs every case the trees hold; [`crate::run()`] refuses a
    /// listed file no tree holds.
    pub only: Option<Vec<PathBuf>>,
    /// Run only the cases in this part of the selection
    /// (`rule:testing/tags-and-shards-select-what-runs`). `None` runs every selected case.
    pub shard: Option<crate::Shard>,
    /// Record each case into this directory: every `nvs` process the case
    /// starts writes its coverage counters and its footprint log there, under
    /// the case's [`record_name`], and compiles with no artifact cache.
    pub record: Option<PathBuf>,
    /// The directory each case's working directory is made under. The run
    /// creates it when it is missing and deletes it, whole, when it finishes,
    /// so it is a directory this run owns: `nvs test` passes a fresh one under
    /// the runtime's temporary root.
    pub root: PathBuf,
    /// Also run each case [`shares_a_worker`] admits on this worker, once its
    /// fresh run has passed, and fail it when the two outputs differ. `None`
    /// runs every case fresh only.
    pub shared: Option<Arc<dyn SharedWorker>>,
    /// Variables every `nvs` process of every case gets, ahead of the case's
    /// own `--ENV--`, so a case's own value wins. `nvs test --opt-level` puts
    /// its level here.
    pub nvs_env: Vec<(String, String)>,
}

/// One worker that runs many cases' programs in turn, for `nvs test
/// --shared-worker` (`rule:security/isolate-shares-nothing`).
///
/// `nvs-test` compiles nothing, so the binary that drives it supplies this.
/// Each call runs the program at `path` in an isolate of its own, on the same
/// worker as every case before it. A case whose output there differs from its
/// fresh run read something an earlier case left behind.
pub trait SharedWorker: Send + Sync + std::fmt::Debug {
    /// Runs the program at `path` and returns what it wrote to standard
    /// output.
    ///
    /// # Errors
    ///
    /// The message to report when the program did not compile, threw, or the
    /// worker could not run it.
    fn run(&self, path: &Path) -> Result<String, String>;
}

impl Options {
    /// The defaults: this very binary, and as many cases
    /// at once as the machine has hardware threads, writing under `root`.
    ///
    /// # Errors
    ///
    /// Fails when the running executable's own path cannot be determined.
    pub fn from_current_exe(root: PathBuf) -> io::Result<Self> {
        Ok(Self {
            nvs: std::env::current_exe()?,
            filter: None,
            jobs: std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get),
            timeout: CASE_TIMEOUT,
            only: None,
            shard: None,
            record: None,
            root,
            shared: None,
            nvs_env: Vec::new(),
        })
    }
}

/// The file name a recorded case's files start with, from the path the report
/// names it by: `/` and `\` become `~`, every other byte that is not an ASCII
/// letter, digit, `.`, `_` or `-` becomes `@` and two hex digits, so two paths
/// never share a name and none holds a `%` the profile runtime would expand.
/// `tests/conformance/a b.nvst` is `tests~conformance~a@20b.nvst`.
///
/// A name longer than [`RECORD_NAME_MAX`] bytes keeps its first
/// [`RECORD_NAME_KEEP`] and ends in `@` and the 64-bit FNV-1a hash of the whole
/// name as sixteen hex digits, so the path a profile is written to stays inside
/// Windows' 260-character limit however long a case's name is.
/// `tools/nv/proofs/run.ts`'s `recordName` follows the same rule.
#[must_use]
pub fn record_name(label: &str) -> String {
    let mut name = String::with_capacity(label.len());
    for byte in label.bytes() {
        match byte {
            b'/' | b'\\' => name.push('~'),
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b'-' => {
                name.push(char::from(byte));
            }
            other => name.push_str(&format!("@{other:02x}")),
        }
    }
    if name.len() <= RECORD_NAME_MAX {
        return name;
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in name.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{}@{hash:016x}", &name[..RECORD_NAME_KEEP])
}

/// The longest name [`record_name`] leaves whole.
pub const RECORD_NAME_MAX: usize = 96;
/// How much of a longer name it keeps before the hash.
pub const RECORD_NAME_KEEP: usize = 64;

/// The environment every `nvs` process of `case` gets when [`Options::record`]
/// names a directory: `LLVM_PROFILE_FILE` as `<dir>/<name>-%p.profraw`, one
/// file per process, `NVS_FOOTPRINT_LOG` as `<dir>/<name>.log`, which they
/// share, and `NOVIS_NO_FILE_CACHE`, so each compile runs whole. Empty when
/// nothing is recorded.
#[must_use]
pub fn recording(case: &Case, opts: &Options) -> Vec<(String, String)> {
    let Some(dir) = &opts.record else {
        return Vec::new();
    };
    let name = record_name(&case.path.display().to_string());
    vec![
        (
            "LLVM_PROFILE_FILE".to_owned(),
            dir.join(format!("{name}-%p.profraw")).display().to_string(),
        ),
        (
            "NVS_FOOTPRINT_LOG".to_owned(),
            dir.join(format!("{name}.log")).display().to_string(),
        ),
        (NO_FILE_CACHE.to_owned(), "1".to_owned()),
    ]
}

/// The variables the runner gives every `nvs` process of `case`: [`recording`]'s, and
/// `NOVIS_NO_FILE_CACHE` unless the case wrote `--COMPILE_CACHE--`.
///
/// The cache is off because the runner deletes a case's data folder, and the cache with it, when
/// the case ends. A cold run that writes an artifact compiles the program a second time for the
/// file, and syncs it to the disk, and no later run reads it. Recording turns the cache off
/// whatever the case wrote, because a hit skips the code generator the record is about.
#[must_use]
pub fn case_env(case: &Case, opts: &Options) -> Vec<(String, String)> {
    let mut env = recording(case, opts);
    if !case.compile_cache && env.iter().all(|(name, _)| name != NO_FILE_CACHE) {
        env.push((NO_FILE_CACHE.to_owned(), "1".to_owned()));
    }
    env
}

/// The variable that turns `nvs`'s compile cache off, on presence.
const NO_FILE_CACHE: &str = "NOVIS_NO_FILE_CACHE";

/// What running one case came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Every expectation the case stated held.
    Pass,
    /// `--SKIPIF--` said not to run it, and why.
    Skip(String),
    /// One or more expectations did not hold; the lines are the report, in
    /// the order they should be printed.
    Fail(Vec<String>),
}

/// Runs `case` in `workdir`, which must already exist and be empty.
#[must_use]
pub fn run_case(case: &Case, opts: &Options, workdir: &Path) -> Outcome {
    // Auxiliary files go down before anything runs, including `--SKIPIF--`:
    // they are part of the tree the case is written against, not part of one
    // program's input.
    for aux in &case.aux {
        if let Err(error) = write_aux(workdir, &aux.path, &aux.body) {
            return Outcome::Fail(vec![format!("--FILE {}--: {error}", aux.path)]);
        }
    }
    if let Err(error) = write_extensions(workdir, &case.extensions) {
        return Outcome::Fail(vec![format!("--EXTENSION--: {error}")]);
    }
    match write_copies(workdir, &case.copies) {
        Ok(Some(missing)) => return Outcome::Skip(missing),
        Ok(None) => {}
        Err(error) => return Outcome::Fail(vec![format!("--COPY--: {error}")]),
    }

    let record = case_env(case, opts);
    if let Some(source) = &case.skipif {
        match run_nvs(
            opts,
            workdir,
            &Invocation {
                name: "skipif.nvs",
                source,
                sub: Subcommand::Run,
                // Scaffolding, not the thing under test: the request is the
                // case's, and what decides whether to run the case at all must
                // not be answering it.
                request: None,
                args: &[],
                env: &case.env,
                record: &record,
            },
        ) {
            Err(error) => return Outcome::Fail(vec![format!("--SKIPIF--: {error}")]),
            Ok(output) => {
                if let Some(outcome) = skipif_verdict(&output) {
                    return outcome;
                }
            }
        }
    }

    let outcome = judge(case, opts, workdir, &record);

    if let Some(source) = &case.clean {
        // `--CLEAN--`'s whole job is tidying up after the case; its own
        // output is not an expectation and a failure in it must not turn a
        // passing case red.
        let _ = run_nvs(
            opts,
            workdir,
            &Invocation {
                name: "clean.nvs",
                source,
                sub: Subcommand::Run,
                request: None,
                args: &[],
                env: &case.env,
                record: &record,
            },
        );
    }
    outcome
}

/// What a `--SKIPIF--` program's run says about its case, or `None` to run it.
///
/// A SKIPIF that exits non-zero fails the case with its stderr, whatever it
/// printed. One that does not compile prints nothing, so reading its stdout
/// alone would run a case whose author meant to guard it — green on a machine
/// where the guarded service is up, red everywhere else.
fn skipif_verdict(output: &Output) -> Option<Outcome> {
    if !output.status.success() {
        let failed = match output.status.code() {
            Some(code) => format!("--SKIPIF-- failed; it exited {code}"),
            None => "--SKIPIF-- failed".to_owned(),
        };
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Some(Outcome::Fail(vec![failed, indented("stderr", &stderr)]));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let reason = text.trim().strip_prefix("skip")?.trim();
    Some(Outcome::Skip(if reason.is_empty() {
        "--SKIPIF--".to_owned()
    } else {
        reason.to_owned()
    }))
}

fn judge(case: &Case, opts: &Options, workdir: &Path, record: &[(String, String)]) -> Outcome {
    // The child is a separate process, so a request reaches it as a file it is
    // pointed at — `crate::request` owns that format and why it is a file
    // rather than something in the environment.
    let request = match &case.request {
        None => None,
        Some(request) => {
            let at = workdir.join(crate::request::FILE_NAME);
            if let Err(error) = fs::write(at, crate::request::render(request)) {
                return Outcome::Fail(vec![format!("could not write the request: {error}")]);
            }
            Some(crate::request::FILE_NAME)
        }
    };
    let output = match run_nvs(
        opts,
        workdir,
        &Invocation {
            name: "case.nvs",
            source: &case.file,
            sub: case.run,
            request,
            args: &case.args,
            env: &case.env,
            record,
        },
    ) {
        Ok(output) => output,
        Err(error) => return Outcome::Fail(vec![format!("could not run the case: {error}")]),
    };
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    let mut report = Vec::new();

    // One rule for the exit status, so a case cannot pass by printing the
    // right thing on its way to an unexpected failure: a case that states an
    // error expectation must fail, and every other case must succeed.
    let ok = output.status.success();
    if ok == case.expects_failure() {
        let wanted = if case.expects_failure() {
            "expected the run to fail, and it succeeded"
        } else {
            "expected the run to succeed"
        };
        report.push(match output.status.code() {
            Some(code) if !ok => format!("{wanted}; it exited {code}"),
            _ => wanted.to_owned(),
        });
        if !ok && !stderr.trim().is_empty() {
            report.push(indented("stderr", &stderr));
        }
    }

    if let Some(expected) = &case.expect
        && !matches(expected, &stdout)
    {
        report.push("standard output does not match".to_owned());
        report.push(indented("expected", &shown(expected)));
        report.push(indented("actual", &stdout));
    }
    if let Some(expected) = &case.expect_error
        && !matches(expected, &stderr)
    {
        report.push("standard error does not match".to_owned());
        report.push(indented("expected", &shown(expected)));
        report.push(indented("actual", &stderr));
    }

    if report.is_empty()
        && let Some(worker) = &opts.shared
        && shares_a_worker(case)
    {
        let shared = worker
            .run(&workdir.join("case.nvs"))
            .map(|output| named_as_fresh(workdir, &output));
        report = shared_verdict(case, &stdout, shared);
    }

    if report.is_empty() {
        Outcome::Pass
    } else {
        Outcome::Fail(report)
    }
}

/// Whether `case` also runs on [`Options::shared`]: a plain `nvs run` of
/// `case.nvs`, with nothing else around it.
///
/// A worker is one process, with one working directory and one environment,
/// and the cases run in parallel. So a case that needs a request, arguments,
/// `--ENV--`, files beside it, a `--SKIPIF--` or a `--CLEAN--` runs fresh only.
/// So does a case that expects an error, because the worker returns standard
/// output alone, and a case whose program names one of [`TOP_LEVEL_ONLY`].
fn shares_a_worker(case: &Case) -> bool {
    case.run == Subcommand::Run
        && case.request.is_none()
        && case.args.is_empty()
        && case.env.is_empty()
        && case.aux.is_empty()
        && case.copies.is_empty()
        && case.extensions.is_empty()
        && case.skipif.is_none()
        && case.clean.is_none()
        && !case.expects_failure()
        && !TOP_LEVEL_ONLY
            .iter()
            .any(|member| case.file.contains(member))
}

/// What only `nvs run`'s own top level gives a program, and an isolate on a
/// worker does not: the unit under test that `Core\Test::request` answers
/// through, the `#[Command]` table and the program's name, the context a
/// command line sets, and the work that runs after the response. A served
/// request has none of these either, so a case that names one runs fresh only.
const TOP_LEVEL_ONLY: [&str; 4] = [
    "Test::request",
    "Command::",
    "Env::context",
    "runAfterResponse",
];

/// `output` with the program's absolute path written as `case.nvs`.
///
/// A fresh run names its program `case.nvs`, and the worker runs it by its
/// absolute path, so the program's own name in what it prints differs. Both
/// the path itself and its JSON spelling are rewritten. Every other path keeps
/// its directory, as it does in a fresh run.
fn named_as_fresh(workdir: &Path, output: &str) -> String {
    let path = workdir.join("case.nvs").display().to_string();
    output
        .replace(&path.replace('\\', "\\\\"), "case.nvs")
        .replace(&path, "case.nvs")
}

/// The report for a case's run on the shared worker, empty when it agrees
/// with the case: the run succeeded and its output matches `--EXPECT--`. A
/// mismatch shows the fresh run's output beside the shared one.
fn shared_verdict(case: &Case, fresh: &str, shared: Result<String, String>) -> Vec<String> {
    match shared {
        Err(error) => vec![
            "on the shared worker, the run failed".to_owned(),
            indented("error", &error),
        ],
        Ok(stdout) if case.expect.as_ref().is_none_or(|e| matches(e, &stdout)) => Vec::new(),
        Ok(stdout) => vec![
            "on the shared worker, standard output does not match the fresh run".to_owned(),
            indented("fresh", fresh),
            indented("shared", &stdout),
        ],
    }
}

/// Writes one auxiliary file, creating the directories its path names.
///
/// `relative` has already been checked by the parser to be a `/`-separated
/// relative path with no `.` or `..` segment, so joining it onto `workdir`
/// cannot reach outside it.
fn write_aux(workdir: &Path, relative: &str, body: &str) -> io::Result<()> {
    let target = relative
        .split('/')
        .fold(workdir.to_path_buf(), |path, segment| path.join(segment));
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(target, body)
}

/// Copies each `--COPY--` file into `workdir` under its own name, or returns
/// the skip reason naming the first source that is not there.
///
/// A missing source skips the case rather than failing it: the files worth
/// copying are the ones a checkout makes for itself, such as the certificate
/// a database container writes, and a machine without one has nothing to test.
/// Nothing is copied unless every source exists.
fn write_copies(workdir: &Path, copies: &[CopiedFile]) -> io::Result<Option<String>> {
    if let Some(missing) = copies.iter().find(|copy| !copy.source.is_file()) {
        return Ok(Some(format!(
            "--COPY-- needs `{}`, which is not there",
            missing.source.display()
        )));
    }
    for copy in copies {
        fs::copy(&copy.source, workdir.join(&copy.name))?;
    }
    Ok(None)
}

/// Copies each fixture into `workdir` and appends its pinned `[[extension]]`
/// entry to the `nvs.toml` there, creating the file when the case wrote none.
///
/// The entries go after whatever the case's own `nvs.toml` holds, so a case
/// that writes its configuration and loads a fixture gets both, and an array
/// of tables at the end of a file is valid wherever the file's last table was.
fn write_extensions(workdir: &Path, fixtures: &[ExtensionFixture]) -> io::Result<()> {
    if fixtures.is_empty() {
        return Ok(());
    }
    let config = workdir.join("nvs.toml");
    let mut text = match fs::read_to_string(&config) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };
    for fixture in fixtures {
        fs::copy(&fixture.source, workdir.join(fixture.file_name()))?;
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&format!(
            "\n[[extension]]\npath = \"{}\"\nsha256 = \"{}\"\n",
            fixture.file_name(),
            fixture.sha256
        ));
    }
    fs::write(config, text)
}

/// The data folder a case's `nvs` runs with: `<workdir>.nvsdata`, beside the working directory
/// rather than in it, so the temporary root and the compile cache stay outside every path a case's
/// `[capabilities.fs]` grants with `"."`. One per case, so no case reads the `nvs.toml`, compile
/// cache or temporary files another case left; the runner deletes it with the working directory.
#[must_use]
pub fn data_folder(workdir: &Path) -> PathBuf {
    let mut name = workdir.as_os_str().to_owned();
    name.push(".nvsdata");
    PathBuf::from(name)
}

/// Writes `source` into `workdir` as `name` and runs `nvs <sub>` on it.
///
/// `sub` is [`Subcommand::args`]'s own list, so the two things that decide it
/// — a case's `--RUN--` section and the scaffolding's fixed `run` — cannot
/// spell a command line this binary does not have. `name` is written either
/// way; whether it is also *named* on that command line is
/// [`Subcommand::takes_file`]'s, since `nvs config dump` reads the working
/// directory rather than a file on argv.
///
/// [`Invocation::request`] names a file already written into `workdir`, and
/// only the case's own program is ever given one — [`crate::case::parse`] is
/// what makes sure the subcommand asked for can take it.
struct Invocation<'a> {
    /// What the source is written into the working directory as, and what is
    /// named on the command line where the subcommand takes a file.
    name: &'a str,
    /// The program itself.
    source: &'a str,
    /// Which `nvs` subcommand it goes through.
    sub: Subcommand,
    /// The request file already written beside it, for the one subcommand that
    /// reads one.
    request: Option<&'a str>,
    /// The program's own arguments, which go past the file.
    args: &'a [String],
    /// `--ENV--`, added to the environment the runner already has.
    env: &'a [(String, String)],
    /// [`case_env`]'s variables, which only the `nvs` half gets.
    record: &'a [(String, String)],
}

fn run_nvs(opts: &Options, workdir: &Path, run: &Invocation<'_>) -> io::Result<Output> {
    fs::write(workdir.join(run.name), run.source)?;
    // [`data_folder`], ahead of the subcommand, where a global option is always the binary's own.
    let data = data_folder(workdir);
    let mut args: Vec<&OsStr> = vec!["--data".as_ref(), data.as_os_str()];
    for arg in run.sub.args() {
        args.push(arg.as_ref());
    }
    // Ahead of the file, because everything past the file is the program's
    // own: a `--request` written the other side of it would be handed to the
    // program as one of its arguments instead of read by `nvs run`.
    if let Some(file) = run.request {
        args.push("--request".as_ref());
        args.push(file.as_ref());
    }
    if run.sub.takes_file() {
        args.push(run.name.as_ref());
    }
    // Past the file, so `nvs run` reads none of them as its own — the same
    // boundary `nvs run`'s trailing arguments have on a real command line, and
    // the reason a case's arguments can name a `--dryRun` of their own.
    args.extend(run.args.iter().map(|arg| arg.as_ref() as &OsStr));
    spawn(
        &opts.nvs,
        &args,
        workdir,
        &[&opts.nvs_env, run.env, run.record],
        opts.timeout,
    )
}

/// Runs `program` in `workdir` and collects its output, for at most `timeout`.
///
/// Like [`Command::output`] but with a deadline, which `std` has no version of.
/// `env` is each list of variables to add, in order, so a later list wins.
fn spawn(
    program: &Path,
    args: &[&OsStr],
    workdir: &Path,
    env: &[&[(String, String)]],
    timeout: Duration,
) -> io::Result<Output> {
    let mut child = Command::new(program)
        .args(args)
        .current_dir(workdir)
        // `--ENV--`, added to the environment this process already has rather
        // than replacing it — [`nvs_test::case::Case::env`] owns why, and the
        // `NO_COLOR` below is set after it on purpose: a case that wanted
        // coloured output would be pinning escape codes, which no case is
        // about.
        .envs(
            env.iter()
                .flat_map(|list| list.iter())
                .map(|(name, value)| (name, value)),
        )
        // A diagnostic decides on colour by asking whether stderr is a
        // terminal, which a captured pipe is not — but a CI runner that sets
        // `CLICOLOR_FORCE` would still colour it, and escape codes in an
        // expectation are not what any of these cases are about.
        .env("NO_COLOR", "1")
        // What `output` would set for us, and it has to be said here because
        // the wait below is this function's own: a child inheriting this
        // process's standard input could block on a read nobody will answer,
        // and the two pipes are what the readers in `wait_within` drain.
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    wait_within(&mut child, timeout, program)
}

/// Waits for `child` for at most `limit`, killing it if it runs over.
///
/// [`Command::output`] with a deadline, which is what `std` has no version of.
/// A thread per pipe, because a child that filled the pipe buffer would block
/// on the write and never reach the exit this is waiting for; the deadline then
/// belongs to the *reads* rather than to the child, which is what keeps this
/// off a clock. The alternative — a `try_wait` loop with a sleep in it — puts
/// the whole suite on the host's timer granularity, since `thread::sleep` on
/// Windows rounds up to the system timer's resolution and a poll asking for a
/// hundred microseconds can get fifteen milliseconds. Nothing here sleeps, so
/// the deadline costs the conformance tree nothing measurable.
///
/// End of file on both pipes means the process has let go of them, which for
/// the `nvs` process this runs means it is on its way
/// out, so the `wait` after them returns at once. A child that closed its own
/// output and then kept running would be waited on past the deadline, and that
/// is [`Command::output`]'s behaviour too; what this rules out is the case that
/// actually happens, a program wedged with its pipes still open.
///
/// When the deadline passes, the child is killed and reaped, and the readers
/// get [`KILLED_GRACE`] to see their pipes close. Usually they do: the pipes
/// close with the process. They stay open when a process the child started
/// inherited them and outlives it — on Windows every handle the child could
/// pass on is inherited — so a reader still blocked after the grace is left
/// running rather than joined, and this returns anyway. The readers are plain
/// threads that own their pipes for exactly that reason. A reader left behind
/// keeps its stack and the bytes it has read until the last writer closes the
/// pipe, then ends on its own; if that never happens before this process
/// exits, the exit reclaims both. So the wait is bounded by `limit` plus
/// [`KILLED_GRACE`] whatever the child left behind.
///
/// A killed child's error shows the last [`KILLED_TAIL`] bytes of each pipe,
/// from the buffers the readers fill as they read, a blocked reader's
/// included. So a hang names where the child was when it stopped.
///
/// # Errors
///
/// [`io::ErrorKind::TimedOut`] when the deadline passed, naming the program, so
/// a wedged case reports as one failure with a reason on it rather than as a
/// suite that never finished. Otherwise as [`Child::wait`].
fn wait_within(child: &mut Child, limit: Duration, program: &Path) -> io::Result<Output> {
    let out = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("the child's standard output was not a pipe"))?;
    let err = child
        .stderr
        .take()
        .ok_or_else(|| io::Error::other("the child's standard error was not a pipe"))?;
    let deadline = Instant::now() + limit;

    // Each reader reports through the channel as well as through its join
    // handle: the handle is how the bytes come back, and the channel is the
    // only one of the two that can be waited on with a deadline.
    let (report, reported) = crossbeam_channel::unbounded::<()>();
    let (reading_out, stdout) = drain(out, report.clone());
    let (reading_err, stderr) = drain(err, report);

    if !closed_by(&reported, deadline) {
        let _ = child.kill();
        // Reaped so the killed process does not linger as a zombie; its exit
        // status says nothing the error below does not.
        let _ = child.wait();
        // Whether the readers finish within the grace or not, the case has
        // already failed: a finished reader's handle drops with its thread
        // already ended, and a blocked one's drops with the thread left
        // running, as the doc above says. What each one read before then is
        // in its buffer either way, and the error shows its end.
        let _ = closed_by(&reported, Instant::now() + KILLED_GRACE);
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            format!(
                "`{}` did not finish within {}s and was killed\n{}\n{}",
                program.display(),
                limit.as_secs(),
                indented("stdout before the kill", &tail(&stdout)),
                indented("stderr before the kill", &tail(&stderr)),
            ),
        ));
    }

    let panicked = |_| io::Error::other("the thread reading the child's output panicked");
    reading_out.join().map_err(panicked)??;
    reading_err.join().map_err(panicked)??;
    let status = child.wait()?;
    Ok(Output {
        status,
        stdout: taken(&stdout),
        stderr: taken(&stderr),
    })
}

/// How long [`wait_within`] waits for the readers once it has killed a child
/// that overran. Long enough for a killed process's pipes to close on a loaded
/// host, short enough that a case whose pipes some other process still holds
/// fails in seconds.
const KILLED_GRACE: Duration = Duration::from_secs(2);

/// How many bytes from the end of each pipe a killed child's error shows. A
/// hang's last output is at the end.
const KILLED_TAIL: usize = 4096;

/// The bytes a reader of [`drain`] has read so far. It is shared with the
/// caller, so a reader still blocked after a kill is read without a join.
type Captured = Arc<parking_lot::Mutex<Vec<u8>>>;

/// Reads `pipe` to its end on a thread of its own, appending each chunk to the
/// returned buffer, and drops `report` when the read ends, so the receiver sees
/// every reader finish.
///
/// A plain thread rather than a scoped one, and owning the pipe, because
/// [`wait_within`] may return while the read is still blocked.
///
/// **What it costs:** one uncontended lock per chunk of up to 8 KiB, on the
/// case runner's own thread. The bytes are the ones [`Command::output`] keeps.
fn drain(
    mut pipe: impl Read + Send + 'static,
    report: Sender<()>,
) -> (thread::JoinHandle<io::Result<()>>, Captured) {
    let captured = Captured::default();
    let filled = Arc::clone(&captured);
    let reading = thread::spawn(move || {
        let mut chunk = [0_u8; 8192];
        let read = loop {
            match pipe.read(&mut chunk) {
                Ok(0) => break Ok(()),
                Ok(n) => filled.lock().extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => break Err(e),
            }
        };
        drop(report);
        read
    });
    (reading, captured)
}

/// Every byte `captured` has, taken out of it once its reader has ended.
fn taken(captured: &Captured) -> Vec<u8> {
    std::mem::take(&mut *captured.lock())
}

/// The last [`KILLED_TAIL`] bytes `captured` has so far, as text.
fn tail(captured: &Captured) -> String {
    let bytes = captured.lock();
    let from = bytes.len().saturating_sub(KILLED_TAIL);
    String::from_utf8_lossy(&bytes[from..]).into_owned()
}

/// Whether every sender of `reported` was dropped before `by`.
///
/// `RecvTimeoutError` either way — a timeout, or a disconnect once the last
/// sender goes — so what separates them is which came first.
fn closed_by(reported: &Receiver<()>, by: Instant) -> bool {
    loop {
        match reported.recv_timeout(by.saturating_duration_since(Instant::now())) {
            Err(RecvTimeoutError::Disconnected) => return true,
            Err(RecvTimeoutError::Timeout) => return false,
            Ok(()) => {}
        }
    }
}

/// One report block: a label, then the text indented under it.
fn indented(label: &str, text: &str) -> String {
    let text = normalize(text);
    if text.is_empty() {
        return format!("  {label}: <empty>");
    }
    let mut out = format!("  {label}:\n");
    for line in text.lines() {
        out.push_str("    ");
        out.push_str(line);
        out.push('\n');
    }
    out.pop();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ledger() -> ExtensionFixture {
        let case = nvs_repo::path("tests/conformance/reject/a.nvst");
        let parsed = crate::case::parse(
            &case,
            "--TEST--\nt\n--EXTENSION--\nledger\n--FILE--\n<?nvs\n--EXPECT--\n",
        )
        .expect("a case naming the ledger parses");
        parsed.extensions[0].clone()
    }

    #[test]
    fn an_extension_section_copies_its_fixture_and_writes_its_pinned_entry() {
        let root = nvs_repo::scratch("test-extension-new");
        let ledger = ledger();

        write_extensions(&root, std::slice::from_ref(&ledger)).expect("it writes");
        assert_eq!(
            fs::read(root.join("ledger.nvsx")).expect("the fixture is copied"),
            fs::read(&ledger.source).expect("the fixture reads")
        );
        assert_eq!(ledger.sha256.len(), 64, "{}", ledger.sha256);
        assert_eq!(
            fs::read_to_string(root.join("nvs.toml")).expect("the file is created"),
            format!(
                "\n[[extension]]\npath = \"ledger.nvsx\"\nsha256 = \"{}\"\n",
                ledger.sha256
            )
        );
    }

    #[test]
    fn a_copy_section_copies_every_file_or_skips_naming_the_missing_one() {
        let source = nvs_repo::scratch("test-copy-source");
        write_aux(&source, "ca.crt", "a certificate").expect("it writes");
        let present = CopiedFile {
            source: source.join("ca.crt"),
            name: "ca.crt".to_owned(),
        };
        let absent = CopiedFile {
            source: source.join("absent.crt"),
            name: "absent.crt".to_owned(),
        };

        let root = nvs_repo::scratch("test-copy-new");
        assert_eq!(
            write_copies(&root, std::slice::from_ref(&present)).expect("it copies"),
            None
        );
        assert_eq!(
            fs::read_to_string(root.join("ca.crt")).expect("it is copied"),
            "a certificate"
        );

        let skipped = nvs_repo::scratch("test-copy-skip");
        let reason = write_copies(&skipped, &[present, absent])
            .expect("a missing source is not an error")
            .expect("it skips");
        assert!(reason.contains("absent.crt"), "{reason}");
        assert!(
            !skipped.join("ca.crt").exists(),
            "nothing is copied when a source is missing"
        );
    }

    #[test]
    fn an_extension_section_adds_its_entry_to_the_nvs_toml_the_case_wrote() {
        let root = nvs_repo::scratch("test-extension-add");
        let ledger = ledger();
        write_aux(&root, "nvs.toml", "[opcache]\nenabled = false").expect("it writes");

        write_extensions(&root, std::slice::from_ref(&ledger)).expect("it writes");
        assert_eq!(
            fs::read_to_string(root.join("nvs.toml")).expect("it reads"),
            format!(
                "[opcache]\nenabled = false\n\n[[extension]]\npath = \"ledger.nvsx\"\nsha256 = \"{}\"\n",
                ledger.sha256
            )
        );
    }

    #[test]
    fn an_auxiliary_file_lands_under_the_directories_its_path_names() {
        let root = nvs_repo::scratch("test-aux");

        write_aux(&root, "src/App/Greeter.nvs", "<?nvs\n").expect("it writes");
        let written = fs::read_to_string(root.join("src").join("App").join("Greeter.nvs"))
            .expect("it is where the path said");
        assert_eq!(written, "<?nvs\n");
    }

    #[test]
    fn a_record_name_keeps_the_path_readable_and_two_paths_apart() {
        assert_eq!(
            record_name("tests/conformance/a b.nvst"),
            "tests~conformance~a@20b.nvst"
        );
        assert_eq!(
            record_name(r"tests\conformance\a b.nvst"),
            "tests~conformance~a@20b.nvst",
            "either slash names the same case"
        );
        assert_eq!(record_name("50%.nvst"), "50@25.nvst");
        assert_ne!(record_name("a~b.nvst"), record_name("a/b.nvst"));
        assert_eq!(record_name("D:/x.nvst"), "D@3a~x.nvst");
    }

    #[test]
    fn a_long_record_name_is_cut_and_ends_in_the_hash_of_the_whole() {
        let long = "tests/conformance/reject/a-binding-refuses-a-second-declaration-an-undeclared-assignment-a-changed-type.nvst";
        // `tools/nv/test/proof-record.test.ts` pins the same name for the same path.
        assert_eq!(
            record_name(long),
            "tests~conformance~reject~a-binding-refuses-a-second-declaration-@43cc62f86b7c4528"
        );
        assert_eq!(
            record_name(&"x".repeat(RECORD_NAME_MAX)).len(),
            RECORD_NAME_MAX
        );
        assert_ne!(
            record_name(&format!("{long}a")),
            record_name(&format!("{long}b"))
        );
    }

    #[test]
    fn a_recorded_case_names_its_profile_its_log_and_a_cold_compile() {
        let case = crate::case::parse(
            Path::new("tests/conformance/math.nvst"),
            "--TEST--\nmath\n--FILE--\n<?nvs\necho 1;\n--EXPECT--\n1\n",
        )
        .expect("the case parses");
        let scratch = nvs_repo::scratch("test-records");
        let mut opts =
            Options::from_current_exe(scratch.join("cases")).expect("this binary has a path");
        assert!(
            recording(&case, &opts).is_empty(),
            "nothing is recorded unless asked"
        );

        let dir = scratch.join("records");
        opts.record = Some(dir.clone());
        let vars = recording(&case, &opts);
        let value = |name: &str| {
            vars.iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| v.clone())
                .unwrap_or_else(|| panic!("{name} is set: {vars:?}"))
        };
        let stem = "tests~conformance~math.nvst";
        assert_eq!(
            value("LLVM_PROFILE_FILE"),
            dir.join(format!("{stem}-%p.profraw")).display().to_string()
        );
        assert_eq!(
            value("NVS_FOOTPRINT_LOG"),
            dir.join(format!("{stem}.log")).display().to_string()
        );
        assert_eq!(value("NOVIS_NO_FILE_CACHE"), "1");
    }

    /// Every `nvs` process of a case runs with the compile cache off, so a case writes no artifact
    /// into the data folder the runner deletes. That the variable turns the cache off is
    /// `nvs-cli`'s `placed_unless` test; this is the half that every case's process gets it.
    #[test]
    fn a_case_run_writes_no_compile_artifact() {
        let scratch = nvs_repo::scratch("test-no-cache");
        let mut opts =
            Options::from_current_exe(scratch.join("cases")).expect("this binary has a path");
        let plain = parsed("--TEST--\nplain\n--FILE--\n<?nvs\necho 1;\n--EXPECT--\n1\n");
        let cached = parsed(
            "--TEST--\ncached\n--COMPILE_CACHE--\non\n--FILE--\n<?nvs\necho 1;\n--EXPECT--\n1\n",
        );
        let off = |vars: &[(String, String)]| {
            vars.iter()
                .filter(|(name, value)| name == NO_FILE_CACHE && value == "1")
                .count()
        };
        assert_eq!(off(&case_env(&plain, &opts)), 1, "a plain case runs cold");
        assert_eq!(
            off(&case_env(&cached, &opts)),
            0,
            "`--COMPILE_CACHE--` turns the cache back on"
        );
        opts.record = Some(scratch.join("records"));
        assert_eq!(off(&case_env(&plain, &opts)), 1, "set once, not twice");
        assert_eq!(
            off(&case_env(&cached, &opts)),
            1,
            "a recorded run compiles whole whatever the case wrote"
        );
        let refused = crate::case::parse(
            Path::new("t.nvst"),
            "--TEST--\nt\n--COMPILE_CACHE--\nyes\n--FILE--\n<?nvs\n--EXPECT--\n\n",
        )
        .expect_err("a word other than `on` is refused");
        assert!(refused.message.contains("COMPILE_CACHE"), "{refused}");
    }

    /// A finished process's output, with `code` as its exit status.
    fn exited(code: i32, stdout: &str, stderr: &str) -> Output {
        #[cfg(unix)]
        let status = std::os::unix::process::ExitStatusExt::from_raw(code << 8);
        #[cfg(windows)]
        let status = std::os::windows::process::ExitStatusExt::from_raw(code.cast_unsigned());
        Output {
            status,
            stdout: stdout.as_bytes().to_vec(),
            stderr: stderr.as_bytes().to_vec(),
        }
    }

    #[test]
    fn skipif_that_exits_nonzero_fails_the_case() {
        let verdict = skipif_verdict(&exited(1, "", "error[E0605]: not granted\n"));
        assert_eq!(
            verdict,
            Some(Outcome::Fail(vec![
                "--SKIPIF-- failed; it exited 1".to_owned(),
                "  stderr:\n    error[E0605]: not granted".to_owned(),
            ]))
        );
        assert!(
            matches!(
                skipif_verdict(&exited(1, "skip no store\n", "")),
                Some(Outcome::Fail(_))
            ),
            "a SKIPIF that failed is not believed when it says skip"
        );
        assert_eq!(
            skipif_verdict(&exited(0, "skip no store\n", "")),
            Some(Outcome::Skip("no store".to_owned()))
        );
        assert_eq!(skipif_verdict(&exited(0, "", "")), None);
    }

    fn parsed(text: &str) -> Case {
        let path = nvs_repo::path("tests/conformance/shared/a.nvst");
        crate::case::parse(&path, text).expect("the case parses")
    }

    #[test]
    fn only_a_plain_run_with_nothing_around_it_shares_a_worker() {
        let plain = "--TEST--\nt\n--FILE--\n<?nvs\necho 1;\n--EXPECT--\n1\n";
        assert!(shares_a_worker(&parsed(plain)));
        for (what, text) in [
            (
                "an environment",
                "--TEST--\nt\n--ENV--\nA=1\n--FILE--\n<?nvs\n--EXPECT--\n",
            ),
            (
                "a file beside it",
                "--TEST--\nt\n--FILE nvs.toml--\n[app]\n--FILE--\n<?nvs\n--EXPECT--\n",
            ),
            (
                "a skip check",
                "--TEST--\nt\n--SKIPIF--\n<?nvs\n--FILE--\n<?nvs\n--EXPECT--\n",
            ),
            (
                "an error",
                "--TEST--\nt\n--FILE--\n<?nvs\n--EXPECTF-ERROR--\n%A\n",
            ),
            (
                "another subcommand",
                "--TEST--\nt\n--RUN--\ntest\n--FILE--\n<?nvs\n--EXPECT--\n",
            ),
            (
                "an in-process request",
                "--TEST--\nt\n--FILE--\n<?nvs\nCore\\Test::request('GET', '/');\n--EXPECT--\n",
            ),
        ] {
            assert!(!shares_a_worker(&parsed(text)), "a case with {what}");
        }
    }

    #[test]
    fn the_programs_own_absolute_path_reads_as_case_nvs_and_no_other_path_changes() {
        let workdir = Path::new("/tmp/run/7");
        let own = workdir.join("case.nvs").display().to_string();
        let other = workdir.join("report.txt").display().to_string();
        let json = own.replace('\\', "\\\\");
        assert_eq!(
            named_as_fresh(workdir, &format!("{own}:3 {json} {other}")),
            format!("case.nvs:3 case.nvs {other}")
        );
    }

    #[test]
    fn a_shared_run_that_differs_from_the_fresh_one_shows_both() {
        let case = parsed("--TEST--\nt\n--FILE--\n<?nvs\n--EXPECT--\n1\n");
        assert!(shared_verdict(&case, "1\n", Ok("1\n".to_owned())).is_empty());
        assert_eq!(
            shared_verdict(&case, "1\n", Ok("2\n".to_owned())),
            [
                "on the shared worker, standard output does not match the fresh run",
                "  fresh:\n    1",
                "  shared:\n    2",
            ]
        );
        assert_eq!(
            shared_verdict(&case, "1\n", Err("it threw".to_owned())),
            [
                "on the shared worker, the run failed",
                "  error:\n    it threw"
            ]
        );
    }

    #[test]
    fn an_empty_block_says_so_rather_than_showing_nothing() {
        assert_eq!(indented("actual", "\n\n"), "  actual: <empty>");
    }

    #[test]
    fn a_block_indents_every_line_under_its_label() {
        assert_eq!(indented("actual", "a\nb\n"), "  actual:\n    a\n    b");
    }

    #[test]
    fn a_killed_childs_output_is_shown_by_its_last_bytes() {
        let captured = Captured::default();
        captured.lock().extend_from_slice(b"short");
        assert_eq!(tail(&captured), "short");
        let mut long = vec![b'a'; KILLED_TAIL];
        long.extend_from_slice(b"the end");
        *captured.lock() = long;
        let shown = tail(&captured);
        assert_eq!(shown.len(), KILLED_TAIL);
        assert!(shown.ends_with("the end"), "the tail lost the end: {shown}");
        assert_eq!(taken(&captured).len(), KILLED_TAIL + "the end".len());
        assert!(
            captured.lock().is_empty(),
            "taking the bytes left them in place"
        );
    }

    /// Neither a check nor a case: the process the test below spawns, so that
    /// it has something which really does hang. `#[ignore]` keeps it out of an
    /// ordinary run — nothing in `.github/workflows/ci.yml` or `tools/` passes
    /// `--ignored` — and the test asks for it by its exact path.
    ///
    /// A minute rather than forever, so that a hand-typed `--ignored` costs a
    /// minute instead of a wedged terminal. The wait under test is 200ms.
    #[test]
    #[ignore = "spawned by name by the case below; it exists in order to be killed"]
    fn a_process_that_never_finishes_on_purpose() {
        thread::sleep(Duration::from_secs(60));
    }

    #[test]
    fn a_case_whose_process_never_finishes_is_killed_and_reported() {
        let exe = std::env::current_exe().expect("this test binary has a path");
        let cwd = nvs_repo::scratch("test-killed");
        let began = Instant::now();
        let error = spawn(
            &exe,
            &[
                "--ignored".as_ref(),
                "--exact".as_ref(),
                "run::tests::a_process_that_never_finishes_on_purpose".as_ref(),
            ],
            &cwd,
            &[],
            Duration::from_millis(200),
        )
        .expect_err("a process that never exits was waited on all the way to its end");

        assert_eq!(
            error.kind(),
            io::ErrorKind::TimedOut,
            "the wait ended for the wrong reason: {error}"
        );
        // What the child printed before the kill depends on how fast it
        // started, so only the two blocks are checked, never their text.
        let shown = error.to_string();
        assert!(
            shown.contains("  stdout before the kill")
                && shown.contains("  stderr before the kill"),
            "the error does not show the killed child's output: {shown}"
        );
        // Generous by two orders of magnitude over the deadline: what would
        // fail here is the wait never ending after the kill.
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "the deadline passed but the wait did not end: {:?}",
            began.elapsed()
        );
    }

    /// How long the grandchild below keeps the pipes open. Past the wait the
    /// test below allows itself, so a wait that joined the readers fails it.
    const GRANDCHILD_LIVES: Duration = Duration::from_secs(10);

    /// Spawned by the process below, inheriting its standard output and error,
    /// which are the runner's pipes. Short-lived, so the process it leaves
    /// behind after the test is gone soon after.
    #[test]
    #[ignore = "spawned by name by the process below; it exists to hold its pipes open"]
    fn a_grandchild_that_outlives_its_parent() {
        thread::sleep(GRANDCHILD_LIVES);
    }

    /// The child of the test below: it starts the grandchild above, which
    /// inherits the pipes, and waits for it, then for a minute more. It is
    /// killed long before either ends.
    #[test]
    #[ignore = "spawned by name by the case below; it exists in order to be killed"]
    fn a_process_that_leaves_a_grandchild_holding_its_pipes() {
        let exe = std::env::current_exe().expect("this test binary has a path");
        let mut grandchild = nvs_repo::spawn(exe, &[])
            .args([
                "--ignored",
                "--exact",
                "run::tests::a_grandchild_that_outlives_its_parent",
            ])
            .spawn()
            .expect("the grandchild starts");
        let _ = grandchild.wait();
        thread::sleep(Duration::from_secs(60));
    }

    #[test]
    fn a_killed_case_returns_while_a_grandchild_still_holds_its_pipes() {
        let exe = std::env::current_exe().expect("this test binary has a path");
        let cwd = nvs_repo::scratch("test-killed-grandchild");
        let began = Instant::now();
        let error = spawn(
            &exe,
            &[
                "--ignored".as_ref(),
                "--exact".as_ref(),
                "run::tests::a_process_that_leaves_a_grandchild_holding_its_pipes".as_ref(),
            ],
            &cwd,
            &[],
            Duration::from_secs(1),
        )
        .expect_err("a process that never exits was waited on all the way to its end");

        assert_eq!(
            error.kind(),
            io::ErrorKind::TimedOut,
            "the wait ended for the wrong reason: {error}"
        );
        // The deadline plus the grace is three seconds. A wait that joined the
        // readers would last until the grandchild exits, at ten.
        assert!(
            began.elapsed() < GRANDCHILD_LIVES - Duration::from_secs(2),
            "the wait lasted as long as the grandchild held the pipes: {:?}",
            began.elapsed()
        );
    }
}
