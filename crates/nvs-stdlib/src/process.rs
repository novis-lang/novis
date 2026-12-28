//! `Core\Process` — `rule:core-classes/process-is-argv-only`'s
//! one way to run another program, over
//! [`nvs_runtime::capability::exec`](nvs_runtime::capability::exec)'s door.
//!
//! # Decision: there is no shell-string form, so there is nothing here to escape
//!
//! `rule:core-classes/process-is-argv-only` is the whole of it, and the shape of this module is what enforces
//! it: `run` takes a `string $path` and an `array<string> $argv`, and no member
//! of this class takes a command line. PHP's `exec`, `system`, `shell_exec`,
//! `passthru` and the backtick operator are all *one* member here, because the
//! four of them differ only in what they do with output — and none of that
//! difference is worth a second parser between the program and the child. The
//! target kinds that would re-introduce one anyway (`.bat`, `.cmd`, `.ps1`) are
//! refused by the door, on every platform, for the reason
//! [`nvs_runtime::capability::exec`] states.
//!
//! # Decision: the result is a `Core`-owned instance, not a shape
//!
//! `rule:core-classes/process-run` writes `$result->exitCode()` and `$result->stderr()`, and this
//! module answers with exactly that: [`RESULT`] is an ordinary
//! [`crate::instance`] class with three zero-argument members over three slots.
//! A shape — `{exitCode, stdout, stderr}`, read as properties — was the
//! alternative, and it loses twice. Its field names land in the *interned type*
//! of every call site, so adding a fourth field later is a change to a type
//! programs have written down; and a shape has no room for a member that
//! computes, which is where that rule's later signatures (a `$result->ok()`, a
//! decoded `text()`) would have to go. `Core\Regex\Match` is the precedent, for
//! the same reasons stated there.
//!
//! **Captured output is `bytes`, never `string`** — `rule:core-classes/process-run`, over
//! `rule:types/bytes`'s UTF-8 guarantee,
//! which cannot be assumed of an arbitrary child's output. A caller who knows
//! the output is text writes `as string`, which is the checked conversion that
//! throws rather than the silent replacement-character mangling PHP gives.
//!
//! # Decision: the wait happens off the core, and nothing else about it moved
//!
//! `rule:core-classes/process-run`. A child process has no readiness a reactor can poll — no
//! descriptor of ours becomes ready when it exits — so waiting for one is
//! `rule:http-server/a-core-is-never-blocked-on-a-syscall`'s
//! other case, and [`nvs_host::blocking::run`] is the only spelling of it in
//! this tree. [`wait_off_core`] is that call and the whole of it: the core is
//! handed back while the child runs, the task resumes on a remote wake once
//! the pool thread has the output, and a neighbouring request served by the
//! same worker runs in between.
//!
//! Nothing else about the member changed when the wait moved — its signature,
//! its door and its result are what `rule:core-classes/process-run` already specified, and what a caller
//! can observe is unchanged. Off a core, which is every CLI program, the
//! Rust closure is simply called on this thread, so the cheap case stays free.
//!
//! # Decision: `[limits] max_output` bounds the capture, read once per call
//!
//! `rule:core-classes/process-run` reuses the directive an operator already
//! writes rather than adding a cap of this member's own, and
//! [`nvs_runtime::Ctx::intake_limit`] is that reading: the same number the
//! response ceiling is, in bytes-per-call rather than bytes-per-request. Both
//! pipes are drained through it, so neither stream is ever held unbounded, and a
//! child that keeps writing past it is killed as soon as either reader fills
//! its allowance — [`drain`] owns the mechanism and what its two reader threads
//! cost. The ceiling is
//! the *pair*: each stream stops one byte past it, and what
//! [`nvs_runtime::Ctx::intake_breach`] is asked is the two lengths added, so a
//! child that splits its output evenly between them is refused as well.
//!
//! A request with no `max_output` is held to its memory limit instead
//! ([`nvs_runtime::Ctx::intake_limit`]). The reader threads run under no memory
//! ceiling of their own, so they share the request's headroom, read before the
//! wait starts ([`Capture`]). A growth past it stops the child, and the request
//! ends with its memory `FATAL`.
//!
//! The refusal is a **throw**, not `rule:errors/on-limit`'s `FATAL`: nothing has
//! reached the response, so the request has exceeded nothing and a caller who
//! ran a chattier child than it meant to can catch this and run it differently.
//! `Core\IO::read` refuses out of the same pair of methods, so the two members
//! answer a file and a child the same way.
//!
//! **What it spends:** the child's whole stdout and stderr, once each, as one
//! `bytes` value per stream held for as long as the program holds the result —
//! now bounded rather than trusted — plus one object allocation of three slots,
//! charged to the request that asked, and two OS threads for as long as the
//! child's pipes are open, which [`drain`] explains.
//!
//! # Decision: a test answers `run` and `spawn` from a table, and nothing starts
//!
//! `rule:testing/an-outbound-call-is-answered-from-a-table`. Once a test has
//! called `Core\Test::answerProcess`, `run` and `spawn` read the context's
//! [`nvs_runtime::AnswerTable`] before the door starts anything
//! ([`answered`]). The grant, the refused shell targets,
//! the folder and the environment are judged first by
//! [`nvs_runtime::capability::exec_judged`], so a test reaches no program its
//! code could not start. A bare name is not looked up on `PATH`, so an answered
//! command need not be installed on the runner. A path with no row throws, so a
//! test never starts a real child by accident.
//!
//! An answered `spawn` files a [`nvs_runtime::HeldChild::from_answer`]: no
//! process and no pipes, the row's two outputs and its exit code. Each
//! [`HANDLE`] member reads that before it reaches a pipe. The reads take the
//! row's output in [`CHUNK`]-sized pieces, `writeStdin` discards its bytes, and
//! `wait` returns the exit code and what no read took. An answered child has no
//! deadline and opens no trace event, since nothing runs.
//!
//! **What it spends:** one check of an empty vector per `run` and `spawn` call
//! outside a test, and one check of an empty option per `Handle` member call.
//!
//! # Decision: a `spawn` files a trace event and a `run` does not
//!
//! A child process is a unit of work in the request's causal graph, which is
//! what `rule:observability/four-kinds-become-a-span` admits a span for, so
//! [`nvs_core_process_spawn`] opens `rule:observability/spawn-is-its-own-event`
//! 's event where the child starts and [`nvs_core_process_handle_wait`] closes
//! it where the child is joined. `run` opens none: it starts and joins inside
//! one call the call probe already brackets, and a second event over that same
//! interval is one interval every consumer would then count twice.
//!
//! The event carries the form and the two timestamps, and never the path or an
//! argument — a trace is a `secret` sink
//! (`rule:observability/trace-events-carry-a-kind`), and a target is the
//! request's business rather than the exporter's. A handle the program never
//! waits on leaves the event unjoined, which is exactly what a child killed
//! with its task is.
//!
//! **What it spends:** one trace event per `spawn` while `TRACE` or `PROFILE`
//! is on, charged to the request and released with it, and one `Option` per
//! held child; a flag test and a predicted-not-taken branch when both bits are
//! off.

use crossbeam_channel::{RecvTimeoutError, Sender};
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, ChildStderr, ChildStdout, ExitStatus, Output};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use nvs_runtime::capability::Launch;
use nvs_runtime::{Ctx, Fault, HeldChild, NvsStr, OwnedValue, Tag, ThrownClass, Value};

use crate::registry::{
    ClassDoc, Const, CoreClass, CoreMethod, CoreOption, CoreTy, ErrorDoc, MethodDoc, ParamDoc,
    Qual, TextOrigin,
};

/// This class's fully-qualified name, in one place so the registry row, the
/// [`crate::registry::CAPABILITIES`] row and every consumer that matches on it
/// cannot drift apart.
pub(crate) const NAME: &str = "Core\\Process";

/// The spelling both of `run`'s refusals name, and the one the door prints.
const RUN_MEMBER: &str = "Core\\Process::run";

/// [`RUN_MEMBER`]'s twin for the member that does not wait.
const SPAWN_MEMBER: &str = "Core\\Process::spawn";

/// How much one [`nvs_core_process_handle_read_stdout`] takes at a time.
///
/// A syscall-count choice and not a footprint one: what comes back is a
/// `bytes` the size of what was actually read, and the buffer the read lands in
/// is the thread's ([`crate::scratch`]), so a bigger number costs nothing a
/// child that writes little ever pays. Larger than a pipe's own buffer on every
/// platform this runs on, so a chunk is one read rather than a loop.
const CHUNK: usize = 64 * 1024;

/// The registry row. See [`crate::registry::CLASSES`].
///
/// `rule:core-classes/process-is-argv-only`'s one way to run another program, and the result it answers
/// with. Beside `Core\IO` because it is the other class that reaches the
/// operating system through a door of its own; its capability row is in
/// [`CAPABILITIES`](crate::registry::CAPABILITIES) alongside that class's.
// rank: 190
pub(crate) const CLASS: CoreClass = CoreClass {
    properties: &[],
    name: NAME,
    doc: Some(&CARD),
    methods: &[
        CoreMethod {
            name: "run",
            names: &["path", "argv"],
            // The path is a sink for `Core\IO`'s reason and one more of its own:
            // `rule:core-classes/process-run` says `$path` and every element of `$argv` are plain
            // `string`, because a name the program did not choose is the whole of
            // what a command injection is. The element is a sink, so the array
            // carries no mark (`CoreTy::classification`) and `array<tainted
            // string>`, which is not `array<string>`, is refused by the ordinary
            // argument check.
            // `Program` and not `Path`: a bare name such as `git` reaches the door as written.
            params: &[
                CoreTy::Program(Qual::Sink),
                CoreTy::Array(&CoreTy::Text(Qual::Sink)),
                CoreTy::Options(OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Instance(RESULT_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_process_run",
            doc: Some(&RUN_DOC),
        },
        CoreMethod {
            name: "spawn",
            names: &["path", "argv"],
            // `run`'s parameters exactly, and deliberately not a shape of its
            // own: `rule:core-classes/process-is-argv-only` is a property of
            // the class and not of one member, and
            // `there_is_no_shell_string_form_of_run_or_spawn` reads this row
            // the same way it reads `run`'s.
            params: &[
                CoreTy::Program(Qual::Sink),
                CoreTy::Array(&CoreTy::Text(Qual::Sink)),
                CoreTy::Options(OPTIONS),
            ],
            defaults: &[],
            return_ty: CoreTy::Instance(HANDLE_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_process_spawn",
            doc: Some(&SPAWN_DOC),
        },
    ],
    instance: &[],
    slots: &[],
    constants: &[],
};

/// `{ workingDirectory?: string, env?: array<string>, timeout?: Duration }` —
/// `rule:core-classes/process-options`' bag, one constant for both rows so `run`
/// and `spawn` cannot take different ones.
///
/// Every default is [`Const::Null`], the absence itself: no folder is the
/// parent's, no environment is the door's small base set taken from the
/// parent's, and no timeout leaves the child bounded by the request alone.
/// `env` is `array<string>` keyed by name, and a given one is the child's whole
/// environment, so `{ env: [] }` is a child with no variables and is told apart
/// from an omitted `env` by that null.
/// `workingDirectory` is a path position, so a relative path given as a string literal is
/// joined to the folder of the file that wrote it, and a sink, so a `tainted`
/// folder does not compile.
///
/// **What it spends:** nothing when it is omitted. With `env`, one owned copy
/// of every name and value for the length of the call. With `timeout`, one
/// thread per parked handle read or write, for as long as it is parked, and
/// nothing extra for a wait, whose two reader threads are already there.
const OPTIONS: &[CoreOption] = &[
    CoreOption {
        name: "workingDirectory",
        ty: CoreTy::Path(Qual::Sink),
        default: Const::Null,
    },
    CoreOption {
        name: "env",
        // A sink: a variable such as `PATH` or `LD_PRELOAD` chooses what the child runs.
        ty: CoreTy::Array(&CoreTy::Text(Qual::Sink)),
        default: Const::Null,
    },
    CoreOption {
        name: "timeout",
        ty: CoreTy::Instance(crate::time::DURATION_NAME),
        default: Const::Null,
    },
];

/// Where [`OPTIONS`]' first field sits in a call's flattened arguments: after
/// the path and the argv, on both rows.
const OPTIONS_AT: usize = 2;

/// [`OPTIONS`]' three reference-card entries, which `run` and `spawn` share.
const WORKING_DIRECTORY_DOC: ParamDoc = ParamDoc {
    name: "workingDirectory",
    desc: "The folder the program starts in. Give an absolute path, or a relative path written \
           directly in the code. A relative path is joined to the folder of the file that contains \
           it. Without this option, the program starts in the folder that your Novis program runs \
           in.",
    shape: &[],
};

/// See [`WORKING_DIRECTORY_DOC`].
const ENV_DOC: ParamDoc = ParamDoc {
    name: "env",
    desc: "The environment variables of the program, as name => value. This replaces all of them, \
           so a variable that is not in the array is not set. Without `env`, the started program gets a copy of only a few variables of your \
                   Novis program. These are `PATH`, `HOME` or `USERPROFILE`, `TEMP`, `TMP`, \
                   `LANG`, and `SYSTEMROOT` on Windows. A `tainted` value \
           (text from outside the program, such as from a request) is not allowed in this array, so \
           the call does not compile. A `secret` value (a value the program must keep hidden, such \
           as a password) is not allowed either. Call `Core\\Secret::reveal` on it first. A \
                   variable whose name starts with `LD_` or `DYLD_` throws a `RuntimeError`, \
                   unless `process.exec` allows every program.",
    shape: &[],
};

/// `run`'s `timeout` entry. See [`WORKING_DIRECTORY_DOC`].
const RUN_TIMEOUT_DOC: ParamDoc = ParamDoc {
    name: "timeout",
    desc: "The longest time the program may run, counted from the start. When it passes, the \
           program is stopped, and this call throws a `TimeoutError`.",
    shape: &[],
};

/// `spawn`'s `timeout` entry. See [`WORKING_DIRECTORY_DOC`].
const SPAWN_TIMEOUT_DOC: ParamDoc = ParamDoc {
    name: "timeout",
    desc: "The longest time the program may run, counted from the start. When it passes, the \
           program is stopped. The next call on the handle, such as `wait`, then throws a \
           `TimeoutError`. `spawn` itself does not throw it.",
    shape: &[],
};

/// `Core\Process`'s class card — `rule:core-api/reference-card`.
const CARD: ClassDoc = ClassDoc {
    short: "Runs other programs. A program is started directly with a list of arguments, never \
            through a shell, so an argument cannot add a second command. `run` waits for the \
            program to end, and `spawn` returns a handle while it runs. Both need the \
            `process.exec` capability.",
};

/// `Core\Process::run`'s reference card — `rule:core-api/reference-card`.
const RUN_DOC: MethodDoc = MethodDoc {
    short: "Runs the program at `$path` with the arguments in `$argv`, and waits until it ends. \
            The program is started directly, never through a shell, so nothing needs escaping. \
            On a server, your program needs the capability `process.exec`. A capability is a \
            permission that the server configuration gives your program. In `nvs.toml`, \
            `process.exec` must list the program or its folder.",
    params: &[
        ParamDoc {
            name: "path",
            desc: "The program to start. A name with no folder in it, such as `git`, is looked \
                   up in the folders of `PATH`. Any other relative path is joined to the \
                   folder of the source file with this call. Such a path must be a string \
                   written directly in the code.",
            shape: &[],
        },
        ParamDoc {
            name: "argv",
            desc: "The arguments, one in each element: `[\"-n\", \"1\", $host]`. An element with \
                   a space, a quote or a `;` in it is still one argument, on every platform.",
            shape: &[],
        },
        WORKING_DIRECTORY_DOC,
        ENV_DOC,
        RUN_TIMEOUT_DOC,
    ],
    ret: "A `Core\\Process\\Result` with the exit code and everything the program wrote to its \
          output and to its error output. The program you start does not write to the output of \
          your Novis program, so the two outputs never mix.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "`process.exec` does not allow this program, or it is a `.bat`, `.cmd` or `.ps1` \
                   file. Those are not allowed on any platform, because Windows starts them \
                   through a shell. The error is also thrown when the program writes more than \
                   the setting `[limits] max_output` in `nvs.toml` allows. Then the program is \
                   stopped and nothing is returned. It is also thrown when `workingDirectory` is a \
                   relative path that is not written directly in the code. A `timeout` that is zero \
                   or negative throws the same error. In `env`, a variable name that is empty or \
                   contains a `=` throws it too. So does a null byte in the name or the \
                   value of a variable.",
        },
        ErrorDoc {
            error: "TimeoutError",
            desc: "The program was still running when `timeout` passed. The program is stopped \
                   and nothing is returned.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The program could not be started or waited for. For example, nothing is at \
                   the path, the file is not a program, or the `workingDirectory` folder does not \
                   exist. An argument or a `workingDirectory` with a null byte also throws it.",
        },
    ],
};

/// `Core\Process::spawn`'s reference card — `rule:core-api/reference-card`.
const SPAWN_DOC: MethodDoc = MethodDoc {
    short: "Starts the program at `$path` with the arguments in `$argv`, and returns at once while \
            the program runs. The handle it returns reads the program's output and writes to its \
            input. The program is started directly, never through a shell. On a server, your \
            program needs the capability `process.exec`. A capability is a permission that the \
            server configuration gives your program. In `nvs.toml`, `process.exec` must list the \
            program or its folder.",
    params: &[
        ParamDoc {
            name: "path",
            desc: "The program to start. A name with no folder in it, such as `git`, is looked \
                   up in the folders of `PATH`. Any other relative path is joined to the \
                   folder of the source file with this call. Such a path must be a string \
                   written directly in the code.",
            shape: &[],
        },
        ParamDoc {
            name: "argv",
            desc: "The arguments, one in each element. An element with a space, a quote or a `;` \
                   in it is still one argument, on every platform.",
            shape: &[],
        },
        WORKING_DIRECTORY_DOC,
        ENV_DOC,
        SPAWN_TIMEOUT_DOC,
    ],
    ret: "A `Core\\Process\\Handle` for the running program. Other requests keep running while this \
          one waits on the handle. Call `wait` or `kill` on it before your script or request \
          ends. If the program is still running when the script or request ends, it is \
          stopped and Novis reports an error.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "`process.exec` does not allow this program, or it is a `.bat`, `.cmd` or `.ps1` \
                   file. Those are not allowed on any platform, because Windows starts them \
                   through a shell. It is also thrown when `workingDirectory` is a relative path \
                   that is not written directly in the code. A `timeout` that is zero or negative \
                   throws the same error. In `env`, a variable name that is empty or contains a `=` \
                   throws it too. So does a null byte in the name or the value of a \
                   variable.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The program could not be started. For example, nothing is at the path, the \
                   file is not a program, or the `workingDirectory` folder does not exist. An \
                   argument or a `workingDirectory` with a null byte also throws it.",
        },
    ],
};

