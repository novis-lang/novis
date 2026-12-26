`ProcessOptions` carries three fields and no more: a working directory, an environment, and a
timeout. It is one options bag, `{workingDirectory?: string, env?: array<string>, timeout?: Duration}`, and
`Core\Process::run` and `::spawn` both take it, because there is no reason for one of them to take a
working directory the other does not.

`workingDirectory` is a path position: a relative path given as a string literal is joined to the folder of the file that wrote it, and a
relative value built at run time is refused, because the server's own working directory names a
different place depending on how it was started. It needs no capability of its own — the child is the
program `process.exec` approved, and it can change its own folder the moment it runs.

`env`, when given, **replaces** the child's environment entirely rather than merging with the
parent's — explicit replacement is simpler to reason about than merge semantics. Every key and value
is plain `string`, so an API key held as a `secret` needs `rule:core-classes/secret-reveal` first;
this is a new sink reusing an existing escape hatch, not a new mechanism. A name that is empty or holds
`=` or a NUL, and a value that holds a NUL, are refused before anything starts.

**A name that starts with `LD_` or `DYLD_` needs a grant for every program,** `exec = true`. The system's
program loader reads those, and `LD_PRELOAD` loads a library the caller names into whatever program
starts. A grant for one program would then run any code. The refusal is the same on every platform, so
a program does not first fail on the server. Any other variable, such as `GIT_SSH`, is an option of the
program that reads it, as an argument is. Whoever grants a program grants what its options do.

Left out, `env` gives the child a fixed base set taken from the parent's environment, and nothing
else: `PATH`, `HOME` on Unix or `USERPROFILE` on Windows, `TEMP`, `TMP`, `LANG`, and `SYSTEMROOT` on
Windows, without which a child cannot open a socket. A variable the parent does not have is not set.
A server's environment is where its database password and its cloud keys live, and a child started
to resize an image has no use for them; a child that does need one is given it by name. Python, Go,
Rust, Node and PHP's `proc_open` all pass the whole environment on, and a script that relied on that
names the variables it needs. The list is the door's `BASE_ENV` in `crates/nvs-runtime/src/capability.rs`.

`timeout` counts from the start of the child, and is no timer of its own: it bounds the waits the two
members already park on. `run`'s wait for the exit and every `Core\Process\Handle` member that parks —
a read, a write, `wait` — stop waiting when it passes, kill the child, and resume the suspended
coroutine into a `TimeoutError` naming the member. A handle whose timeout has passed throws the same
error from every later member but `kill`. A timeout that is not a positive length of time is a
`RuntimeError` before anything starts, as `Core\Net\Listener::accept`'s bound is.

**Declined:**
- **Dropping the loader's variables with no error.** The child would run with another environment than
  the one written, and nobody would know why.
- **A list of every variable that makes some program load code**, such as `PYTHONPATH` or
  `NODE_OPTIONS`. No such list is ever complete, and each name belongs to one program's options.