/// `Core\Process\Handle`'s fully-qualified name, written once for
/// [`RESULT_NAME`]'s reason.
const HANDLE_NAME: &str = r"Core\Process\Handle";

/// [`HANDLE`]'s first slot: the key its live child is filed under in the task.
const CHILD_SLOT: usize = 0;

/// [`HANDLE`]'s second slot: the path it was started on, kept so that every
/// refusal a member of this class raises can name the program the way the
/// program wrote it — `Core\IO\File`'s second slot, for its reason.
const HANDLE_PATH_SLOT: usize = 1;

/// `rule:core-classes/process-spawn`'s `ProcessHandle` — what
/// [`nvs_core_process_spawn`] answers with.
///
/// # Decision: one handle covers `passthru` and `proc_open` both
///
/// `rule:core-classes/process-spawn`. PHP splits streaming a child's output
/// straight through from controlling its pipes, and the difference between the
/// two is *which members a caller uses*, not two kinds of process — so there is
/// one type here with five members, and a program that only ever calls
/// `readStdout` has written `passthru` without there being a second class for
/// it.
///
/// # Decision: the slot holds a key, and the task holds the child
///
/// [`crate::instance`]'s first decision is the home of why a `Core` instance's
/// slots hold Novis values and a native thing therefore lives in a table the
/// runtime owns; `Core\IO\File` is the same shape one resource over. What is
/// this class's own is *which* table: a child is filed against the task, and
/// [`nvs_runtime::HeldChild`]'s `Drop` **kills** it, so a handle the program
/// stops reading from leaves no process behind. A descriptor is given back when
/// a request ends; a child has to be ended. A child still running then that the
/// program never called `wait()` or `kill()` on is also reported as an error,
/// by [`nvs_runtime::Ctx::end_abandoned_children`].
///
/// **What it spends:** one object allocation of two slots, plus the handle and
/// up to three pipes [`nvs_runtime::Ctx::hold_spawned_child`] accounts for —
/// O(children in flight), charged to the task that spawned them. The error
/// adds one flag and a copy of the program's path per child, and one
/// `try_wait` per child still held when the task ends.
// rank: 210
pub(crate) const HANDLE: CoreClass = CoreClass {
    properties: &[],
    name: HANDLE_NAME,
    doc: Some(&HANDLE_CARD),
    methods: &[],
    instance: &[
        CoreMethod {
            name: "readStdout",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Bytes),
            text: TextOrigin::Source,
            symbol: "nvs_core_process_handle_read_stdout",
            doc: Some(&READ_STDOUT_DOC),
        },
        CoreMethod {
            name: "readStderr",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Nullable(&CoreTy::Bytes),
            text: TextOrigin::Source,
            symbol: "nvs_core_process_handle_read_stderr",
            doc: Some(&READ_STDERR_DOC),
        },
        CoreMethod {
            name: "writeStdin",
            names: &["data"],
            // The one parameter of this class that is not a program's name, and
            // the one that is **not** a sink: what goes down a child's standard
            // input is data the child parses on its own terms, exactly as a log
            // field is data, and the injection this class exists to close is in
            // the argv. `Qual::Neutral` rather than unclassified `Bytes`, which
            // would refuse `tainted` under
            // `rule:security/unclassified-parameter-refuses-tainted` and leave
            // piping a request body through a converter unwritable.
            params: &[CoreTy::Blob(Qual::Neutral)],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_process_handle_write_stdin",
            doc: Some(&WRITE_STDIN_DOC),
        },
        CoreMethod {
            name: "wait",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Instance(RESULT_NAME),
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_process_handle_wait",
            doc: Some(&HANDLE_WAIT_DOC),
        },
        CoreMethod {
            name: "kill",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Void,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_process_handle_kill",
            doc: Some(&HANDLE_KILL_DOC),
        },
    ],
    slots: &["child", "path"],
    constants: &[],
};

/// `Core\Process\Handle`'s class card — `rule:core-api/reference-card`.
const HANDLE_CARD: ClassDoc = ClassDoc {
    short: "A program that `Core\\Process::spawn` started and that may still be running. \
            `readStdout` and `readStderr` read its output a part at a time, and `writeStdin` \
            writes to its input. `wait` waits for the end and returns a `Core\\Process\\Result`, \
            and `kill` stops the program at once. Call one of them before your script or request \
            ends. A program that is still running then is stopped, and Novis reports an error.",
};

/// `Core\Process\Handle::readStdout`'s reference card — `rule:core-api/reference-card`.
const READ_STDOUT_DOC: MethodDoc = MethodDoc {
    short: "Waits until the program writes to its standard output, and returns what it wrote. \
            Call it in a loop to read the output one part at a time while the program runs. \
            Other requests keep running while this one waits.",
    params: &[],
    ret: "The next part of the output, as `tainted bytes`, up to 64 KiB. A part is whatever has \
          arrived: it can be less than one line or several lines. At the end of the output the \
          result is `null`, and every later call also returns `null`. Use `as string` to convert \
          a part to text.",
    errors: &[
        TIMED_OUT_DOC,
        ErrorDoc {
            error: "IOError",
            desc: "The operating system could not read the output. The output is then closed, \
                   so the next call returns `null`.",
        },
    ],
};

/// `Core\Process\Handle::readStderr`'s reference card — `rule:core-api/reference-card`.
const READ_STDERR_DOC: MethodDoc = MethodDoc {
    short: "Waits until the program writes to its standard error, and returns what it wrote. \
            Programs write their error messages and warnings there. It works like `readStdout`, \
            and the two outputs are never mixed.",
    params: &[],
    ret: "The next part of the error output, as `tainted bytes`, up to 64 KiB. At the end of the \
          error output the result is `null`, and every later call also returns `null`. Use \
          `as string` to convert a part to text.",
    errors: &[
        TIMED_OUT_DOC,
        ErrorDoc {
            error: "IOError",
            desc: "The operating system could not read the error output. The error output is \
                   then closed, so the next call returns `null`.",
        },
    ],
};

/// `Core\Process\Handle::writeStdin`'s reference card — `rule:core-api/reference-card`.
const WRITE_STDIN_DOC: MethodDoc = MethodDoc {
    short: "Sends `$data` to the program's standard input. The call waits until the program has \
            taken all of it. A `tainted` value is allowed here, because the program reads it as \
            data and does not run it as a command.",
    params: &[ParamDoc {
        name: "data",
        desc: "The data to send, as `bytes`. All of it is sent. Use `as bytes` to convert a \
               `string`.",
        shape: &[],
    }],
    ret: "Nothing. The input stays open, so you can call `writeStdin` again. `wait` closes the \
          input, and then the program sees the end of it.",
    errors: &[
        TIMED_OUT_DOC,
        ErrorDoc {
            error: "IOError",
            desc: "The operating system could not send the data. This happens most often when \
                   the program has already ended, or after `wait`.",
        },
    ],
};

/// The `TimeoutError` every handle member that waits on the child can throw,
/// once the `timeout` `spawn` was given has passed.
const TIMED_OUT_DOC: ErrorDoc = ErrorDoc {
    error: "TimeoutError",
    desc: "The `timeout` given to `spawn` has passed. The program is stopped, and every later \
           call except `kill` throws this error too.",
};

/// `Core\Process\Handle::wait`'s reference card — `rule:core-api/reference-card`.
const HANDLE_WAIT_DOC: MethodDoc = MethodDoc {
    short: "Closes the program's standard input, waits until the program ends, and returns its \
            result. While it waits, the server keeps handling other requests.",
    params: &[],
    ret: "A `Core\\Process\\Result` with the exit code, and the output and error output that \
          `readStdout` and `readStderr` did not read yet. If you already read all of the output, \
          both are empty. A second call returns the same exit code and empty output.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The output that was not read yet is larger than `[limits] max_output`. The \
                   program is then stopped.",
        },
        TIMED_OUT_DOC,
        ErrorDoc {
            error: "IOError",
            desc: "The operating system could not read the output or get the exit code.",
        },
    ],
};

/// `Core\Process\Handle::kill`'s reference card — `rule:core-api/reference-card`.
const HANDLE_KILL_DOC: MethodDoc = MethodDoc {
    short: "Stops the program at once, whatever it is doing. If the program has already ended, \
            `kill` does nothing and throws no error. Call `kill` or `wait` before your script or \
            request ends. A program that is still running then is stopped, and Novis reports an \
            error.",
    params: &[],
    ret: "Nothing. Call `wait` afterwards to get the exit code. It is not `0` for a program that \
          was stopped.",
    errors: &[ErrorDoc {
        error: "IOError",
        desc: "The operating system could not stop the program.",
    }],
};

/// `Core\Process\Result`'s fully-qualified name, written once — [`RESULT`]
/// declares it and the [`CoreTy::Instance`] naming it resolves against
/// [`crate::registry::CLASSES`], so the two cannot drift apart.
const RESULT_NAME: &str = r"Core\Process\Result";

/// [`RESULT`]'s slots, in declaration order.
const EXIT_CODE_SLOT: usize = 0;
/// See [`EXIT_CODE_SLOT`].
const STDOUT_SLOT: usize = 1;
/// See [`EXIT_CODE_SLOT`].
const STDERR_SLOT: usize = 2;

/// The exit code answered for a child that exited without one — killed by a
/// signal, on the platforms that have them.
///
/// `-1` and not a throw: a child that a signal stopped *ran*, and its output is
/// as real as any other child's, so a caller who cares which happened compares
/// against a number rather than catching. On Unix an exit status is `0..=255`,
/// so the value cannot collide with one. Windows has no signals and every exit
/// carries a code, read as an `i32`, so `-1` there is a child that exited with
/// `0xFFFFFFFF` and never this constant.
const SIGNALLED: i32 = -1;

/// `rule:core-classes/process-run`'s `ProcessResult` — what [`nvs_core_process_run`] answers with.
///
/// Three members over three slots and no static member at all: a result is only
/// ever produced by a run. This module's docs own why it is an instance rather
/// than a shape; what belongs here is that every member is a slot read, because
/// the child has already exited by the time one exists — there is nothing left
/// to compute and nothing left to fail.
// rank: 200
pub(crate) const RESULT: CoreClass = CoreClass {
    properties: &[],
    name: RESULT_NAME,
    doc: Some(&RESULT_CARD),
    methods: &[],
    instance: &[
        CoreMethod {
            name: "exitCode",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Int,
            text: TextOrigin::Unmarked,
            symbol: "nvs_core_process_result_exit_code",
            doc: Some(&EXIT_CODE_DOC),
        },
        CoreMethod {
            name: "stdout",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Bytes,
            text: TextOrigin::Source,
            symbol: "nvs_core_process_result_stdout",
            doc: Some(&STDOUT_DOC),
        },
        CoreMethod {
            name: "stderr",
            names: &[],
            params: &[],
            defaults: &[],
            return_ty: CoreTy::Bytes,
            text: TextOrigin::Source,
            symbol: "nvs_core_process_result_stderr",
            doc: Some(&STDERR_DOC),
        },
    ],
    slots: &["exitCode", "stdout", "stderr"],
    constants: &[],
};

/// `Core\Process\Result`'s class card — `rule:core-api/reference-card`.
const RESULT_CARD: ClassDoc = ClassDoc {
    short: "The result of a program that has ended. `Core\\Process::run` and \
            `Core\\Process\\Handle::wait` return one. `exitCode` returns the program's exit code, \
            and `stdout` and `stderr` return what it wrote to its output and its error output. \
            The program has already ended, so these methods never throw an error.",
};

/// `Core\Process\Result::exitCode`'s reference card — `rule:core-api/reference-card`.
const EXIT_CODE_DOC: MethodDoc = MethodDoc {
    short: "Returns the exit code of the program. Most programs return `0` when they succeed, and \
            another number when they fail.",
    params: &[],
    ret: "The exit code, as an `int`. On Linux and macOS, it is `-1` when a signal stopped the \
          program before it could return an exit code.",
    errors: &[],
};

/// `Core\Process\Result::stdout`'s reference card — `rule:core-api/reference-card`.
const STDOUT_DOC: MethodDoc = MethodDoc {
    short: "Returns everything the program wrote to its standard output.",
    params: &[],
    ret: "The output, as `tainted bytes`. A program can write data that is not valid text, so \
          the result is not a `string`. Use `as string` to convert it to text. That throws an \
          error if the output is not valid UTF-8.",
    errors: &[],
};

/// `Core\Process\Result::stderr`'s reference card — `rule:core-api/reference-card`.
const STDERR_DOC: MethodDoc = MethodDoc {
    short: "Returns everything the program wrote to its standard error. Programs write their error \
            messages and warnings there. This output is never mixed with `stdout`.",
    params: &[],
    ret: "The error output, as `tainted bytes`. Use `as string` to convert it to text.",
    errors: &[],
};

/// The address of one of *this* module's symbols, or `None` for a symbol that
/// belongs to another domain. See [`crate::address_of`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    Some(nvs_runtime::Entry::borrowed(match symbol {
        "nvs_core_process_run" => nvs_core_process_run::ENTRY,
        "nvs_core_process_spawn" => nvs_core_process_spawn::ENTRY,
        "nvs_core_process_handle_read_stdout" => nvs_core_process_handle_read_stdout::ENTRY,
        "nvs_core_process_handle_read_stderr" => nvs_core_process_handle_read_stderr::ENTRY,
        "nvs_core_process_handle_write_stdin" => nvs_core_process_handle_write_stdin::ENTRY,
        "nvs_core_process_handle_wait" => nvs_core_process_handle_wait::ENTRY,
        "nvs_core_process_handle_kill" => nvs_core_process_handle_kill::ENTRY,
        "nvs_core_process_result_exit_code" => nvs_core_process_result_exit_code::ENTRY,
        "nvs_core_process_result_stdout" => nvs_core_process_result_stdout::ENTRY,
        "nvs_core_process_result_stderr" => nvs_core_process_result_stderr::ENTRY,
        _ => return None,
    }))
}

/// One `string` argument, or the engine fault a wrongly-tagged one is: the
/// signature is checked at compile time, so a bad tag here is a lowering bug
/// and not something a program can provoke.
fn text<'a>(value: &'a Value, what: &str) -> Result<&'a str, Fault> {
    value.as_text().ok_or_else(|| {
        Fault::fatal(format!(
            "{RUN_MEMBER} expected {:?} for {what}, got tag {}",
            Tag::Str,
            value.tag_byte()
        ))
    })
}

/// The `array<string>` argument, copied out element by element.
///
/// Owned `String`s rather than borrowed slices, because the argv has to outlive
/// the walk that reads it and a slot's `Value` is borrowed rather than
/// retained. An argv is a handful of short strings, so the copy is not a cost
/// worth an unsafe lifetime argument.
///
/// One text may be in many elements, and each gets a copy of its own. So the
/// memory limit is asked for all the copies before the first one.
///
/// # Errors
///
/// The memory `FATAL` for copies the request cannot afford. A `Fault::fatal`
/// for an element that is not text, on the same reading as [`text`]: the
/// parameter is `array<string>` in [`CLASS`], so a program cannot reach this.
fn argv_of(value: &Value) -> Result<Vec<String>, Fault> {
    let array = value.array_ptr().ok_or_else(|| {
        Fault::fatal(format!(
            "{RUN_MEMBER} expected {:?} for its argv, got tag {}",
            Tag::Array,
            value.tag_byte()
        ))
    })?;
    let (count, bytes) = crate::str::Elements::of(array).fold((0, 0), |(count, bytes), element| {
        let len = element.as_text().map_or(0, str::len);
        (count + 1, len.saturating_add(bytes))
    });
    let mut argv = room_for(count, bytes)?;
    for element in crate::str::Elements::of(array) {
        argv.push(text(&element, "an argv element")?.to_owned());
    }
    Ok(argv)
}

/// An empty list with room for `count` items, once the request can afford it
/// and the `bytes` of text the items copy.
///
/// # Errors
///
/// The memory `FATAL` when they do not fit.
fn room_for<T>(count: usize, bytes: usize) -> Result<Vec<T>, Fault> {
    if count > 0 {
        let size = count.saturating_mul(size_of::<T>()).saturating_add(bytes);
        nvs_runtime::affordable(Some(size), RUN_MEMBER)?;
    }
    Ok(Vec::with_capacity(count))
}

/// [`OPTIONS`] read out of a call's flattened arguments — what the door is
/// handed and the length of the timeout.
struct Options {
    /// `workingDirectory`, or `None` for the parent's folder.
    dir: Option<String>,
    /// `env` as name and value, or `None` for the door's base set.
    env: Option<Vec<(String, String)>>,
    /// `timeout`, always longer than zero, or `None` for no timeout.
    timeout: Option<Duration>,
}

impl Options {
    /// The three fields at [`OPTIONS_AT`], each `null` when the call left it out.
    ///
    /// # Errors
    ///
    /// A catchable `RuntimeError` for a `timeout` of zero or less, the class
    /// and the words `Core\Net\Listener::accept` uses for its own bound. The
    /// memory `FATAL` for a copy the request cannot afford. A `Fault::fatal` for a wrongly-tagged field, on [`text`]'s reading.
    fn of(args: &[Value], member: &str) -> Result<Self, Fault> {
        let given = |at: usize| !matches!(args[at].tag(), Some(Tag::Null));
        let dir = if given(OPTIONS_AT) {
            let dir = text(&args[OPTIONS_AT], "its `workingDirectory`")?;
            nvs_runtime::affordable(Some(dir.len()), member)?;
            Some(dir.to_owned())
        } else {
            None
        };
        let env = if given(OPTIONS_AT + 1) {
            Some(env_of(&args[OPTIONS_AT + 1])?)
        } else {
            None
        };
        let timeout = if given(OPTIONS_AT + 2) {
            let nanos = crate::time::nanos_of(args, OPTIONS_AT + 2, member)?;
            let Ok(nanos) = u64::try_from(nanos) else {
                return Err(not_positive(member));
            };
            if nanos == 0 {
                return Err(not_positive(member));
            }
            Some(Duration::from_nanos(nanos))
        } else {
            None
        };
        Ok(Self { dir, env, timeout })
    }

    /// The folder and the environment, as the door takes them.
    fn launch(&self) -> Launch<'_> {
        Launch {
            dir: self.dir.as_deref().map(Path::new),
            env: self.env.as_deref(),
        }
    }

    /// The instant the child's waits end, counted from now — so this is read
    /// right after the child starts. It is the earlier of the timeout and the
    /// request's wall deadline (`Ctx::off_core_deadline`), because the waits
    /// run on the blocking pool, where the scheduler's bound on a park does not
    /// reach. `None` for neither, and for a timeout so long that the clock
    /// cannot name its end.
    fn until(&self, ctx: &Ctx) -> Option<Instant> {
        let own = self
            .timeout
            .and_then(|timeout| Instant::now().checked_add(timeout));
        match (own, ctx.off_core_deadline()) {
            (Some(own), Some(wall)) => Some(own.min(wall)),
            (own, wall) => own.or(wall),
        }
    }
}

/// The `RuntimeError` a `timeout` of zero or less is.
fn not_positive(member: &str) -> Fault {
    Fault::thrown(format!(
        "{member}: a `timeout` must be a positive length of time"
    ))
}

/// The `TimeoutError` a child stopped at its deadline is. Past the request's
/// `[limits] wall_time`, the helper boundary reports it as the wall-time
/// `FATAL` instead (`rule:errors/on-limit`).
fn timed_out(member: &str) -> Fault {
    Fault::thrown_as(
        ThrownClass::Timeout,
        format!(
            "{member}: the program was still running when its `timeout` passed, so it was stopped"
        ),
    )
}

/// The row a command is answered from, or `None` when no
/// test answered a command in this context and the program starts a real one.
///
/// Under armed rows, the grant is judged first by [`nvs_runtime::capability::exec_judged`], so a
/// test cannot reach a program its code could not start. Then the command is recorded, whether
/// a row answers it or not, so `Core\Test::sentCli` also shows a call that threw. It lives here
/// and not beside `Core\Test::answerProcess`, because its door call is `run`'s and `spawn`'s,
/// and their `process.exec` rows are what the capability tests hold it to.
///
/// # Errors
///
/// The door's refusals, and a `LogicError` naming `path` when no row answers it.
fn answered(
    ctx: &mut Ctx,
    path: &str,
    argv: &[String],
    launch: &Launch<'_>,
    member: &str,
) -> Result<Option<nvs_runtime::ProcessAnswer>, Fault> {
    if !ctx.faked_http().is_process_armed() {
        return Ok(None);
    }
    nvs_runtime::capability::exec_judged(ctx, Path::new(path), launch, member)?;
    ctx.faked_http_mut()
        .record_process(nvs_runtime::ProcessSent {
            path: path.to_owned(),
            argv: argv.to_vec(),
        });
    let Some(row) = ctx.faked_http().process_for(path) else {
        return Err(Fault::thrown_as(
            ThrownClass::Logic,
            format!(
                "{member}(): this test gave no result for `{path}`. After the first \
                 `Core\\Test::answerProcess`, every command needs a result.\nhelp: call \
                 `Core\\Test::answerProcess('{path}')` before the command runs"
            ),
        ));
    };
    Ok(Some(row.clone()))
}

/// The `env` argument, copied out as name and value pairs in the array's order.
///
/// A key is read as text whatever it was, for the reason `Core\Str::replaceAll`'s
/// cursor gives: an array key is `int|string`, and an `int` key's text is its
/// digits. The door checks each name, so nothing here judges one.
///
/// # Errors
///
/// [`argv_of`]'s, for the same reasons.
fn env_of(value: &Value) -> Result<Vec<(String, String)>, Fault> {
    let array = value.array_ptr().ok_or_else(|| {
        Fault::fatal(format!(
            "{RUN_MEMBER} expected {:?} for its `env`, got tag {}",
            Tag::Array,
            value.tag_byte()
        ))
    })?;
    let (count, bytes) =
        crate::str::Entries::of(array).fold((0, 0), |(count, bytes), (name, element)| {
            let len = element.as_text().map_or(0, str::len) + name.as_bytes().len();
            (count + 1, len.saturating_add(bytes))
        });
    let mut env = room_for(count, bytes)?;
    for (name, element) in crate::str::Entries::of(array) {
        let name = String::from_utf8_lossy(name.as_bytes()).into_owned();
        env.push((name, text(&element, "an `env` value")?.to_owned()));
    }
    Ok(env)
}

nvs_runtime::nvs_helper! {
    /// `Core\Process::run(string $path, array<string> $argv, {workingDirectory?, env?,
    /// timeout?}): Core\Process\Result` — replacing `exec`, `system`,
    /// `shell_exec`, `passthru` and the backtick operator, each in one call.
    ///
    /// The door is [`nvs_runtime::capability::exec_with`], which asks
    /// `process.exec` first and the target's kind second; everything this body
    /// adds is the wait and the capture, and the door pipes all three streams
    /// precisely so that no child inherits this process's own.
    ///
    /// [`wait_off_core`] owns which thread the wait occupies, and this module's
    /// *Decision: `[limits] max_output` bounds the capture* owns the ceiling the
    /// two captures are read through.
    fn nvs_core_process_run(ctx, args: [5]) {
        let program = text(&args[0], "its path")?;
        let argv = argv_of(&args[1])?;
        let options = Options::of(args, RUN_MEMBER)?;
        if let Some(row) =
            answered(ctx, program, &argv, &options.launch(), RUN_MEMBER)?
        {
            return Ok(crate::instance::build(
                &RESULT,
                [
                    Value::int(row.exit_code),
                    Value::bytes(NvsStr::new(&row.stdout)),
                    Value::bytes(NvsStr::new(&row.stderr)),
                ],
            ));
        }
        let path = Path::new(program);
        let capture = Capture::of(ctx);
        let child = nvs_runtime::capability::exec_with(
            ctx,
            path,
            &argv,
            &options.launch(),
            RUN_MEMBER,
        )?;
        let output = wait_off_core(child, capture, options.until(ctx))
            .map_err(|err| {
                refused_capture(ctx, RUN_MEMBER, &err)
                    .unwrap_or_else(|| nvs_runtime::capability::io_failure(RUN_MEMBER, path, &err))
            })?;
        let Some(output) = output else {
            return Err(timed_out(RUN_MEMBER));
        };
        let taken = output.stdout.len() + output.stderr.len();
        if let Some(over) = ctx.intake_breach(RUN_MEMBER, taken) {
            return Err(over);
        }
        copy_affordable(ctx, RUN_MEMBER, taken)?;
        Ok(crate::instance::build(
            &RESULT,
            [
                Value::int(i64::from(output.status.code().unwrap_or(SIGNALLED))),
                Value::bytes(NvsStr::new(&output.stdout)),
                Value::bytes(NvsStr::new(&output.stderr)),
            ],
        ))
    }
}

/// The child's status and both of its streams, waited for **off this core** and
/// held to `bound` — `rule:core-classes/process-run`, and this module's
/// *Decision: the wait happens off the core*.
///
/// Both streams are read to the end before the status is taken: waiting first
/// and reading after deadlocks the moment a child fills a pipe buffer. That is
/// why the whole three-way wait goes to the pool as one job rather than the exit
/// alone — there is no point at which reading a pipe and waiting for the exit
/// are separable, so there is no smaller thing to hand off.
///
/// Named rather than written inline because it is the only part of
/// `Core\Process` a case can hold still while a neighbouring task runs:
/// `a_process_wait_suspends_its_coroutine_through_the_blocking_pool` drives
/// this on a scheduler, and the member around it needs a compiled program.
///
/// `capture` is what the two streams may hold, read on the request's thread
/// before the wait starts ([`Capture::of`]). `until` is the end of the call's
/// `timeout`.
///
/// The child's standard input is closed first, so a child that reads its input
/// to the end sees that end rather than waiting for input `run` never sends.
///
/// **What it spends:** one pool thread for the child's lifetime, outside
/// [`nvs_host::blocking::bound`]'s per-worker bound, so a slow child never stops
/// another request's file read ([`nvs_host::blocking::outside_the_bound`]). Off a
/// core, where `run` calls the Rust closure on this thread, it spends nothing.
///
/// # Errors
///
/// Whatever the operating system said about waiting for the child or draining
/// its pipes. The caller turns it into a `Fault`, since only it knows the path
/// to name. `Ok(None)` is a child stopped by its timeout.
fn wait_off_core(
    mut child: Child,
    capture: Capture,
    until: Option<Instant>,
) -> std::io::Result<Option<Output>> {
    drop(child.stdin.take());
    nvs_host::blocking::run(move || {
        nvs_host::blocking::outside_the_bound();
        let out = child.stdout.take();
        let err = child.stderr.take();
        drain(&mut child, out, err, capture, until)
    })
}

/// What a child's two captured streams may hold, read on the request's thread
/// before the wait starts. The reader threads run under no memory ceiling of
/// their own, so they are handed these two numbers instead.
#[derive(Clone, Copy, Debug)]
struct Capture {
    /// [`nvs_runtime::Ctx::intake_bound`]: one byte past the per-call ceiling,
    /// or `u64::MAX` for a request under none. Each stream stops here.
    bound: u64,
    /// [`nvs_runtime::budget::headroom`]: what the request may still allocate,
    /// or `usize::MAX` for a request under no memory ceiling. The two streams'
    /// buffers share it.
    room: usize,
}

impl Capture {
    /// No bound at all, for a wait no request is charged for.
    #[cfg(test)]
    const UNBOUNDED: Self = Self {
        bound: u64::MAX,
        room: usize::MAX,
    };

    /// The bound and the room of the request `ctx` is running.
    fn of(ctx: &Ctx) -> Self {
        Self {
            bound: ctx.intake_bound(),
            room: nvs_runtime::budget::headroom().unwrap_or(usize::MAX),
        }
    }
}

/// What the two reader threads of one child share.
struct Shared {
    /// The bytes the two buffers may still grow by, out of [`Capture::room`].
    left: AtomicUsize,
    /// [`Capture::room`], so a refusal can say what the pair would have held.
    room: usize,
    /// Set once [`drain`] stops waiting, after a timeout or a refusal. A reader
    /// that sees it frees what it read and ends.
    abandoned: AtomicBool,
}

impl Shared {
    /// Takes `bytes` out of what is left, or nothing where they do not fit.
    fn take(&self, bytes: usize) -> bool {
        self.left
            .try_update(Ordering::AcqRel, Ordering::Acquire, |left| {
                left.checked_sub(bytes)
            })
            .is_ok()
    }

    /// Gives `bytes` back to what is left.
    fn give(&self, bytes: usize) {
        self.left.fetch_add(bytes, Ordering::AcqRel);
    }
}

/// The error a reader stops with when the request's memory ceiling has no room
/// for its next growth. `wanted` is what the two buffers would have held.
#[derive(Debug)]
struct CaptureRefused {
    wanted: usize,
}

impl std::fmt::Display for CaptureRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the program's output needs {} bytes, which the request's memory limit does not allow",
            self.wanted
        )
    }
}

impl std::error::Error for CaptureRefused {}

/// The memory `FATAL` for a wait whose readers the memory ceiling stopped, or
/// `None` for any other error. The readers ran on threads under no ceiling, so
/// the refusal is recorded here, on the request's own thread, by asking for
/// what they would have held.
fn refused_capture(ctx: &Ctx, member: &str, err: &std::io::Error) -> Option<Fault> {
    let refused = err.get_ref()?.downcast_ref::<CaptureRefused>()?;
    let _ = nvs_runtime::budget::affords(refused.wanted);
    Some(
        ctx.memory_breach()
            .unwrap_or_else(|| Fault::fatal(format!("{member}: {refused}"))),
    )
}

/// Asks the memory ceiling for the copy of `taken` captured bytes into the
/// result's two `bytes` values, before the copy is made.
///
/// # Errors
///
/// The memory `FATAL` when the copy does not fit.
fn copy_affordable(ctx: &Ctx, member: &str, taken: usize) -> Result<(), Fault> {
    if nvs_runtime::budget::affords(taken) {
        return Ok(());
    }
    Err(ctx.memory_breach().unwrap_or_else(|| {
        Fault::fatal(format!(
            "{member}: the program's output does not fit in the request's memory limit"
        ))
    }))
}

/// A child [`drain`] can stop and reap: the bare [`Child`] `run` waits on, and
/// the [`HeldChild`] `Core\Process\Handle::wait` waits on.
trait Reapable {
    /// Ends the child. The answer is not actionable: a child that has already
    /// exited has got what this asked for.
    fn stop(&mut self);
    /// The status, if the child has already exited, without blocking.
    fn poll(&mut self) -> std::io::Result<Option<ExitStatus>>;
    /// The status, blocking until the child exits.
    fn finish(&mut self) -> std::io::Result<ExitStatus>;
}

impl Reapable for Child {
    fn stop(&mut self) {
        let _ = self.kill();
    }
    fn poll(&mut self) -> std::io::Result<Option<ExitStatus>> {
        self.try_wait()
    }
    fn finish(&mut self) -> std::io::Result<ExitStatus> {
        self.wait()
    }
}

impl Reapable for HeldChild {
    fn stop(&mut self) {
        let _ = self.kill();
    }
    fn poll(&mut self) -> std::io::Result<Option<ExitStatus>> {
        self.try_reap()
    }
    fn finish(&mut self) -> std::io::Result<ExitStatus> {
        self.reap()
    }
}

/// Which of a child's two output streams a reader's answer is for.
#[derive(Clone, Copy)]
enum Stream {
    Out,
    Err,
}

/// One reader's answer: the stream, and what was read from it.
type Heard = (Stream, std::io::Result<Vec<u8>>);

/// Both pipes drained at once, neither past [`Capture::bound`] and both together
/// inside [`Capture::room`], and then the exit status —
/// what [`Child::wait_with_output`] does, plus the ceiling and the deadline it
/// has nowhere to take.
///
/// **Each pipe gets a reader thread, and that is the cost of the ceiling and
/// the timeout.** `wait_with_output` reads both pipes at once, but it reads
/// them to the end, and there is no way to hand it a limit or to stop it once a
/// child has decided to write forever. One reader per pipe is needed, because a
/// single thread reading one of them blocks while the other's buffer fills and
/// the child stops making progress. Two thread spawns against a process spawn
/// are noise, and they last as long as the child's pipes are open.
///
/// The readers answer over a channel, and this thread is the only one that
/// touches the child. A reader that fills its whole allowance has stopped
/// reading, so the child is stopped then: without that it would keep writing
/// into a pipe nobody drains and hang. Closing the pipe is not enough on its
/// own, because a child that ignores `SIGPIPE` sees only a failed write.
///
/// **The timeout** is the wait for the next answer, ended at `until`. When it
/// passes, the child is stopped and reaped and `Ok(None)` comes back at once.
/// The readers are not joined then: a grandchild that inherited a pipe can keep
/// it open after the child is gone, and a timeout that waited for it would not
/// be one. Each reader frees what it read and ends at its next read, so no
/// reader keeps growing after the request has stopped waiting for it.
///
/// Reading past the limit into a fixed buffer and discarding it was declined.
/// It keeps a reader thread alive for as long as a grandchild writes, which may
/// be forever.
///
/// **The room** is shared by the two readers, and a reader that has none left
/// for its next growth stops the wait the same way, with [`CaptureRefused`].
/// What a reader hands back is charged to this thread, so the request that
/// frees the buffers is the one they were charged to.
///
/// # Errors
///
/// Whatever the operating system said about draining a pipe or reaping the
/// child, and [`CaptureRefused`] when the output needs more than the room.
fn drain<C: Reapable>(
    child: &mut C,
    out: Option<ChildStdout>,
    err: Option<ChildStderr>,
    capture: Capture,
    until: Option<Instant>,
) -> std::io::Result<Option<Output>> {
    let bound = capture.bound;
    let shared = Arc::new(Shared {
        left: AtomicUsize::new(capture.room),
        room: capture.room,
        abandoned: AtomicBool::new(false),
    });
    let (tell, heard) = crossbeam_channel::unbounded::<Heard>();
    let mut stdout = read_apart(out, Stream::Out, bound, &shared, &tell);
    let mut stderr = read_apart(err, Stream::Err, bound, &shared, &tell);
    drop(tell);
    let stop = |child: &mut C| {
        shared.abandoned.store(true, Ordering::Release);
        child.stop();
        child.finish()
    };
    while stdout.is_none() || stderr.is_none() {
        let next = match until {
            Some(at) => heard.recv_timeout(at.saturating_duration_since(Instant::now())),
            None => heard.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let (stream, read) = match next {
            Ok(answer) => answer,
            Err(RecvTimeoutError::Timeout) => {
                stop(child)?;
                return Ok(None);
            }
            Err(RecvTimeoutError::Disconnected) => {
                stop(child)?;
                return Err(std::io::Error::other(
                    "a reader of the program's output stopped without an answer",
                ));
            }
        };
        let read = match read {
            Err(refused)
                if refused
                    .get_ref()
                    .is_some_and(|why| why.is::<CaptureRefused>()) =>
            {
                stop(child)?;
                return Err(refused);
            }
            read => read,
        };
        if let Ok(held) = &read {
            // A `Vec`'s capacity is never past `isize::MAX`, so the cast is exact.
            nvs_runtime::budget::carry(held.capacity().cast_signed());
            if u64::try_from(held.len()).unwrap_or(u64::MAX) >= bound {
                child.stop();
            }
        }
        match stream {
            Stream::Out => stdout = Some(read),
            Stream::Err => stderr = Some(read),
        }
    }
    let Some(status) = finish_by(child, until)? else {
        return Ok(None);
    };
    Ok(Some(Output {
        status,
        stdout: stdout.unwrap_or_else(|| Ok(Vec::new()))?,
        stderr: stderr.unwrap_or_else(|| Ok(Vec::new()))?,
    }))
}

/// One pipe read to its end or to `bound` on a thread of its own, which answers
/// on `tell` — or, for a stream this process never piped, the empty answer at
/// once. A `None` there is a child started without that pipe, not an error.
fn read_apart<R: Read + Send + 'static>(
    pipe: Option<R>,
    stream: Stream,
    bound: u64,
    shared: &Arc<Shared>,
    tell: &Sender<Heard>,
) -> Option<std::io::Result<Vec<u8>>> {
    let Some(pipe) = pipe else {
        return Some(Ok(Vec::new()));
    };
    let tell = tell.clone();
    let shared = Arc::clone(shared);
    std::thread::spawn(move || {
        let read = read_capped(pipe, bound, &shared);
        let _ = tell.send((stream, read));
    });
    None
}

/// Every byte `pipe` gives, up to `bound`, in a buffer whose every growth is
/// taken out of `shared`'s room first.
///
/// The buffer doubles, and never past `bound`. A growth the room cannot pay
/// for stops the read with [`CaptureRefused`]. Once [`drain`] has stopped
/// waiting, the next read frees the buffer and ends the thread.
///
/// **What it spends:** one [`nvs_runtime::budget::READ_STEP`] buffer on the
/// reader's stack, and a buffer of at most twice the bytes captured.
fn read_capped(mut pipe: impl Read, bound: u64, shared: &Shared) -> std::io::Result<Vec<u8>> {
    let bound = usize::try_from(bound).unwrap_or(usize::MAX);
    let mut held: Vec<u8> = Vec::new();
    let mut step = [0_u8; nvs_runtime::budget::READ_STEP];
    while held.len() < bound {
        let want = (bound - held.len()).min(step.len());
        let read = match pipe.read(&mut step[..want]) {
            Ok(0) => break,
            Ok(read) => read,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        };
        if shared.abandoned.load(Ordering::Acquire) {
            return Ok(Vec::new());
        }
        let needed = held.len() + read;
        if needed > held.capacity() {
            let before = held.capacity();
            let grown = needed.max(before.saturating_mul(2)).min(bound);
            if !shared.take(grown) {
                let holding = shared.room - shared.left.load(Ordering::Acquire);
                return Err(std::io::Error::other(CaptureRefused {
                    wanted: holding.saturating_add(grown),
                }));
            }
            held.reserve_exact(grown - held.len());
            shared.give(before);
        }
        held.extend_from_slice(&step[..read]);
    }
    Ok(held)
}

/// The child's status once both of its pipes have closed, or `None` when
/// `until` passes first and the child has been stopped.
///
/// A child can close its pipes and keep running, so the wait after the drain is
/// bounded too. Without a timeout it simply blocks. With one, it asks without
/// blocking and sleeps between two asks, starting at a millisecond, because a
/// child whose pipes have just closed has nearly always exited by then.
///
/// # Errors
///
/// Whatever the operating system said about reaping the child.
fn finish_by<C: Reapable>(
    child: &mut C,
    until: Option<Instant>,
) -> std::io::Result<Option<ExitStatus>> {
    let Some(at) = until else {
        return child.finish().map(Some);
    };
    let mut pause = Duration::from_millis(1);
    loop {
        if let Some(status) = child.poll()? {
            return Ok(Some(status));
        }
        let left = at.saturating_duration_since(Instant::now());
        if left.is_zero() {
            child.stop();
            child.finish()?;
            return Ok(None);
        }
        std::thread::sleep(pause.min(left));
        pause = (pause * 2).min(Duration::from_millis(50));
    }
}

nvs_runtime::nvs_helper! {
    /// `$result->exitCode(): int` — the status the child exited with.
    fn nvs_core_process_result_exit_code(_ctx, args: [1]) {
        let receiver = crate::instance::receiver(args[0], &RESULT, "exitCode")?;
        Ok(crate::instance::slot(receiver, EXIT_CODE_SLOT))
    }
}

nvs_runtime::nvs_helper! {
    /// `$result->stdout(): bytes` — everything the child wrote to its standard
    /// output.
    fn nvs_core_process_result_stdout(_ctx, args: [1]) {
        captured(args[0], STDOUT_SLOT, "stdout")
    }
}

nvs_runtime::nvs_helper! {
    /// `$result->stderr(): bytes` — everything the child wrote to its standard
    /// error.
    fn nvs_core_process_result_stderr(_ctx, args: [1]) {
        captured(args[0], STDERR_SLOT, "stderr")
    }
}

/// One captured stream out of a [`RESULT`] receiver, **retained** — the caller
/// takes over the reference this answers with, since
/// [`crate::instance::slot`] borrows.
///
/// # Errors
///
/// A `Fault::fatal` if the receiver is not one of this class's instances, which
/// the compile-time signature rules out.
fn captured(receiver: Value, index: usize, member: &str) -> Result<Value, Fault> {
    let object = crate::instance::receiver(receiver, &RESULT, member)?;
    let held = crate::instance::slot(object, index);
    #[expect(
        unsafe_code,
        reason = "the receiver owns the reference this borrowed read returned, \
                  so the caller needs one of its own"
    )]
    let held = unsafe { OwnedValue::retained(held) }.into_raw();
    Ok(held)
}

nvs_runtime::nvs_helper! {
    /// `Core\Process::spawn(string $path, array<string> $argv, {workingDirectory?, env?,
    /// timeout?}): Core\Process\Handle` — replacing `proc_open` and `passthru`.
    ///
    /// [`nvs_core_process_run`]'s first lines exactly, and then the
    /// difference: nothing is waited for, and the child's own span is opened
    /// here for [`nvs_core_process_handle_wait`] to close. The door is the same
    /// [`nvs_runtime::capability::exec`], asked the same way and piping the
    /// same three streams, so a target this member starts is one `run` would
    /// have started and a target it refuses is one `run` refuses.
    ///
    /// The options are `run`'s, read by the same [`Options::of`]. A `timeout`,
    /// or the request's wall deadline if that comes first, becomes the
    /// [`HeldChild::deadline`] every handle member reads, so it bounds the
    /// child from this call on, whichever member is parked when it passes.
    fn nvs_core_process_spawn(ctx, args: [5]) {
        let program = text(&args[0], "its path")?;
        let argv = argv_of(&args[1])?;
        let options = Options::of(args, SPAWN_MEMBER)?;
        let held = if let Some(row) =
            answered(ctx, program, &argv, &options.launch(), SPAWN_MEMBER)?
        {
            // Nothing started, so no timeout bounds it and no trace event opens,
            // as an answered `run` files none.
            HeldChild::from_answer(row)
        } else {
            ctx.room_for_handle(SPAWN_MEMBER)?;
            let child = nvs_runtime::capability::exec_with(
                ctx,
                Path::new(program),
                &argv,
                &options.launch(),
                SPAWN_MEMBER,
            )?;
            let mut held = HeldChild::new(child);
            held.deadline = options.until(ctx);
            program.clone_into(&mut held.program);
            held.spawn_event = ctx.open_spawn(nvs_runtime::SpawnForm::Process);
            held
        };
        let key = ctx.hold_spawned_child(held);
        #[expect(
            unsafe_code,
            reason = "the path is owned by the caller's argument, which outlives \
                      this call, so the copy this handle keeps for its refusals \
                      needs a reference of its own"
        )]
        let path = unsafe { OwnedValue::retained(args[0]) }.into_raw();
        Ok(crate::instance::build(&HANDLE, [Value::uint(key), path]))
    }
}

/// The key a [`HANDLE`] receiver's child is filed under, and the path it was
/// started on — [`crate::io`]'s `handle_of` one resource over, for its reason.
///
/// # Errors
///
/// A `Fault::fatal` if the receiver is not one of this class's instances or its
/// first slot holds the wrong tag: both slots are written by
/// [`nvs_core_process_spawn`] and by nothing else.
fn handle_of(value: Value, member: &str) -> Result<(u64, Value), Fault> {
    let receiver = crate::instance::receiver(value, &HANDLE, member)?;
    let key = crate::instance::slot(receiver, CHILD_SLOT)
        .as_uint()
        .ok_or_else(|| {
            Fault::fatal(format!(
                "{HANDLE_NAME}::{member} expected {:?} in its `{}` slot",
                Tag::Uint,
                HANDLE.slots[CHILD_SLOT]
            ))
        })?;
    Ok((key, crate::instance::slot(receiver, HANDLE_PATH_SLOT)))
}

/// The child this handle names, or the engine fault an unfiled key is.
///
/// There is no catchable refusal here and there is no `close` for there to be
/// one about: a handle names a child for as long as its task runs, and the one
/// window in which its slot is empty is the inside of a
/// [`nvs_core_process_handle_wait`] — which the coroutine that would have to
/// ask is itself suspended in. A key is unique in the process
/// ([`nvs_runtime::Ctx::hold_spawned_child`]), so a handle a child task
/// returned to its parent names no child in the parent's table. A missing key
/// is therefore a value that reached another task, and failing closed on it is
/// the whole of what this checks.
///
/// # Errors
///
/// A `Fault::fatal`, on the reading above.
fn child_of<'a>(ctx: &'a mut Ctx, key: u64, member: &str) -> Result<&'a mut HeldChild, Fault> {
    ctx.spawned_child_mut(key)
        .ok_or_else(|| not_this_tasks(member))
}

/// The fault for a handle this task did not file: the message the program
/// reads when a handle reached a task other than the one that called `spawn`.
fn not_this_tasks(member: &str) -> Fault {
    Fault::fatal(format!(
        "`{HANDLE_NAME}::{member}` was called on a handle from another task. A handle \
         works only in the task that called `Core\\Process::spawn`."
    ))
}

/// What the operating system said, as this class's `IOError` naming the program
/// the handle was opened on.
fn failed(member: &str, path: &Value, err: &std::io::Error) -> Fault {
    nvs_runtime::capability::io_failure(
        &format!("{HANDLE_NAME}::{member}"),
        Path::new(path.as_text().unwrap_or("?")),
        err,
    )
}

/// The child this handle names, or the `TimeoutError` its `timeout` is once it
/// has passed. The child is stopped then, so a handle whose time is up throws
/// from every member that would touch it, and only `kill` still answers.
///
/// # Errors
///
/// [`child_of`]'s, and [`timed_out`]'s.
fn live_child<'a>(ctx: &'a mut Ctx, key: u64, member: &str) -> Result<&'a mut HeldChild, Fault> {
    let child = child_of(ctx, key, member)?;
    if child.deadline.is_some_and(|at| at <= Instant::now()) {
        let _ = child.kill();
        return Err(timed_out(&format!("{HANDLE_NAME}::{member}")));
    }
    child_of(ctx, key, member)
}

/// `job` run **off this core**, and held to the child's `timeout` while it runs.
///
/// A pipe is moved to the blocking pool and handed back, because
/// `rule:http-server/a-core-is-never-blocked-on-a-syscall` has no readiness to
/// park a child's pipe on and [`wait_off_core`]'s module doc owns why that
/// leaves exactly one spelling. Moved rather than borrowed for the reason
/// [`nvs_runtime::Ctx::take_spawned_child`] gives about a wait: the Rust closure
/// outlives this stack frame, so it owns what it reads from and gives it back.
///
/// A child with no timeout is not touched, and `job` is the whole of what
/// runs. A child with one goes to the pool with `job`, which runs on a thread
/// of its own while the pool thread waits for it until the deadline. If the
/// deadline passes first, the child is stopped, which ends the read or the
/// write `job` is blocked in, and the `TimeoutError` comes back without waiting
/// for `job`.
///
/// The child decides when its pipe is ready, so the pool thread is outside the
/// pool's bound in both cases ([`nvs_host::blocking::outside_the_bound`]).
///
/// # Errors
///
/// [`live_child`]'s, and [`timed_out`]'s when the deadline passes while `job`
/// runs.
fn off_core<T: Send + 'static>(
    ctx: &mut Ctx,
    key: u64,
    member: &str,
    job: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Fault> {
    let Some(at) = live_child(ctx, key, member)?.deadline else {
        return Ok(nvs_host::blocking::run(move || {
            nvs_host::blocking::outside_the_bound();
            job()
        }));
    };
    let Some(held) = ctx.take_spawned_child(key) else {
        return Err(not_this_tasks(member));
    };
    let (held, done) = nvs_host::blocking::run(move || {
        nvs_host::blocking::outside_the_bound();
        let mut held = held;
        let (tell, heard) = crossbeam_channel::unbounded();
        std::thread::spawn(move || {
            let _ = tell.send(job());
        });
        let done = heard
            .recv_timeout(at.saturating_duration_since(Instant::now()))
            .ok();
        if done.is_none() {
            let _ = held.kill();
        }
        (held, done)
    });
    ctx.restore_spawned_child(key, held);
    done.ok_or_else(|| timed_out(&format!("{HANDLE_NAME}::{member}")))
}

/// One chunk off a child's pipe, read where [`off_core`] runs it, into the
/// buffer of the thread that runs it ([`crate::scratch::with_scratch`]) and
/// copied out at the size the read returned. The read blocks that thread and
/// parks no task.
fn chunk_of<R: Read>(mut pipe: R) -> (R, std::io::Result<Vec<u8>>) {
    let read = crate::scratch::with_scratch(CHUNK, |buffer| {
        pipe.read(buffer).map(|read| buffer[..read].to_vec())
    });
    (pipe, read)
}

/// What an answered child's stream has left after the reads before it, taken
/// whole: a second `wait` reads the stream as ended.
fn rest_of(stream: &mut std::io::Cursor<Vec<u8>>) -> Vec<u8> {
    let at = usize::try_from(stream.position()).unwrap_or(usize::MAX);
    let rest = stream.get_ref().get(at..).unwrap_or_default().to_vec();
    stream.set_position(u64::try_from(stream.get_ref().len()).unwrap_or(u64::MAX));
    rest
}

/// One `bytes` written to a child's pipe, where [`off_core`] runs it.
fn written_to<W: Write>(mut pipe: W, data: &[u8]) -> (W, std::io::Result<()>) {
    let written = pipe.write_all(data).and_then(|()| pipe.flush());
    (pipe, written)
}

nvs_runtime::nvs_helper! {
    /// `$handle->readStdout(): ?bytes` — the next chunk the child wrote, or
    /// `null` at the end of the stream.
    fn nvs_core_process_handle_read_stdout(ctx, args: [1]) {
        let (key, path) = handle_of(args[0], "readStdout")?;
        if let Some(answer) = live_child(ctx, key, "readStdout")?.answered.as_mut() {
            let (_, read) = chunk_of(&mut answer.stdout);
            let octets = read.map_err(|err| failed("readStdout", &path, &err))?;
            return Ok(ended_or(&octets));
        }
        let Some(pipe) = live_child(ctx, key, "readStdout")?.stdout.take() else {
            return Ok(Value::null());
        };
        let (pipe, read) = off_core(ctx, key, "readStdout", move || chunk_of(pipe))?;
        let octets = read.map_err(|err| failed("readStdout", &path, &err))?;
        if !octets.is_empty()
            && let Ok(child) = child_of(ctx, key, "readStdout")
        {
            child.stdout = Some(pipe);
        }
        Ok(ended_or(&octets))
    }
}

nvs_runtime::nvs_helper! {
    /// `$handle->readStderr(): ?bytes` — [`nvs_core_process_handle_read_stdout`]
    /// on the other stream.
    fn nvs_core_process_handle_read_stderr(ctx, args: [1]) {
        let (key, path) = handle_of(args[0], "readStderr")?;
        if let Some(answer) = live_child(ctx, key, "readStderr")?.answered.as_mut() {
            let (_, read) = chunk_of(&mut answer.stderr);
            let octets = read.map_err(|err| failed("readStderr", &path, &err))?;
            return Ok(ended_or(&octets));
        }
        let Some(pipe) = live_child(ctx, key, "readStderr")?.stderr.take() else {
            return Ok(Value::null());
        };
        let (pipe, read) = off_core(ctx, key, "readStderr", move || chunk_of(pipe))?;
        let octets = read.map_err(|err| failed("readStderr", &path, &err))?;
        if !octets.is_empty()
            && let Ok(child) = child_of(ctx, key, "readStderr")
        {
            child.stderr = Some(pipe);
        }
        Ok(ended_or(&octets))
    }
}

/// A chunk as the two answers a read has: the octets, or the `null` that is the
/// end of a stream. **A pipe answers zero bytes exactly once**, at its end, so
/// the empty `bytes` a caller might otherwise have to tell apart from `null`
/// never occurs.
fn ended_or(octets: &[u8]) -> Value {
    if octets.is_empty() {
        Value::null()
    } else {
        Value::bytes(NvsStr::new(octets))
    }
}

nvs_runtime::nvs_helper! {
    /// `$handle->writeStdin(bytes $data): void` — the octets written whole,
    /// suspending until the child has taken them.
    fn nvs_core_process_handle_write_stdin(ctx, args: [2]) {
        let (key, path) = handle_of(args[0], "writeStdin")?;
        let data = args[1].as_bytes().ok_or_else(|| {
            Fault::fatal(format!(
                "{HANDLE_NAME}::writeStdin expected a `bytes`, got tag {}",
                args[1].tag_byte()
            ))
        })?;
        let child = live_child(ctx, key, "writeStdin")?;
        if child.answered.is_some() {
            // An answered child reads nothing, so the octets are discarded.
            return Ok(Value::null());
        }
        // The thread that writes owns its bytes, so it gets a copy. The input
        // is taken after it, so a refused copy leaves the handle whole.
        let data = crate::http::copy_of(data, &format!("{HANDLE_NAME}::writeStdin"))?;
        let Some(pipe) = child.stdin.take() else {
            return Err(failed(
                "writeStdin",
                &path,
                &std::io::Error::from(std::io::ErrorKind::BrokenPipe),
            ));
        };
        let (pipe, written) = off_core(ctx, key, "writeStdin", move || written_to(pipe, &data))?;
        written.map_err(|err| failed("writeStdin", &path, &err))?;
        if let Ok(child) = child_of(ctx, key, "writeStdin") {
            child.stdin = Some(pipe);
        }
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `$handle->wait(): Core\Process\Result` — the child's status, and
    /// whatever neither read had already taken.
    ///
    /// The drain is not optional and is why this is more than a `wait` call: a
    /// child blocked writing into a pipe nobody is reading never exits, so a
    /// member that only waited would hang on exactly the program that streamed
    /// one stream and forgot the other. [`drain`]'s two readers, for its reason,
    /// and [`nvs_runtime::Ctx::intake_bound`] is the ceiling both are held to —
    /// `rule:core-classes/process-run`'s, since what this answers is a capture.
    ///
    /// This is also the join `rule:observability/spawn-is-its-own-event` closes
    /// the child's event at, which is why the event travels in the
    /// [`nvs_runtime::HeldChild`] rather than in the handle the program holds.
    fn nvs_core_process_handle_wait(ctx, args: [1]) {
        let (key, path) = handle_of(args[0], "wait")?;
        let capture = Capture::of(ctx);
        let child = live_child(ctx, key, "wait")?;
        if let Some(answer) = child.answered.as_mut() {
            child.settled = true;
            let stdout = rest_of(&mut answer.stdout);
            let stderr = rest_of(&mut answer.stderr);
            let exit_code = answer.exit_code;
            return Ok(crate::instance::build(
                &RESULT,
                [
                    Value::int(exit_code),
                    Value::bytes(NvsStr::new(&stdout)),
                    Value::bytes(NvsStr::new(&stderr)),
                ],
            ));
        }
        let Some(mut held) = ctx.take_spawned_child(key) else {
            return Err(not_this_tasks("wait"));
        };
        // The program called `wait()`, so the end of the program does not
        // report this child — `nvs_runtime::Ctx::end_abandoned_children`.
        held.settled = true;
        let open = held.spawn_event.take();
        let (held, drained) = nvs_host::blocking::run(move || {
            nvs_host::blocking::outside_the_bound();
            let mut held = held;
            drop(held.stdin.take());
            let out = held.stdout.take();
            let err = held.stderr.take();
            let until = held.deadline;
            let drained = drain(&mut held, out, err, capture, until);
            (held, drained)
        });
        ctx.restore_spawned_child(key, held);
        if let Some(open) = open {
            // A child process reports no wall time of its own, so the join
            // carries the parent-observed wall and no split. It is closed
            // before the refusals below, since a wait that throws on what the
            // child wrote, or on its timeout, has still joined it. Its outcome is the
            // program's file name, never its directory or an argument, and the exit code
            // where the child ended.
            let outcome = nvs_runtime::spool::Outcome {
                command: path
                    .as_text()
                    .and_then(|path| std::path::Path::new(path).file_name())
                    .map(|name| name.to_string_lossy().into_owned()),
                exit: match &drained {
                    Ok(Some(output)) => Some(i64::from(output.status.code().unwrap_or(SIGNALLED))),
                    _ => None,
                },
                ..nvs_runtime::spool::Outcome::default()
            };
            ctx.close_spawn_with(open, None, outcome);
        }

        let Output {
            status,
            stdout,
            stderr,
        } = match drained.map_err(|err| {
            refused_capture(ctx, SPAWN_MEMBER, &err).unwrap_or_else(|| failed("wait", &path, &err))
        })? {
            Some(output) => output,
            None => return Err(timed_out(&format!("{HANDLE_NAME}::wait"))),
        };
        let taken = stdout.len() + stderr.len();
        if let Some(over) = ctx.intake_breach(SPAWN_MEMBER, taken) {
            return Err(over);
        }
        copy_affordable(ctx, SPAWN_MEMBER, taken)?;
        Ok(crate::instance::build(
            &RESULT,
            [
                Value::int(i64::from(status.code().unwrap_or(SIGNALLED))),
                Value::bytes(NvsStr::new(&stdout)),
                Value::bytes(NvsStr::new(&stderr)),
            ],
        ))
    }
}

nvs_runtime::nvs_helper! {
    /// `$handle->kill(): void` — the child ended now, and nothing said about a
    /// child that had already ended.
    fn nvs_core_process_handle_kill(ctx, args: [1]) {
        let (key, path) = handle_of(args[0], "kill")?;
        child_of(ctx, key, "kill")?
            .kill()
            .map_err(|err| failed("kill", &path, &err))?;
        Ok(Value::null())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use nvs_host::blocking::pool_size;
    use nvs_host::reactor::install;
    use nvs_host::{Reactor, Scheduler, run_until_idle};
    use nvs_runtime::{
        Ctx, DebugFlags, Fault, NvsArray, NvsStr, OwnedValue, TaskRoot, ThrownClass, TraceKind,
        Value,
    };

    use crate::tests::granting;

    use crate::registry;

    use super::{
        CHUNK, CLASS, Capture, CoreTy, Duration, EXIT_CODE_SLOT, HANDLE, HANDLE_NAME, Instant,
        Path, RESULT, RESULT_NAME, RUN_MEMBER, Read, STDERR_SLOT, chunk_of, wait_off_core,
    };

    /// The two readers of one child share one room. A read that fits returns every byte, a read
    /// whose buffer would grow past the room stops with `CaptureRefused` and names what the pair
    /// would have held, and a read after the wait was abandoned returns nothing.
    #[test]
    fn a_capture_stops_at_the_room_its_two_readers_share() {
        use super::{CaptureRefused, Shared, read_capped};
        use std::sync::atomic::{AtomicBool, AtomicUsize};

        let shared = |room: usize| Shared {
            left: AtomicUsize::new(room),
            room,
            abandoned: AtomicBool::new(false),
        };
        let input = vec![b'x'; 256 * 1024];

        let roomy = shared(1024 * 1024);
        let read = read_capped(&input[..], u64::MAX, &roomy).expect("256 KiB fit in 1 MiB");
        assert_eq!(read.len(), input.len());

        let tight = shared(64 * 1024);
        let refused = read_capped(&input[..], u64::MAX, &tight)
            .expect_err("256 KiB do not fit in a 64 KiB room");
        let why = refused
            .get_ref()
            .and_then(|why| why.downcast_ref::<CaptureRefused>())
            .expect("a refusal by the room, not a failed read");
        assert!(why.wanted > 64 * 1024, "{why}");

        let bounded = read_capped(&input[..], 1000, &shared(1024 * 1024)).expect("a bound of 1000");
        assert_eq!(bounded.len(), 1000, "each stream stops at its bound");

        let abandoned = shared(1024 * 1024);
        abandoned
            .abandoned
            .store(true, std::sync::atomic::Ordering::Release);
        let read = read_capped(&input[..], u64::MAX, &abandoned).expect("an abandoned read");
        assert!(read.is_empty(), "an abandoned reader keeps nothing");
    }

    /// [`chunk_of`] reuses one buffer per thread, so each read returns exactly
    /// the bytes that read produced: a short read after a long one carries
    /// nothing from the long one, and a read of more than [`CHUNK`] bytes stops
    /// at `CHUNK`.
    #[test]
    fn a_chunk_is_exactly_what_its_own_read_returned() {
        let long = vec![b'L'; CHUNK + 10];
        let (rest, first) = chunk_of(&long[..]);
        assert_eq!(first.expect("a slice reads").len(), CHUNK);
        assert_eq!(rest.len(), 10);

        let (_, second) = chunk_of(&b"hi"[..]);
        assert_eq!(second.expect("a slice reads"), b"hi");

        let (_, ended) = chunk_of(&b""[..]);
        assert!(ended.expect("a slice reads").is_empty());
    }

    /// The five spellings a port of PHP's shell family would reach for. None of them is a member
    /// of this class, because [`super::nvs_core_process_run`] is all five: they differ only in
    /// what they do with the output, and this module's own docs own that reading.
    const SHELL_SPELLINGS: &[&str] = &["exec", "system", "shellExec", "passthru", "backtick"];

    /// Whether a parameter is somewhere a command line could be written — every spelling of
    /// `string` a row here uses, since [`CoreTy::Str`], [`CoreTy::Text`], [`CoreTy::Path`] and
    /// [`CoreTy::Program`] differ in classification and marks and not in what a caller can put
    /// in one.
    fn is_text(ty: CoreTy) -> bool {
        matches!(
            ty,
            CoreTy::Str | CoreTy::Text(_) | CoreTy::Path(_) | CoreTy::Program(_)
        )
    }

    /// `rule:core-classes/process-run`, asserted over the whole roster rather than off `run`'s signature: **no member
    /// of this class takes a command line**, and what proves it is that every member naming a
    /// program carries exactly one text parameter — the name — with its arguments in an
    /// `array<string>` beside it. A `spawn` that arrived later with a second text parameter, or
    /// with no argv at all, fails here while still looking reasonable on its own line.
    #[test]
    fn there_is_no_shell_string_form_of_run_or_spawn() {
        let mut starters = 0usize;
        for method in CLASS.methods.iter().chain(CLASS.instance) {
            assert!(
                !SHELL_SPELLINGS.contains(&method.name),
                "`{}` is one of PHP's shell entry points, and this class has one member for all \
                 five: {}",
                method.name,
                RUN_MEMBER
            );
            let texts = method.params.iter().filter(|ty| is_text(**ty)).count();
            if texts == 0 {
                continue;
            }
            starters += 1;
            assert_eq!(
                texts, 1,
                "`{}` takes {texts} `string` parameters: a member that names a program takes the \
                 name and nothing else as text, or the second one is a command line by another \
                 route",
                method.name
            );
            let argvs = method
                .params
                .iter()
                .filter(|ty| matches!(**ty, CoreTy::Array(element) if is_text(*element)))
                .count();
            assert_eq!(
                argvs, 1,
                "`{}` names a program and takes no `array<string>` of arguments, so its caller has \
                 nowhere to put them but inside the name — `rule:core-classes/process-run`",
                method.name
            );
        }
        assert!(
            starters >= 1,
            "the sweep asserted nothing: this class has no member that starts a program at all"
        );
        assert!(
            RESULT.methods.is_empty() && RESULT.instance.iter().all(|m| m.params.is_empty()),
            "a result is read, never re-run: no member of it takes an argument, let alone a \
             command line"
        );
    }

    /// `rule:core-classes/process-spawn`, asserted off the registry rather than off a run: the
    /// member exists, it answers the handle, and the handle carries the five members the rule
    /// names. A `spawn` that landed answering a `Core\Process\Result` — which compiles, and which
    /// every other test in this module would still pass — is the mistake this is written against,
    /// since a member that waited would be `run` under a second name.
    #[test]
    fn process_spawn_is_a_registered_member() {
        let spawn = CLASS
            .methods
            .iter()
            .find(|method| method.name == "spawn")
            .expect("`Core\\Process` registers `spawn` beside `run`");
        assert!(
            matches!(spawn.return_ty, CoreTy::Instance(named) if named == HANDLE_NAME),
            "`spawn` answers {:?} rather than a handle, so nothing it started can be read from \
             until it has finished — which is `run`",
            spawn.return_ty
        );
        assert_eq!(
            spawn.names, CLASS.methods[0].names,
            "`spawn` and `run` take the same two things under the same two names, or one of them \
             has grown a shape the other has not"
        );
        assert!(
            registry::CLASSES
                .iter()
                .any(|class| class.name == HANDLE_NAME),
            "{HANDLE_NAME} is what `spawn` answers and is not on the roster, so the checker \
             cannot resolve a call on one — `every_instance_type_names_a_registered_class`"
        );

        for named in ["readStdout", "readStderr", "writeStdin", "wait", "kill"] {
            assert!(
                HANDLE.instance.iter().any(|method| method.name == named),
                "`{named}` is one of the five members `rule:core-classes/process-spawn` writes on \
                 a handle, and this class has no such member"
            );
        }
        assert!(
            HANDLE.methods.is_empty(),
            "a handle is only ever received from a `spawn`, so it has no static member"
        );
        let waits = HANDLE
            .instance
            .iter()
            .find(|method| method.name == "wait")
            .expect("the roster above holds `wait`");
        assert!(
            matches!(waits.return_ty, CoreTy::Instance(named) if named == RESULT_NAME),
            "a handle's `wait` answers what a completed `run` answers, or the two members describe \
             one child two ways"
        );
    }

    /// The long-running child two of the cases below need, named the way the test harness names
    /// it. Not a path a program can take: this suite's own binary is the one program every
    /// platform it runs on is certain to have, and [`a_child_that_runs_until_it_is_killed`] is the
    /// argument that makes it outlast the case acting on it.
    const SLEEPER: &[&str] = &[
        "--exact",
        "process::tests::a_child_that_runs_until_it_is_killed",
        "--ignored",
        "--nocapture",
    ];

    /// Not a case. It is the **child** [`SLEEPER`] starts, and `#[ignore]` is what keeps an
    /// ordinary run from sitting here: the two cases that need a process which is still running
    /// when they act on it reach this one by name.
    #[test]
    #[ignore = "started by name as the child two of this module's cases need, never run alone"]
    fn a_child_that_runs_until_it_is_killed() {
        std::thread::sleep(std::time::Duration::from_secs(30));
    }

    /// `Core\Process::spawn(<this test binary>, <argv>)` on `ctx`, answering the handle it built
    /// and releasing the two arguments it was built from.
    fn spawn_on(ctx: &mut Ctx, argv: &[&str]) -> Value {
        spawn_with(ctx, argv, [Value::null(), Value::null(), Value::null()])
            .expect("`exec = true` admits this suite's own binary")
    }

    /// [`spawn_on`] with the three option arguments `workingDirectory`, `env` and `timeout` as given, answering
    /// the handle or the message of what the member threw. The options are released with the rest.
    fn spawn_with(ctx: &mut Ctx, argv: &[&str], options: [Value; 3]) -> Result<Value, String> {
        let me = std::env::current_exe().expect("a test binary knows its own path");
        let program = me.to_str().expect("this suite is built under a UTF-8 path");
        let mut array = NvsArray::new();
        for one in argv {
            array.append(Value::text(one));
        }
        #[expect(
            unsafe_code,
            reason = "the caller hands over the three options it built"
        )]
        let [cwd, env, timeout] = options.map(|option| unsafe { OwnedValue::from_raw(option) });
        // The handle carries a reference of its own to the path, so every argument is dropped
        // once the call returns.
        let args = [
            OwnedValue::text(program),
            OwnedValue::from(array),
            cwd,
            env,
            timeout,
        ];
        let answered = nvs_runtime::call(
            super::nvs_core_process_spawn::HELPER,
            ctx,
            &args.each_ref().map(OwnedValue::get),
        )
        .map_err(|_| thrown(ctx));
        drop(args);
        answered
    }

    /// The exit status out of a `Core\Process\Result` the way a program reads it, so that a case
    /// asserting a status is asserting what `$result->exitCode()` would answer.
    fn status_of(result: Value) -> i64 {
        let object = crate::instance::receiver(result, &RESULT, "exitCode")
            .expect("a `wait` answers a result and nothing else");
        crate::instance::slot(object, EXIT_CODE_SLOT)
            .as_int()
            .expect("the first slot of a result is its status")
    }

    /// `rule:core-classes/process-spawn`'s "every read suspends the calling coroutine exactly as
    /// `run`'s wait does", in the same two observable ways
    /// [`a_process_wait_suspends_its_coroutine_through_the_blocking_pool`] reads that claim off a
    /// wait — and this is the half that member cannot cover, because a read happens while the
    /// child is still running and a wait happens only once it is not.
    ///
    /// The neighbour is what makes the first half an assertion rather than a hope: a read that
    /// held the core would answer the same octets and finish both tasks, and only the *order*
    /// tells the two apart. The child is [`a_child_that_writes_once_its_gate_exists`], which writes
    /// nothing until the neighbour has made its gate file, so the read can only end after the
    /// neighbour ran. A child that wrote by itself raced the read on a loaded runner: when its
    /// output was there before the task parked, the read never handed the core back.
    // covers: Core\Process::spawn
    // covers: Core\Process\Handle::readStderr
    #[cfg_attr(
        miri,
        ignore = "a guard page needs `mprotect`, which Miri does not emulate"
    )]
    #[test]
    fn a_spawned_childs_reads_suspend_the_coroutine_and_free_the_core() {
        let mut sched = Scheduler::new();
        let _installed = install(Reactor::new().expect("the OS refused a poll"));
        assert_eq!(
            pool_size().0,
            0,
            "this thread's pool had already started threads, so the count below proves nothing"
        );
        let dir = nvs_repo::scratch("process-read-gate");
        let gate = dir.join("open");
        let gate_text = gate
            .to_str()
            .expect("the scratch folder is under a UTF-8 path")
            .to_owned();

        let order = Rc::new(RefCell::new(Vec::new()));
        let reader = Rc::clone(&order);
        let child_wrote = Rc::new(RefCell::new(String::new()));
        let stderr_text = Rc::clone(&child_wrote);
        let mut granted = Ctx::buffered();
        granted.set_config(granting("[capabilities.process]\nexec = true\n"));
        sched.spawn(granted, TaskRoot::Worker, move |ctx| {
            let profile = std::env::var("LLVM_PROFILE_FILE").ok();
            let mut pairs = vec![("NVS_GATE", gate_text.as_str())];
            if let Some(profile) = profile.as_deref() {
                pairs.push(("LLVM_PROFILE_FILE", profile));
            }
            #[expect(unsafe_code, reason = "this scope owns the handle `spawn` built")]
            let handle = unsafe {
                OwnedValue::from_raw(
                    spawn_with(
                        ctx,
                        GATED,
                        [Value::null(), env_value(&pairs), Value::null()],
                    )
                    .expect("`exec = true` admits this suite's own binary"),
                )
            };
            // The child's runtime may write to standard error before its gate opens, so a first
            // chunk can end early. The read that ends with `gate-open` is the one that waited.
            let mut seen = Vec::new();
            while !seen.windows(10).any(|w| w == b"gate-open\n") {
                #[expect(
                    unsafe_code,
                    reason = "the member hands back a reference of its own for the chunk"
                )]
                let chunk = unsafe {
                    OwnedValue::from_raw(
                        nvs_runtime::call(
                            super::nvs_core_process_handle_read_stderr::HELPER,
                            ctx,
                            &[handle.get()],
                        )
                        .expect("the child wrote once its gate existed"),
                    )
                };
                let octets = chunk.get().as_bytes().map(<[u8]>::to_vec);
                drop(chunk);
                match octets {
                    Some(octets) if !octets.is_empty() => seen.extend_from_slice(&octets),
                    _ => break,
                }
            }
            drop(handle);
            *stderr_text.borrow_mut() = String::from_utf8_lossy(&seen).into_owned();
            reader.borrow_mut().push("read");
        });
        let neighbour = Rc::clone(&order);
        sched.spawn(Ctx::buffered(), TaskRoot::Worker, move |_ctx| {
            neighbour.borrow_mut().push("neighbour");
            std::fs::write(&gate, b"").expect("the scratch folder is writable");
        });

        let report = run_until_idle(&mut sched).expect("the loop failed");
        assert_eq!(report.finished, 2, "a task never came back off the pool");
        assert!(
            child_wrote.borrow().contains("gate-open\n"),
            "the child's standard error ended without its line: {:?}",
            child_wrote.borrow()
        );
        assert_eq!(
            *order.borrow(),
            ["neighbour", "read"],
            "the read held the core instead of handing it back; the child wrote {:?}",
            child_wrote.borrow()
        );
        assert!(
            pool_size().0 >= 1,
            "the read ran on the worker: this thread's blocking pool never started a thread"
        );
        drop(dir);
    }

    /// Not a case. It is the **child** [`GATED`] starts: it waits until the file `NVS_GATE` names
    /// exists, then writes one line to standard error, for
    /// [`a_child_that_reports_its_folder_and_environment`]'s reason. It checks for the file once a
    /// millisecond and gives up after a minute, so a parent that died leaves no process behind.
    /// Never run alone, for [`a_child_that_runs_until_it_is_killed`]'s reason.
    #[test]
    #[ignore = "started by name as the child a case needs, never run alone"]
    fn a_child_that_writes_once_its_gate_exists() {
        let gate = std::env::var_os("NVS_GATE").expect("the parent names the gate file");
        let until = Instant::now() + Duration::from_secs(60);
        while !Path::new(&gate).exists() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(1));
        }
        std::io::Write::write_all(&mut std::io::stderr().lock(), b"gate-open\n")
            .expect("the parent's pipe is writable");
    }

    /// The argv that starts [`a_child_that_writes_once_its_gate_exists`].
    const GATED: &[&str] = &[
        "--exact",
        "process::tests::a_child_that_writes_once_its_gate_exists",
        "--ignored",
        "--nocapture",
    ];

    /// `rule:core-classes/process-spawn`'s two output streams, read apart: what a child writes to
    /// its standard error comes out of `readStderr` and never out of `readStdout`, and the stream
    /// answers `null` at its end and on every read after it.
    ///
    /// The child is this test binary handed a flag it does not know, which the test harness answers
    /// with a complaint on standard error, nothing on standard output, and a failing status — on
    /// every platform the suite runs on. Reading the empty stream to its end first is what makes the
    /// separation an assertion: a member that read both through one pipe would answer the complaint
    /// there.
    // covers: Core\Process\Handle::readStderr
    #[cfg_attr(miri, ignore = "starts a process, which Miri cannot do")]
    #[test]
    fn a_spawned_childs_error_output_is_read_apart_from_its_output() {
        let mut ctx = Ctx::buffered();
        ctx.set_config(granting("[capabilities.process]\nexec = true\n"));
        #[expect(unsafe_code, reason = "this scope owns the handle `spawn` built")]
        let handle =
            unsafe { OwnedValue::from_raw(spawn_on(&mut ctx, &["--no-such-flag-for-this-case"])) };

        let read_all = |ctx: &mut Ctx, member: nvs_runtime::Helper| -> Vec<u8> {
            let mut octets = Vec::new();
            loop {
                #[expect(
                    unsafe_code,
                    reason = "the member hands back a reference of its own for each chunk"
                )]
                let chunk = unsafe {
                    OwnedValue::from_raw(
                        nvs_runtime::call(member, ctx, &[handle.get()])
                            .expect("a child's stream is readable"),
                    )
                };
                let Some(part) = chunk.get().as_bytes().map(<[u8]>::to_vec) else {
                    break;
                };
                drop(chunk);
                octets.extend(part);
            }
            octets
        };
        let out = read_all(&mut ctx, super::nvs_core_process_handle_read_stdout::HELPER);
        let err = read_all(&mut ctx, super::nvs_core_process_handle_read_stderr::HELPER);
        assert!(
            out.is_empty(),
            "the complaint came out of `readStdout`: {:?}",
            String::from_utf8_lossy(&out)
        );
        assert!(
            String::from_utf8_lossy(&err).contains("no-such-flag-for-this-case"),
            "`readStderr` did not answer the complaint naming the flag: {:?}",
            String::from_utf8_lossy(&err)
        );
        let after = nvs_runtime::call(
            super::nvs_core_process_handle_read_stderr::HELPER,
            &mut ctx,
            &[handle.get()],
        )
        .expect("a read after the end answers rather than throwing");
        assert!(
            after.as_bytes().is_none(),
            "a read after the end answered a chunk"
        );

        #[expect(
            unsafe_code,
            reason = "this scope owns the result `wait` answered with"
        )]
        let result = unsafe {
            OwnedValue::from_raw(
                nvs_runtime::call(
                    super::nvs_core_process_handle_wait::HELPER,
                    &mut ctx,
                    &[handle.get()],
                )
                .expect("a child that ended is one to be waited for"),
            )
        };
        assert_ne!(
            status_of(result.get()),
            0,
            "the child accepted a flag it cannot know"
        );
        drop(result);
        drop(handle);
    }

    /// Not a case. It is the **child** [`ECHOER`] starts: it copies its standard input to its
    /// standard error until the input ends, and `#[ignore]` keeps an ordinary run from waiting
    /// here on an input nobody closes. Standard error rather than output, because the test
    /// harness writes its own lines to output and `rule:ide/stdout-belongs-to-the-protocol`
    /// allows no crate under the language server to write there.
    #[test]
    #[ignore = "started by name as the child a case needs, never run alone"]
    fn a_child_that_echoes_its_input() {
        std::io::copy(&mut std::io::stdin().lock(), &mut std::io::stderr().lock())
            .expect("the parent's pipe is readable and writable");
    }

    /// The argv that makes this suite's own binary run [`a_child_that_echoes_its_input`], for
    /// [`SLEEPER`]'s reason.
    const ECHOER: &[&str] = &[
        "--exact",
        "process::tests::a_child_that_echoes_its_input",
        "--ignored",
        "--nocapture",
    ];

    /// `rule:core-classes/process-spawn`'s `writeStdin`: two writes reach the child in order, the
    /// input stays open between them, and `wait` is what closes it. The child copies its input to
    /// its error output until the input ends, so a `wait` that did not close the input would hang
    /// here, and a write that replaced the one before it would lose the first word.
    ///
    /// A write after `wait` is the other half: the input is closed by then, so the write throws
    /// rather than answering as though the child had taken it.
    // covers: Core\Process\Handle::writeStdin
    // covers: Core\Process\Handle::wait
    #[cfg_attr(miri, ignore = "starts a process, which Miri cannot do")]
    #[test]
    fn two_writes_reach_a_spawned_child_and_wait_closes_its_input() {
        let mut ctx = Ctx::buffered();
        ctx.set_config(granting("[capabilities.process]\nexec = true\n"));
        #[expect(unsafe_code, reason = "this scope owns the handle `spawn` built")]
        let handle = unsafe { OwnedValue::from_raw(spawn_on(&mut ctx, ECHOER)) };

        for word in ["first-word-of-this-case ", "second-word-of-this-case"] {
            let data = OwnedValue::bytes(NvsStr::new(word.as_bytes()));
            nvs_runtime::call(
                super::nvs_core_process_handle_write_stdin::HELPER,
                &mut ctx,
                &[handle.get(), data.get()],
            )
            .expect("a child reading its input takes a write");
            drop(data);
        }
        #[expect(
            unsafe_code,
            reason = "this scope owns the result `wait` answered with"
        )]
        let result = unsafe {
            OwnedValue::from_raw(
                nvs_runtime::call(
                    super::nvs_core_process_handle_wait::HELPER,
                    &mut ctx,
                    &[handle.get()],
                )
                .expect("a child whose input ended is one to be waited for"),
            )
        };
        let object = crate::instance::receiver(result.get(), &RESULT, "stderr")
            .expect("a `wait` answers a result and nothing else");
        let out = crate::instance::slot(object, STDERR_SLOT)
            .as_bytes()
            .map(|octets| String::from_utf8_lossy(octets).into_owned())
            .expect("a result's third slot is its captured error output");
        assert!(
            out.contains("first-word-of-this-case second-word-of-this-case"),
            "the child did not echo both writes, in order: {out:?}"
        );
        assert_eq!(status_of(result.get()), 0, "the echoing child failed");

        let late = OwnedValue::bytes(NvsStr::new(b"too late"));
        let refused = nvs_runtime::call(
            super::nvs_core_process_handle_write_stdin::HELPER,
            &mut ctx,
            &[handle.get(), late.get()],
        );
        assert!(
            refused.is_err(),
            "a write after `wait` answered as though a closed input took it"
        );
        let _ = ctx.take_pending();
        drop(late);
        drop(result);
        drop(handle);
    }

    /// The bytes of a `writeStdin` are copied for the thread that writes them. The copy is asked
    /// for before it is made. The child runs no test and exits, so a write that is made anyway
    /// ends with a closed pipe and the test never waits on it.
    // covers: Core\Process\Handle::writeStdin
    #[cfg_attr(miri, ignore = "starts a process, which Miri cannot do")]
    #[test]
    fn a_write_to_a_child_stops_at_the_memory_limit_before_it_is_copied() {
        const LIMIT: usize = 4 << 20;

        let data = OwnedValue::bytes(NvsStr::new(&vec![b'a'; 8 << 20]));
        let mut ctx = Ctx::buffered();
        ctx.set_config(granting("[capabilities.process]\nexec = true\n"));
        #[expect(unsafe_code, reason = "this scope owns the handle `spawn` built")]
        let handle =
            unsafe { OwnedValue::from_raw(spawn_on(&mut ctx, &["--exact", "no-such-test"])) };
        ctx.set_memory_limit(LIMIT);
        let written = nvs_runtime::call(
            super::nvs_core_process_handle_write_stdin::HELPER,
            &mut ctx,
            &[handle.get(), data.get()],
        );
        let past = ctx.memory_peak().saturating_sub(LIMIT);
        assert!(written.is_err(), "a copy past the limit was made");
        assert!(past < 256 << 10, "bytes past the limit: {past}");
        drop(handle);
    }

    /// A result's three members read its three slots, and a second round reads the same values:
    /// `stdout` and `stderr` answer a reference of their own, so releasing an answer leaves the
    /// result's capture intact. The output is not UTF-8, because a child's output need not be.
    // covers: Core\Process\Result::exitCode
    // covers: Core\Process\Result::stdout
    // covers: Core\Process\Result::stderr
    #[test]
    fn a_results_members_read_its_slots_and_each_capture_outlives_a_released_answer() {
        let mut ctx = Ctx::buffered();
        #[expect(unsafe_code, reason = "this scope owns the result it built")]
        let result = unsafe {
            OwnedValue::from_raw(crate::instance::build(
                &RESULT,
                [
                    Value::int(3),
                    Value::bytes(NvsStr::new(b"out\xff")),
                    Value::bytes(NvsStr::new(b"err")),
                ],
            ))
        };
        let captures: [(nvs_runtime::Helper, &[u8]); 2] = [
            (super::nvs_core_process_result_stdout::HELPER, b"out\xff"),
            (super::nvs_core_process_result_stderr::HELPER, b"err"),
        ];
        for _ in 0..2 {
            let code = nvs_runtime::call(
                super::nvs_core_process_result_exit_code::HELPER,
                &mut ctx,
                &[result.get()],
            )
            .expect("a result's status is a slot read");
            assert_eq!(code.as_int(), Some(3), "`exitCode` answered another status");
            for (member, want) in captures {
                #[expect(
                    unsafe_code,
                    reason = "`captured` retained the slot, so this scope owns the answer"
                )]
                let answered = unsafe {
                    OwnedValue::from_raw(
                        nvs_runtime::call(member, &mut ctx, &[result.get()])
                            .expect("a result's capture is a slot read"),
                    )
                };
                assert_eq!(
                    answered.get().as_bytes(),
                    Some(want),
                    "a capture changed between reads"
                );
                drop(answered);
            }
        }
        drop(result);
    }

    /// `rule:core-classes/process-spawn`'s `kill` and `wait`, asserted together because neither is
    /// worth anything alone: a `kill` that signalled nothing would still leave `wait` answering a
    /// status, and a `wait` that never reaped would still let a killed child look ended.
    ///
    /// The status is compared against `0` rather than named. A signal has no exit code on the
    /// platforms that have signals, so [`SIGNALLED`] is the answer there and the number the system
    /// chose is the answer elsewhere; what is common to both — and what a caller asks — is that a
    /// child somebody ended is not one that finished its work.
    // covers: Core\Process\Handle::kill
    #[cfg_attr(miri, ignore = "starts a process, which Miri cannot do")]
    #[test]
    fn killing_a_spawned_child_ends_it_and_wait_answers_its_status() {
        let mut ctx = Ctx::buffered();
        ctx.set_config(granting("[capabilities.process]\nexec = true\n"));
        #[expect(unsafe_code, reason = "this scope owns the handle `spawn` built")]
        let handle = unsafe { OwnedValue::from_raw(spawn_on(&mut ctx, SLEEPER)) };

        nvs_runtime::call(
            super::nvs_core_process_handle_kill::HELPER,
            &mut ctx,
            &[handle.get()],
        )
        .expect("a live child is one the operating system will end");
        assert!(
            ctx.take_pending().is_none(),
            "a `kill` of a child that is running refused"
        );
        #[expect(
            unsafe_code,
            reason = "this scope owns the result `wait` answered with"
        )]
        let result = unsafe {
            OwnedValue::from_raw(
                nvs_runtime::call(
                    super::nvs_core_process_handle_wait::HELPER,
                    &mut ctx,
                    &[handle.get()],
                )
                .expect("a killed child is still one to be waited for"),
            )
        };
        assert_ne!(
            status_of(result.get()),
            0,
            "the child answered the status of a program that ran to its own end, so either the \
             kill reached nothing or the wait reaped something else"
        );

        drop(result);
        drop(handle);
    }

    /// `rule:observability/four-kinds-become-a-span`'s `spawn`, over the member that starts a child
    /// process: one event for the spawn, and one that reads as joined once the `wait` joining the
    /// child has answered.
    ///
    /// Counted off the whole trace rather than read at an index, which is what makes this an
    /// assertion about the member rather than about the test's own arithmetic: a member that filed
    /// its event twice — once where the child starts and once where it is joined — prints
    /// plausibly at index zero and fails here.
    #[cfg_attr(miri, ignore = "starts a process, which Miri cannot do")]
    #[test]
    fn a_spawn_produces_exactly_one_span() {
        let mut ctx = Ctx::buffered();
        ctx.set_config(granting("[capabilities.process]\nexec = true\n"));
        ctx.set_debug_flags(DebugFlags::TRACE);
        #[expect(unsafe_code, reason = "this scope owns the handle `spawn` built")]
        let handle = unsafe { OwnedValue::from_raw(spawn_on(&mut ctx, SLEEPER)) };
        nvs_runtime::call(
            super::nvs_core_process_handle_kill::HELPER,
            &mut ctx,
            &[handle.get()],
        )
        .expect("a live child is one the operating system will end");
        #[expect(
            unsafe_code,
            reason = "this scope owns the result `wait` answered with"
        )]
        let result = unsafe {
            OwnedValue::from_raw(
                nvs_runtime::call(
                    super::nvs_core_process_handle_wait::HELPER,
                    &mut ctx,
                    &[handle.get()],
                )
                .expect("a killed child is still one to be waited for"),
            )
        };

        let spans: Vec<&str> = ctx
            .trace()
            .iter()
            .filter(|event| event.kind == TraceKind::Spawn)
            .map(|event| event.callee.as_str())
            .collect();
        assert_eq!(
            spans.len(),
            1,
            "a spawn and the wait that joined it are one event, and the request recorded {spans:?}"
        );
        assert!(
            spans[0].starts_with(r"Core\Process::spawn"),
            "the event does not name the form that filed it: {}",
            spans[0]
        );
        assert!(
            !spans[0].ends_with("unjoined"),
            "a child that has been reaped is a child whose event has been closed: {}",
            spans[0]
        );

        drop(result);
        drop(handle);
    }

    /// `rule:core-classes/process-spawn`'s "one still running then is killed and reaped",
    /// which is the half of the rule no program can observe and every operator eventually does.
    ///
    /// The observation is the child's own output pipe, taken out of the table before the context
    /// goes: this end stays open, and the write end is the child's alone, so the read below
    /// reaches its end exactly when the child does. A child that survived would leave it open for
    /// the thirty seconds [`a_child_that_runs_until_it_is_killed`] sleeps, which is why the wait
    /// here is bounded rather than a `join` — a failure has to report, not hang.
    #[cfg_attr(miri, ignore = "starts a process, which Miri cannot do")]
    #[test]
    fn a_spawned_child_is_killed_when_its_task_ends() {
        let mut ctx = Ctx::buffered();
        ctx.set_config(granting("[capabilities.process]\nexec = true\n"));
        #[expect(
            unsafe_code,
            reason = "this scope owns the handle `spawn` built, and the child itself is \
                      the context's rather than the handle's"
        )]
        let handle = unsafe { OwnedValue::from_raw(spawn_on(&mut ctx, SLEEPER)) };
        let (key, _path) =
            super::handle_of(handle.get(), "test").expect("`spawn` answered a handle");
        assert_eq!(
            ctx.spawned_children(),
            1,
            "the child was never filed against the task, so there is nothing for its end to kill"
        );
        let pipe = ctx
            .spawned_child_mut(key)
            .expect("the child is this context's")
            .stdout
            .take()
            .expect("the door pipes all three of a child's streams");
        drop(handle);

        let (done, ended) = crossbeam_channel::unbounded();
        std::thread::spawn(move || {
            let mut sink = Vec::new();
            let mut pipe = pipe;
            let _ = pipe.read_to_end(&mut sink);
            let _ = done.send(());
        });

        drop(ctx);
        ended
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect(
                "the child outlived the task that spawned it: its output pipe never reached its \
                 end, so something is still running that nothing is charged for",
            );
    }

    /// The child's output pipe, taken out of the table so its end can be watched, and a channel
    /// that is told when that end is reached — the observation
    /// [`a_spawned_child_is_killed_when_its_task_ends`] makes, for a child still in the table.
    fn watch_stdout(ctx: &mut Ctx, handle: Value) -> crossbeam_channel::Receiver<()> {
        let (key, _path) = super::handle_of(handle, "test").expect("`spawn` answered a handle");
        let pipe = ctx
            .spawned_child_mut(key)
            .expect("the child is this context's")
            .stdout
            .take()
            .expect("the door pipes all three of a child's streams");
        let (done, ended) = crossbeam_channel::unbounded();
        std::thread::spawn(move || {
            let mut sink = Vec::new();
            let mut pipe = pipe;
            let _ = pipe.read_to_end(&mut sink);
            let _ = done.send(());
        });
        ended
    }

    /// `rule:core-classes/process-spawn`'s error, on a context answering a request, which is
    /// where a request under `nvs serve` ends: a child still running that the program never
    /// waited for or killed is stopped, and the request's log gets one `error` record stamped
    /// with that request's id and naming the program. Nothing is reported twice.
    #[cfg_attr(miri, ignore = "starts a process, which Miri cannot do")]
    #[test]
    fn a_child_left_running_is_stopped_and_logged_as_an_error_of_its_request() {
        let mut ctx = Ctx::buffered();
        ctx.set_config(granting("[capabilities.process]\nexec = true\n"));
        ctx.set_diagnostic_sink(nvs_runtime::OutputSink::Buffer(Vec::new()));
        ctx.set_inbound(nvs_runtime::Inbound::new("GET", "/jobs", ""));
        let request = ctx.trace_context().trace_id_hex();
        #[expect(
            unsafe_code,
            reason = "this scope owns the handle `spawn` built, and the child itself is \
                      the context's rather than the handle's"
        )]
        let handle = unsafe { OwnedValue::from_raw(spawn_on(&mut ctx, SLEEPER)) };
        let ended = watch_stdout(&mut ctx, handle.get());
        drop(handle);

        assert!(
            ctx.end_abandoned_children(),
            "a child the program never waited for or killed was still running, and nothing was \
             reported"
        );
        ended
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("the child was reported but is still running");
        let line = String::from_utf8(
            ctx.take_buffered_diagnostic()
                .expect("a buffered channel hands its bytes back"),
        )
        .expect("a JSON Lines line is text");
        let doc: serde_json::Value =
            serde_json::from_str(line.trim_end()).expect("the floor writes one JSON object");
        let me = std::env::current_exe().expect("a test binary knows its own path");
        assert_eq!(doc["level"].as_str(), Some("error"), "{line}");
        assert_eq!(
            doc["request_id"].as_str(),
            Some(request.as_str()),
            "the record is not the request's: {line}"
        );
        assert_eq!(doc["fields"]["program"].as_str(), me.to_str(), "{line}");
        assert!(
            doc["msg"]
                .as_str()
                .is_some_and(|msg| msg.contains("`wait()` or `kill()`")),
            "the message does not say what to call: {line}"
        );
        assert!(
            !ctx.end_abandoned_children(),
            "a child already stopped and reported was reported again"
        );
    }

    /// The other side of [`a_child_left_running_is_stopped_and_logged_as_an_error_of_its_request`]:
    /// a child the program killed and never waited for, one it waited for, and one that exited by
    /// itself are none of them an error, because the end of the program cut none of them off.
    #[cfg_attr(miri, ignore = "starts a process, which Miri cannot do")]
    #[test]
    fn a_killed_waited_or_finished_child_is_no_error_at_the_end() {
        let mut ctx = Ctx::buffered();
        ctx.set_config(granting("[capabilities.process]\nexec = true\n"));
        ctx.set_diagnostic_sink(nvs_runtime::OutputSink::Buffer(Vec::new()));
        let quick = &["--exact", "process::tests::no_test_has_this_name"];

        #[expect(unsafe_code, reason = "this scope owns the handle `spawn` built")]
        let killed = unsafe { OwnedValue::from_raw(spawn_on(&mut ctx, SLEEPER)) };
        nvs_runtime::call(
            super::nvs_core_process_handle_kill::HELPER,
            &mut ctx,
            &[killed.get()],
        )
        .expect("a live child is one the operating system will end");
        #[expect(unsafe_code, reason = "this scope owns the handle `spawn` built")]
        let waited = unsafe { OwnedValue::from_raw(spawn_on(&mut ctx, quick)) };
        #[expect(
            unsafe_code,
            reason = "this scope owns the result `wait` answered with"
        )]
        let result = unsafe {
            OwnedValue::from_raw(
                nvs_runtime::call(
                    super::nvs_core_process_handle_wait::HELPER,
                    &mut ctx,
                    &[waited.get()],
                )
                .expect("a child that ends by itself is one to be waited for"),
            )
        };
        #[expect(unsafe_code, reason = "this scope owns the handle `spawn` built")]
        let finished = unsafe { OwnedValue::from_raw(spawn_on(&mut ctx, quick)) };
        let ended = watch_stdout(&mut ctx, finished.get());
        ended
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("a child that runs no test ends by itself");
        // The end of the output comes a moment before the end of the process.
        std::thread::sleep(std::time::Duration::from_millis(500));

        assert!(
            !ctx.end_abandoned_children(),
            "a child the program settled, or one that ended by itself, was reported"
        );
        assert_eq!(
            ctx.take_buffered_diagnostic().as_deref(),
            Some(&[][..]),
            "nothing was cut off, so nothing is written"
        );
        drop(result);
        drop(killed);
        drop(waited);
        drop(finished);
    }

    /// `rule:core-classes/process-refuses-a-shell-target`, driven through the door [`super::nvs_core_process_run`] calls, on a context
    /// that grants everything — so a refusal here cannot be the capability denial wearing the same
    /// class. Both halves of the rule: the three kinds are refused **however they are spelled**,
    /// since the extension is lower-cased before it is matched, and the refusal names the kind in
    /// that one spelling regardless of how the target was written.
    #[cfg_attr(miri, ignore = "starts a process, which Miri cannot do")]
    #[test]
    fn a_windows_batch_or_powershell_target_is_refused() {
        let mut ctx = Ctx::buffered();
        ctx.set_config(granting("[capabilities.process]\nexec = true\n"));
        for (target, named) in [
            ("/srv/examples/process/say.bat", "bat"),
            ("/srv/examples/process/SAY.BAT", "bat"),
            ("/deploy/release.cmd", "cmd"),
            ("/deploy/RELEASE.CMD", "cmd"),
            ("/srv/build.ps1", "ps1"),
            ("/srv/BUILD.PS1", "ps1"),
            ("/srv/Build.Ps1", "ps1"),
        ] {
            let refused =
                nvs_runtime::capability::exec(&mut ctx, Path::new(target), &[], RUN_MEMBER)
                    .expect_err("a second command-line parser is not a target this API has");
            let Fault::Thrown(class, message) = refused else {
                panic!("the refusal is catchable, like every refusal this member writes");
            };
            assert_eq!(class, ThrownClass::Runtime);
            assert!(
                message.contains(&format!(".{named}")) && message.contains(RUN_MEMBER),
                "the refusal names the kind and the member, lower-cased however `{target}` was \
                 spelled: {message}"
            );
            assert!(
                !message.contains("process.exec"),
                "and is not the capability denial, which `exec = true` does not produce: {message}"
            );
        }

        // The control the sweep above cannot supply: under the same grant a target of any other
        // kind reaches the spawn, so the refusals are about the kind and not about the door being
        // shut. Nothing is at this path, so what comes back is the operating system's answer.
        let missing =
            nvs_runtime::capability::exec(&mut ctx, Path::new("/srv/say.bat.gz"), &[], RUN_MEMBER)
                .expect_err("nothing is at that path");
        let Fault::Thrown(class, message) = missing else {
            panic!("a failed spawn is catchable too — `rule:security/denial-is-a-runtime-error`");
        };
        assert_eq!(
            class,
            ThrownClass::Io,
            "a target that only looks like one of the three is started, and fails as the operating \
             system's problem: {message}"
        );
    }

    /// `Core\Process::run(<this test binary>, ["--list"])` under one `[limits] max_output`
    /// ceiling, answering what the member answered and releasing what it built.
    ///
    /// The child is the suite's own binary asked to list its cases, which is a real process
    /// writing several kilobytes on every platform the suite runs on, with nothing to build
    /// first — the same trick the wait's case uses for a child that writes nothing.
    fn list_under(program: &str, ceiling: &str) -> Result<(), String> {
        let mut ctx = Ctx::buffered();
        ctx.set_config(granting(&format!(
            "[capabilities.process]\nexec = true\n\n[limits]\nmax_output = \"{ceiling}\"\n"
        )));
        let mut argv = NvsArray::new();
        argv.append(Value::text("--list"));
        let args = [
            OwnedValue::text(program),
            OwnedValue::from(argv),
            OwnedValue::null(),
            OwnedValue::null(),
            OwnedValue::null(),
        ];
        let answered = nvs_runtime::call(
            super::nvs_core_process_run::HELPER,
            &mut ctx,
            &args.each_ref().map(OwnedValue::get),
        );
        let refusal = ctx.take_pending().map(std::borrow::Cow::into_owned);
        #[expect(
            unsafe_code,
            reason = "the member hands back a reference of its own on the path that succeeds"
        )]
        let answered = answered.map(|value| unsafe { OwnedValue::from_raw(value) });
        drop(args);
        drop(answered);
        refusal.map_or(Ok(()), Err)
    }

    /// `rule:core-classes/process-run`'s reuse of `[limits] max_output`, asserted **on both sides
    /// of the bound** over one child: the same listing is answered whole under a ceiling above it
    /// and refused under one below it, so a member that refused everything — or that had nothing
    /// to refuse — fails here while looking right on either half alone.
    ///
    /// What the control buys is the second half of "bounded rather than unbounded". A refusal
    /// alone proves only that a small number stops something; reading the child's real output
    /// first is what says the tight ceiling was crossed by a child that had more to write, and it
    /// is `wait_off_core` under `u64::MAX` — the no-ceiling spelling — that reads it.
    // covers: Core\Process::run
    #[cfg_attr(miri, ignore = "starts a process, which Miri cannot do")]
    #[test]
    fn a_child_whose_output_exceeds_limits_max_output_is_bounded_rather_than_unbounded() {
        let me = std::env::current_exe().expect("a test binary knows its own path");
        let program = me.to_str().expect("this suite is built under a UTF-8 path");

        let mut ctx = Ctx::buffered();
        ctx.set_config(granting("[capabilities.process]\nexec = true\n"));
        let child = nvs_runtime::capability::exec(&mut ctx, &me, &["--list"], RUN_MEMBER)
            .expect("`exec = true` admits an ordinary executable");
        let listing = wait_off_core(child, Capture::UNBOUNDED, None)
            .expect("the child never ended")
            .expect("a wait with no timeout is never stopped by one")
            .stdout
            .len();
        assert!(
            listing > 64,
            "this binary listed {listing} bytes of cases, so the ceiling below is not one the \
             child crosses and the refusal it produces would prove nothing"
        );

        list_under(program, "8M").expect("a ceiling the child is nowhere near refuses nothing");

        let refused = list_under(program, "64")
            .expect_err("a child writing past `[limits] max_output` is not captured");
        assert!(
            refused.contains("max_output") && refused.contains(RUN_MEMBER),
            "the refusal names neither the directive an operator would raise nor the member \
             that hit it: {refused}"
        );
        assert!(
            refused.contains("64"),
            "the refusal does not say what the ceiling was, which is the one number its reader \
             has to change: {refused}"
        );
    }

    /// `rule:core-classes/process-run`, in the only two ways it is observable: the core is **given back** while the
    /// child runs, and the wait lands on the blocking pool rather than on the worker.
    ///
    /// The neighbour is what makes the first half an assertion rather than a hope. A wait that
    /// held the core would still answer correctly and still finish both tasks — it would only be
    /// slower, and nothing about one task's own result can tell the two apart. What can is the
    /// *order*: the neighbour is spawned second and must run first, which happens only if the
    /// waiter suspended. The second half is read off `pool_size`, which starts at zero threads for
    /// a thread that has never made a blocking call, so a run where it is still zero is a run
    /// where the wait never left this one.
    ///
    /// The child is this test binary with a filter that matches nothing: a real process, started
    /// through the real door, on every platform the suite runs on and with nothing to build first.
    #[cfg_attr(
        miri,
        ignore = "a guard page needs `mprotect`, which Miri does not emulate"
    )]
    #[test]
    fn a_process_wait_suspends_its_coroutine_through_the_blocking_pool() {
        let mut sched = Scheduler::new();
        let _installed = install(Reactor::new().expect("the OS refused a poll"));
        assert_eq!(
            pool_size().0,
            0,
            "this thread's pool had already started threads, so the count below proves nothing"
        );

        let order = Rc::new(RefCell::new(Vec::new()));
        let waiter = Rc::clone(&order);
        let mut granted = Ctx::buffered();
        granted.set_config(granting("[capabilities.process]\nexec = true\n"));
        sched.spawn(granted, TaskRoot::Worker, move |ctx| {
            let me = std::env::current_exe().expect("a test binary knows its own path");
            let child = nvs_runtime::capability::exec(
                ctx,
                &me,
                &["--exact", "__nvs_no_such_case__"],
                RUN_MEMBER,
            )
            .expect("`exec = true` admits an ordinary executable");
            let output = wait_off_core(child, Capture::UNBOUNDED, None)
                .expect("the child never ended")
                .expect("a wait with no timeout is never stopped by one");
            assert!(
                output.status.success(),
                "a filter matching no case is not a failing run"
            );
            waiter.borrow_mut().push("waited");
        });
        let neighbour = Rc::clone(&order);
        sched.spawn(Ctx::buffered(), TaskRoot::Worker, move |_ctx| {
            neighbour.borrow_mut().push("neighbour");
        });

        let report = run_until_idle(&mut sched).expect("the loop failed");
        assert_eq!(report.finished, 2, "a task never came back off the pool");
        assert_eq!(
            *order.borrow(),
            ["neighbour", "waited"],
            "the wait held the core instead of handing it back"
        );
        assert!(
            pool_size().0 >= 1,
            "the wait ran on the worker: this thread's blocking pool never started a thread"
        );
    }

    /// Not a case. It is the **child** of the case below, and it ends once the file that its
    /// `--skip` argument names exists. The bound only ends a child whose case failed.
    #[test]
    #[ignore = "started by name as the child of the case below, never run alone"]
    fn a_child_that_waits_for_a_file() {
        let path = std::env::args()
            .skip_while(|arg| arg != "--skip")
            .nth(1)
            .expect("the case names the file");
        let give_up = Instant::now() + Duration::from_secs(60);
        while !Path::new(&path).exists() && Instant::now() < give_up {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// `rule:http-server/a-core-is-never-blocked-on-a-syscall`: a waiting child keeps no thread
    /// of the pool's bound, so another request's job runs beside it. The pool has one thread, and
    /// the child ends only once that job wrote its file.
    #[cfg_attr(
        miri,
        ignore = "a guard page needs `mprotect`, which Miri does not emulate"
    )]
    #[test]
    fn a_waiting_child_keeps_no_thread_from_another_requests_job() {
        nvs_host::blocking::bound_this_core(1);
        let scratch = nvs_repo::scratch("process-waits-outside-the-bound");
        let file = scratch.join("written");
        let named = file.to_string_lossy().into_owned();
        let mut sched = Scheduler::new();
        let _installed = install(Reactor::new().expect("the OS refused a poll"));

        let order = Rc::new(RefCell::new(Vec::new()));
        let waiter = Rc::clone(&order);
        let mut granted = Ctx::buffered();
        granted.set_config(granting("[capabilities.process]\nexec = true\n"));
        sched.spawn(granted, TaskRoot::Worker, move |ctx| {
            let me = std::env::current_exe().expect("a test binary knows its own path");
            let argv = [
                "--exact",
                "process::tests::a_child_that_waits_for_a_file",
                "--ignored",
                "--skip",
                named.as_str(),
            ];
            let child = nvs_runtime::capability::exec(ctx, &me, &argv, RUN_MEMBER)
                .expect("`exec = true` admits an ordinary executable");
            let output = wait_off_core(child, Capture::UNBOUNDED, None)
                .expect("the child never ended")
                .expect("a wait with no timeout is never stopped by one");
            assert!(output.status.success(), "the child failed");
            waiter.borrow_mut().push("waited");
        });
        let neighbour = Rc::clone(&order);
        sched.spawn(Ctx::buffered(), TaskRoot::Worker, move |_ctx| {
            nvs_host::blocking::run(move || std::fs::write(file, "")).expect("the file is written");
            neighbour.borrow_mut().push("wrote");
        });

        run_until_idle(&mut sched).expect("the loop failed");
        assert_eq!(
            *order.borrow(),
            ["wrote", "waited"],
            "the waiting child kept the pool's only thread"
        );
    }

    /// The child [`REPORTER`] starts: it reports whether `process.rs` is in the folder it runs in,
    /// which is true only of this crate's `src`, the one variable the cases below give it, and
    /// whether it can see `PATH`. It writes to standard error, because a crate the language server
    /// links never writes to standard output (`rule:ide/stdout-belongs-to-the-protocol`). Never
    /// run alone, for [`a_child_that_runs_until_it_is_killed`]'s reason.
    #[test]
    #[ignore = "started by name as the child the options cases need, never run alone"]
    fn a_child_that_reports_its_folder_and_environment() {
        let here = if Path::new("process.rs").is_file() {
            "src"
        } else {
            "elsewhere"
        };
        let probe = std::env::var("NVS_PROBE").unwrap_or_else(|_| "none".to_owned());
        let path = std::env::vars_os().any(|(name, _)| name.eq_ignore_ascii_case("PATH"));
        let path = if path { "set" } else { "unset" };
        let cargo = if std::env::var_os("CARGO_PKG_NAME").is_some() {
            "set"
        } else {
            "unset"
        };
        let report = format!("folder=[{here}]\nprobe=[{probe}]\npath=[{path}]\ncargo=[{cargo}]\n");
        std::io::Write::write_all(&mut std::io::stderr().lock(), report.as_bytes())
            .expect("the parent's pipe is writable");
    }

    /// The argv that starts [`a_child_that_reports_its_folder_and_environment`].
    const REPORTER: &[&str] = &[
        "--exact",
        "process::tests::a_child_that_reports_its_folder_and_environment",
        "--ignored",
        "--nocapture",
    ];

    /// The child [`run_passes_each_argument_as_it_was_written`] starts: it writes each argument
    /// after the `--` to standard error, one per line, as a Rust string literal. The test runner
    /// reads those arguments as more names to run, and no test has one of them.
    #[test]
    #[ignore = "started by name as the child the arguments case needs, never run alone"]
    fn a_child_that_reports_its_arguments() {
        let report: String = std::env::args()
            .skip_while(|one| one != "--")
            .skip(1)
            .map(|one| format!("argument={one:?}\n"))
            .collect();
        std::io::Write::write_all(&mut std::io::stderr().lock(), report.as_bytes())
            .expect("the parent's pipe is writable");
    }

    /// An argument reaches the child as the program wrote it. On Windows a child gets one text
    /// and splits it itself, so a quote, or a backslash before one, could end an argument early
    /// and start another one. No shell reads the text, so `%PATH%` stays as it is.
    // covers: Core\Process::run
    #[cfg_attr(miri, ignore = "starts a process, which Miri cannot do")]
    #[test]
    fn run_passes_each_argument_as_it_was_written() {
        let hostile = [
            "a\"b",
            "a\\\"b",
            "a\\\\\" --added",
            "ends in a backslash\\",
            "ends\\",
            "two words",
            "%PATH%",
            "$HOME",
            "& calc | more > out ^",
            "a\nb",
            "",
            "last",
        ];
        let mut argv = vec![
            "--exact",
            "process::tests::a_child_that_reports_its_arguments",
            "--ignored",
            "--nocapture",
            "--",
        ];
        argv.extend(hostile);
        let reported = run_with(&argv, [Value::null(), Value::null(), Value::null()])
            .expect("a child with these arguments starts");
        let arguments: Vec<&str> = reported
            .lines()
            .filter_map(|line| line.strip_prefix("argument="))
            .collect();
        assert_eq!(
            arguments,
            hostile.map(|one| format!("{one:?}")),
            "{reported}"
        );
    }

    /// A NUL ends a text for the operating system, so the child would get only its start. A NUL in
    /// an argument, in `workingDirectory`, and in the name or the value of a variable throws, and
    /// no child starts. The folder is the one of this crate, so a text cut at the NUL would start.
    // covers: Core\Process::run
    #[cfg_attr(miri, ignore = "starts a process where a check is missing")]
    #[test]
    fn a_nul_in_a_text_for_a_child_starts_nothing() {
        let none = || [Value::null(), Value::null(), Value::null()];
        let folder = format!("{}\0/elsewhere", env!("CARGO_MANIFEST_DIR"));
        let mut argv = REPORTER.to_vec();
        argv.extend(["--", "a\0b"]);
        for (what, outcome) in [
            ("an argument", run_with(&argv, none())),
            (
                "the folder",
                run_with(
                    REPORTER,
                    [Value::text(&folder), Value::null(), Value::null()],
                ),
            ),
            (
                "a name",
                run_with(
                    REPORTER,
                    [Value::null(), env_value(&[("A\0B", "x")]), Value::null()],
                ),
            ),
            (
                "a value",
                run_with(
                    REPORTER,
                    [Value::null(), env_value(&[("A", "x\0y")]), Value::null()],
                ),
            ),
        ] {
            let refused = outcome.expect_err(what);
            assert!(refused.contains(RUN_MEMBER), "{what}: {refused}");
        }
    }

    /// `Core\Process::run(<this test binary>, <argv>, <options>)` under `exec = true`, answering
    /// the child's standard error as text, or the class and message of what the member threw.
    fn run_with(argv: &[&str], options: [Value; 3]) -> Result<String, String> {
        let me = std::env::current_exe().expect("a test binary knows its own path");
        let program = me.to_str().expect("this suite is built under a UTF-8 path");
        let mut ctx = Ctx::buffered();
        ctx.set_config(granting("[capabilities.process]\nexec = true\n"));
        let mut array = NvsArray::new();
        for one in argv {
            array.append(Value::text(one));
        }
        #[expect(
            unsafe_code,
            reason = "the caller hands over the three options it built"
        )]
        let [cwd, env, timeout] = options.map(|option| unsafe { OwnedValue::from_raw(option) });
        let args = [
            OwnedValue::text(program),
            OwnedValue::from(array),
            cwd,
            env,
            timeout,
        ];
        let answered = nvs_runtime::call(
            super::nvs_core_process_run::HELPER,
            &mut ctx,
            &args.each_ref().map(OwnedValue::get),
        );
        #[expect(
            unsafe_code,
            reason = "the member hands back a reference of its own on the path that succeeds"
        )]
        let answered = answered.map(|value| unsafe { OwnedValue::from_raw(value) });
        let outcome = match &answered {
            Ok(result) => {
                let object = crate::instance::receiver(result.get(), &RESULT, "stderr")
                    .expect("a `run` answers a result and nothing else");
                let stderr = crate::instance::slot(object, STDERR_SLOT);
                Ok(String::from_utf8_lossy(stderr.as_bytes().unwrap_or_default()).into_owned())
            }
            Err(_) => Err(thrown(&mut ctx)),
        };
        drop(args);
        drop(answered);
        outcome
    }

    /// The copies of the arguments and the variables ask the memory limit
    /// before they are made, and so does the start of the child. The last
    /// argument is longer than Linux and Windows take, so no child starts
    /// there. Elsewhere the child is a test binary whose filter matches no test.
    // covers: Core\Process::run
    // covers: Core\Process::spawn
    #[test]
    #[cfg_attr(miri, ignore = "it starts processes and reads many megabytes")]
    fn the_copies_of_a_command_stop_at_the_memory_limit() {
        use crate::tests::limit::most_past_the_limit_under;

        const SLACK: usize = 256 << 10;
        let config = granting("[capabilities.process]\nexec = true\n");
        let me = std::env::current_exe().expect("a test binary knows its own path");
        let program =
            OwnedValue::text(me.to_str().expect("this suite is built under a UTF-8 path"));
        let long = OwnedValue::text(&"a".repeat(1 << 18));
        let short = OwnedValue::text("a");
        let argv = |count: usize, value: &OwnedValue| {
            let mut array = NvsArray::new();
            for _ in 0..count {
                array.append(value.clone().into_raw());
            }
            array.append(long.clone().into_raw());
            OwnedValue::from(array)
        };
        let env = |count: usize, value: &OwnedValue| {
            let mut array = NvsArray::new();
            for at in 0..count {
                array.set(
                    NvsStr::new(format!("k{at}").as_bytes()),
                    value.clone().into_raw(),
                );
            }
            OwnedValue::from(array)
        };
        let mut past = Vec::new();
        for (what, argv, env) in [
            ("one text in many arguments", argv(64, &long), None),
            ("many arguments", argv(1 << 16, &short), None),
            (
                "one text in many variables",
                argv(0, &short),
                Some(env(64, &long)),
            ),
            (
                "many variables",
                argv(0, &short),
                Some(env(1 << 14, &short)),
            ),
        ] {
            let env = env.as_ref().map_or(Value::null(), OwnedValue::get);
            let args = [program.get(), argv.get(), Value::null(), env, Value::null()];
            for (member, helper) in [
                ("run", super::nvs_core_process_run::HELPER),
                ("spawn", super::nvs_core_process_spawn::HELPER),
            ] {
                past.push((
                    member,
                    what,
                    most_past_the_limit_under(&config, helper, &args),
                ));
            }
        }
        past.retain(|(_, _, past)| *past > SLACK);
        assert!(past.is_empty(), "bytes past the limit: {past:?}");
    }

    /// The name of a program that no path separator is in is refused by its length before the
    /// folders of `PATH` are searched for it, and before a message quotes it. So is one in a test
    /// that answers its commands. Each of these names has 2 MiB.
    // covers: Core\Process::run
    // covers: Core\Process::spawn
    #[test]
    #[cfg_attr(miri, ignore = "reads megabytes 128 times")]
    fn a_long_program_name_stops_before_it_is_copied() {
        use crate::tests::limit::most_past_each_limit;

        let config = granting("[capabilities.process]\nexec = true\n");
        let argv = OwnedValue::from(NvsArray::new());
        let mut past = Vec::new();
        for (what, name) in [
            ("a name", "a".repeat(2 << 20)),
            ("a shell target", format!("{}.bat", "a".repeat(2 << 20))),
        ] {
            let name = OwnedValue::text(&name);
            let args = [
                name.get(),
                argv.get(),
                Value::null(),
                Value::null(),
                Value::null(),
            ];
            for armed in [false, true] {
                for (member, helper) in [
                    ("run", super::nvs_core_process_run::HELPER),
                    ("spawn", super::nvs_core_process_spawn::HELPER),
                ] {
                    let most = most_past_each_limit(Some(&config), |ctx| {
                        if armed {
                            ctx.faked_http_mut()
                                .answer_process(nvs_runtime::ProcessAnswer {
                                    path: "other".to_owned(),
                                    stdout: Vec::new(),
                                    stderr: Vec::new(),
                                    exit_code: 0,
                                });
                        }
                        assert!(nvs_runtime::call(helper, ctx, &args).is_err());
                    });
                    past.push((member, what, armed, most));
                }
            }
        }
        past.retain(|(_, _, _, past)| *past > 64 << 10);
        assert!(past.is_empty(), "bytes past the limit: {past:?}");
    }

    /// What `ctx` holds pending, as `<class>: <message>`.
    fn thrown(ctx: &mut Ctx) -> String {
        let class = ctx.pending_class().unwrap_or_default();
        let message = ctx
            .take_pending()
            .map_or_else(String::new, std::borrow::Cow::into_owned);
        format!("{class}: {message}")
    }

    /// An `env` argument holding exactly `pairs`.
    fn env_value(pairs: &[(&str, &str)]) -> Value {
        let mut array = NvsArray::new();
        for (name, value) in pairs {
            array.set(NvsStr::new(name.as_bytes()), Value::text(value));
        }
        Value::array(array)
    }

    /// `rule:core-classes/process-options`' `workingDirectory` and `env`, each **on both sides**: the same
    /// child reports this process's folder and the base variables alone when the options are left
    /// out, and the folder and the one variable it was given when they are not. `PATH` is the tell
    /// for replacement: it is set in every test run, so a child that still sees it got a merge.
    /// `CARGO_PKG_NAME`, which cargo sets for a test run, is the tell for the base set: it is not
    /// in it, so a child with no `env` does not see it.
    // covers: Core\Process::run
    #[cfg_attr(miri, ignore = "starts a process, which Miri cannot do")]
    #[test]
    fn run_starts_its_child_in_cwd_with_only_the_env_it_was_given() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let folder = folder
            .to_str()
            .expect("this suite is built under a UTF-8 path");

        let plain = run_with(REPORTER, [Value::null(), Value::null(), Value::null()])
            .expect("a child with no options starts");
        assert!(
            plain.contains("folder=[elsewhere]"),
            "the control already runs in the folder the case gives, so it proves nothing: {plain}"
        );
        assert!(
            plain.contains("probe=[none]") && plain.contains("path=[set]"),
            "a child with no `env` sees this process's `PATH`: {plain}"
        );
        if std::env::var_os("CARGO_PKG_NAME").is_some() {
            assert!(
                plain.contains("cargo=[unset]"),
                "a child with no `env` sees only the base variables: {plain}"
            );
        }

        // A coverage build's child writes its counters to `LLVM_PROFILE_FILE`, and into the folder
        // it runs in when that is unset. This child runs in `src` with an environment of its own,
        // so the variable is passed on, and no run leaves a `default_*.profraw` beside the sources.
        // The cases read `NVS_PROBE` and `PATH` alone, so it changes nothing they check.
        let profile = std::env::var("LLVM_PROFILE_FILE").ok();
        let mut pairs = vec![("NVS_PROBE", "given")];
        if let Some(profile) = profile.as_deref() {
            pairs.push(("LLVM_PROFILE_FILE", profile));
        }
        let given = run_with(
            REPORTER,
            [Value::text(folder), env_value(&pairs), Value::null()],
        )
        .expect("a child with a folder and an environment starts");
        assert!(
            given.contains("folder=[src]"),
            "the child did not start in `workingDirectory`: {given}"
        );
        assert!(
            given.contains("probe=[given]"),
            "the child did not see the variable it was given: {given}"
        );
        assert!(
            given.contains("path=[unset]"),
            "`env` was merged with this process's environment instead of replacing it: {given}"
        );
    }

    /// The three options a call can get wrong are refused **before anything starts**, each with
    /// the class every bad argument of this member gets: a relative `workingDirectory`, a variable name the
    /// operating system cannot carry, and a `timeout` that is not longer than zero are each a
    /// `RuntimeError` naming the member.
    // covers: Core\Process::run
    #[test]
    fn a_relative_cwd_a_bad_env_name_and_a_zero_timeout_throw() {
        let relative = run_with(REPORTER, [Value::text("src"), Value::null(), Value::null()])
            .expect_err("a relative folder is not resolved against the server's own");
        assert!(
            relative.starts_with("RuntimeError") && relative.contains("absolute"),
            "{relative}"
        );

        for name in ["", "A=B"] {
            let refused = run_with(
                REPORTER,
                [Value::null(), env_value(&[(name, "x")]), Value::null()],
            )
            .expect_err("a name the operating system cannot carry is not passed on");
            assert!(
                refused.starts_with("RuntimeError") && refused.contains(RUN_MEMBER),
                "`{name}`: {refused}"
            );
        }

        for nanos in [0, -1] {
            let refused = run_with(
                REPORTER,
                [
                    Value::null(),
                    Value::null(),
                    crate::time::duration_of(nanos),
                ],
            )
            .expect_err("a timeout that is over before it starts is a mistake in the call");
            assert!(
                refused.starts_with("RuntimeError") && refused.contains("timeout"),
                "{nanos}: {refused}"
            );
        }
    }

    /// `rule:core-classes/process-options`' `timeout` on `run`, on both sides: a child that
    /// outlives it is stopped and a `TimeoutError` comes back long before the child would have
    /// ended, and a child that ends in time is answered as if no timeout was given.
    // covers: Core\Process::run
    #[cfg_attr(miri, ignore = "starts a process, which Miri cannot do")]
    #[test]
    fn run_stops_a_child_that_outlives_its_timeout() {
        let started = std::time::Instant::now();
        let stopped = run_with(
            SLEEPER,
            [
                Value::null(),
                Value::null(),
                crate::time::duration_of(200_000_000),
            ],
        )
        .expect_err("a child that sleeps for thirty seconds outlives a timeout of 200ms");
        assert!(
            stopped.starts_with("TimeoutError") && stopped.contains(RUN_MEMBER),
            "{stopped}"
        );
        assert!(
            started.elapsed() < std::time::Duration::from_secs(20),
            "the wait lasted as long as the child, so the timeout stopped nothing"
        );

        let in_time = run_with(
            REPORTER,
            [
                Value::null(),
                Value::null(),
                crate::time::duration_of(60_000_000_000),
            ],
        )
        .expect("a child that ends within its timeout is answered");
        assert!(in_time.contains("probe=[none]"), "{in_time}");
    }

    /// `rule:http-server/time-is-bounded-inside-a-helper` on `run`: a child
    /// with no `timeout` is held to the request's `[limits] wall_time`, and the
    /// wait that ends there stops the request with the wall-time `FATAL`.
    // covers: Core\Process::run
    #[cfg_attr(miri, ignore = "starts a process, which Miri cannot do")]
    #[test]
    fn run_stops_a_child_at_the_request_wall_time() {
        let me = std::env::current_exe().expect("a test binary knows its own path");
        let program = me.to_str().expect("this suite is built under a UTF-8 path");
        let mut ctx = Ctx::buffered();
        ctx.set_config(granting(
            "[capabilities.process]\nexec = true\n[limits]\nwall_time = \"300ms\"\n",
        ));
        ctx.refresh_limits();
        let mut array = NvsArray::new();
        for one in SLEEPER {
            array.append(Value::text(one));
        }
        let args = [
            OwnedValue::text(program),
            OwnedValue::from(array),
            OwnedValue::null(),
            OwnedValue::null(),
            OwnedValue::null(),
        ];
        let started = std::time::Instant::now();
        let answered = nvs_runtime::call(
            super::nvs_core_process_run::HELPER,
            &mut ctx,
            &args.each_ref().map(OwnedValue::get),
        );
        assert_eq!(
            answered.err(),
            Some(nvs_runtime::FATAL),
            "a child that sleeps for thirty seconds outlived the 300ms wall time"
        );
        assert!(
            started.elapsed() < std::time::Duration::from_secs(20),
            "the wait lasted as long as the child, so the wall time stopped nothing"
        );
        drop(args);
    }

    /// `rule:core-classes/process-options` on `spawn`: the folder and the environment reach the
    /// child exactly as they do for `run`, and the timeout stops a child whose handle is parked
    /// in a read when it passes. Every later member but `kill` then throws the same
    /// `TimeoutError`.
    // covers: Core\Process::spawn
    // covers: Core\Process\Handle::readStdout
    // covers: Core\Process\Handle::wait
    #[cfg_attr(
        miri,
        ignore = "opens a packet socket pair, which Miri does not emulate"
    )]
    #[test]
    fn spawn_takes_the_same_options_and_its_timeout_stops_a_parked_read() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let folder = folder
            .to_str()
            .expect("this suite is built under a UTF-8 path");
        let mut ctx = Ctx::buffered();
        ctx.set_config(granting("[capabilities.process]\nexec = true\n"));

        #[expect(unsafe_code, reason = "this case owns the handle `spawn` built")]
        let handle = unsafe {
            OwnedValue::from_raw(
                spawn_with(
                    &mut ctx,
                    REPORTER,
                    [
                        Value::text(folder),
                        env_value(&[("NVS_PROBE", "spawned")]),
                        Value::null(),
                    ],
                )
                .expect("a child with a folder and an environment starts"),
            )
        };
        #[expect(unsafe_code, reason = "this case owns the result `wait` answered with")]
        let result = unsafe {
            OwnedValue::from_raw(
                nvs_runtime::call(
                    super::nvs_core_process_handle_wait::HELPER,
                    &mut ctx,
                    &[handle.get()],
                )
                .expect("the reporter ends by itself"),
            )
        };
        let object = crate::instance::receiver(result.get(), &RESULT, "stderr")
            .expect("a `wait` answers a result");
        let stderr = crate::instance::slot(object, STDERR_SLOT);
        let seen = String::from_utf8_lossy(stderr.as_bytes().unwrap_or_default()).into_owned();
        assert!(seen.contains("folder=[src]"), "{seen}");
        assert!(
            seen.contains("probe=[spawned]") && seen.contains("path=[unset]"),
            "{seen}"
        );

        #[expect(unsafe_code, reason = "this case owns the handle `spawn` built")]
        let sleeper = unsafe {
            OwnedValue::from_raw(
                spawn_with(
                    &mut ctx,
                    SLEEPER,
                    [
                        Value::null(),
                        Value::null(),
                        crate::time::duration_of(200_000_000),
                    ],
                )
                .expect("a child with a timeout starts"),
            )
        };
        let started = std::time::Instant::now();
        // The harness prints its header first, so the read that parks is the one after it.
        let mut parked: Result<OwnedValue, i32> = Ok(OwnedValue::null());
        for _ in 0..16 {
            // A read that returned gave this frame its own reference to the bytes, and it is
            // dropped before the next read.
            drop(parked);
            #[expect(unsafe_code, reason = "the case owns the bytes the read returned")]
            let read = nvs_runtime::call(
                super::nvs_core_process_handle_read_stdout::HELPER,
                &mut ctx,
                &[sleeper.get()],
            )
            .map(|value| unsafe { OwnedValue::from_raw(value) });
            parked = read;
            if parked.is_err() {
                break;
            }
        }
        assert!(parked.is_err(), "no read was stopped by the timeout");
        let stopped = thrown(&mut ctx);
        assert!(
            stopped.starts_with("TimeoutError") && stopped.contains("readStdout"),
            "{stopped}"
        );
        assert!(
            started.elapsed() < std::time::Duration::from_secs(20),
            "the read lasted as long as the child, so the timeout stopped nothing"
        );

        let again = nvs_runtime::call(
            super::nvs_core_process_handle_wait::HELPER,
            &mut ctx,
            &[sleeper.get()],
        );
        assert!(
            again.is_err(),
            "a handle whose time is up still answered a wait"
        );
        let stopped = thrown(&mut ctx);
        assert!(stopped.starts_with("TimeoutError"), "{stopped}");
        nvs_runtime::call(
            super::nvs_core_process_handle_kill::HELPER,
            &mut ctx,
            &[sleeper.get()],
        )
        .expect("`kill` still answers once the timeout has passed");

        drop(handle);
        drop(result);
        drop(sleeper);
    }
}
