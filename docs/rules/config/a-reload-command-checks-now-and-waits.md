`nvs reload` makes a running `nvs serve` match the disk now, for its configuration and its code
alike, and returns when the server does. It is one command for both, and it never empties a cache:
units are keyed by content (`rule:config/an-edit-reaches-the-next-request-without-a-restart`), so
stale code is not possible, only a delay, and emptying the table would recompile every program in
front of live traffic.

**What a reload does, in order.** The configuration check runs at once, without the extra quiet
check a timed pass waits for, and publishes or refuses exactly as a timed pass does
(`rule:config/the-config-is-an-immutable-snapshot`). Then every loaded program is checked at once,
with `[opcache] settle` skipped: the caller says the writes are done. Every loaded file is still
`stat`ed, because a watcher can drop events, so the reload trusts the disk. The re-check after a
compile stays: a file that moved during the compile discards it, and the program is compiled again
until a compile ends with the disk unchanged. A program whose files keep moving is not reported as
failed, and it keeps serving its last good version
(`rule:config/an-edit-reaches-the-next-request-without-a-restart`). The
reply is sent at the swap: once each program the reload checked serves its new unit or has failed.
The store writes and the new watch set follow the reply, so a request sent after the reply runs the
new code, and the store may still be written. A program no request has loaded is not compiled; its
first request compiles it, as it always does.

**The endpoint.** Each `nvs serve` process opens one endpoint under `<data>/run/`, a folder beside
`<data>/cache/` made private by the same code that makes the data folder private. Its name is
`serve-<pid>-<start time>`, so a restarted process never reuses one.

- **Unix:** a Unix socket at that path. The peer's uid must be the serving account's or `0`, read
  with `SO_PEERCRED` on Linux and `getpeereid` on macOS, and any other peer is closed unanswered.
- **Windows:** a named pipe with a random 128-bit name, written into a file at that path. The pipe's
  DACL admits the serving account, `Administrators` and `SYSTEM`, and it is created with
  `PIPE_REJECT_REMOTE_CLIENTS` and `FILE_FLAG_FIRST_PIPE_INSTANCE`. Every account can list pipe
  names, and a name outlives a server that was killed, so the command asks
  `GetNamedPipeServerProcessId` who serves the pipe. A process other than the one in the file's
  name is reported as unreachable, and its file is left alone.
- **No TCP and no HTTP.** A request cannot reach the endpoint. Every door that takes a path
  throws for a path under the data folder's `cache/` or `run/`, whatever a grant covers. The path
  is resolved and compared as a grant's root is, so a case, a separator, a `..` or a link does not
  get around it. The folder `[opcache] file_cache_dir` names is reserved the same way, for the rest
  of the process, because its files run as native code. A move or a removal is also refused for the
  folders above a reserved one and for a link on the path the operator wrote. An extension's file
  calls ask the same questions (`nvs_runtime::guest_files`) and give `access`. The list is
  `crates/nvs-runtime/src/reserved.rs`, and `crates/nvs-cli/tests/reserved_folders.rs` tests it.

The endpoint is removed in the drain. A command that finds the endpoint of a process that is no
longer running skips it and removes it.

**The wire is one line each way.** The command sends `reload 1\n`. The server reads at most 4096
bytes, room for a capture line with its scope, and closes any other request without a reply. It answers with one JSON line: the
configuration outcome (`applied`, `refused` or `unchanged`), the restart keys, the swapped program
count, and every refusal with its file, line and message. Only the serving account or an
administrator can read the reply, and both can read the log already, so it carries the error text
the `reload` event leaves out. The 4096-byte bound is a constant, not a setting. A server that is
draining replies `{"stopping":true}` and checks nothing. A check that panics replies a refusal of
kind `server`, and the panic goes to the log. So every request read in full gets a line, and a
connection that closes with none is a failed server.

**At most 8 reloads wait at once.** The endpoint answers at most 16 connections at once, and a
reload waits for its check with no deadline. So at most 8 of the 16 may wait in a reload. A ninth
replies `{"busy":true}` at once and checks nothing, and the command prints that the server is busy
and counts it as a failed server. The other 8 slots stay free for the lines that are answered at
once, such as the capture lines. Both counts are constants, not settings. A `heap 1` line waits for
every other answer to end, so one runs at a time and a second one replies `{"busy":true}`: two would
wait for each other for ever. Cost: two counters per process.

**The probe lines answer only behind a start-time switch.** `idle 1 <seconds>` moves the idle clock
(`rule:programs/memory-comes-back-to-its-baseline`), and `hold 1` holds the reload check until its
connection closes, so a test fills the waiting slots without a clock. A server answers them only
when it was started with the hidden `nvs serve --probe` flag, and any other server closes them as
unknown lines. The tests and `bun nv serve-mem` pass the flag. It is a flag and not a cargo feature,
because the tests run one binary and need a server with the switch and one without. The idle clock's
skip saturates at about 100 years, so a skip of any size panics nothing.

**One deadline bounds what the peer controls.** The request must arrive within 5 s of the accept,
and the reply must be written within 5 s again. The check between them has none, because it waits
for compiles. A peer past the deadline is cut off, by a socket shutdown on Unix and `CancelIoEx` on
Windows. An accept that fails is logged and the endpoint accepts again. The command reads at most
64 KiB of a reply, and a longer one is a failed server. It prints every text a server sent with its
control characters escaped, so a reply cannot drive the terminal.

**A reload joins a compile of the disk it sees, and every waiting reload shares one reply.** A reply
only ever comes from the first check that began after the reload arrived and ran to its end, because
a check that began earlier may have read the files before the caller's writes. A reload takes its own
look at the disk. A compile running now, of a timed pass or of another reload's check, whose key
matches that look is joined: the reload waits for it and its compare, and replies from it. A compile
of a disk that moved since stops within one unit of work, and the reload compiles what it sees
(`rule:config/an-edit-reaches-the-next-request-without-a-restart`). It never stops another
program's compile. A reload that arrives while another reload's check runs takes that look first,
then waits for the check to end, and the next check starts then. That check joins what the first one
compiled, so a burst of N reloads pays each disk's compile once. Every reload waiting replies from
the check that ends. The first check sends no reply. It may have swapped a program or applied the
configuration, and the next check then finds nothing new there. So the reply that ends the chain
counts each program an earlier check swapped and the next did not report, and keeps a configuration
an earlier check applied. Where both report a program, the later one's result is the reply. Without
that, every reply of a burst could say `programs: 0` while the edit serves. Cost: one look per
loaded program for each reload that arrives during another reload's check, and one earlier check's
results kept on the checking thread until the next ends.

**The command.** `nvs reload [--config <path>]... [--data <dir>] [--json]` resolves the data folder
as `nvs serve` does and reaches every endpoint in it, so several servers that share one data folder
each get the reload, and the command reports each.

| Exit | When |
|---|---|
| `0` | every server replied and applied everything |
| `1` | a configuration file or program was refused, or a server could not be reached or did not answer |
| `2` | no server replied |

A server that replied it is stopping changes none of the three. The requests that reach a refused program fail
(`rule:config/a-broken-edit-fails-the-requests-that-resolve-it`). `--json` prints one document, in
the shape `nvs cache --json` prints. Each server's `state` is `replied`, `stopped`, `busy`, `silent`
or `unreachable`.

**Only `nvs serve` has an endpoint.** `nvs run` and `nvs test` start a new process that compiles
from disk, so they need no reload, and a long `nvs run` worker is not reached.

**A developer or an agent that relies on `nvs reload` alone sets a long interval**, such as
`revalidate_freq = "1h"` (`rule:config/opcache-revalidation-is-system-class`). A forgotten reload
still goes live within that interval.

**Each program a check changes is one log record**, whether a timed pass or `nvs reload` ran the
check (`rule:config/a-reload-names-what-it-could-not-apply`). A program that was already broken is
not logged again, though every later reload reports it in its reply. A `program reloaded` record
names the `entry` and the `program`, and counts the compile's work: `checked`, the files whose
bodies were checked, `compiled` and `reused`, the functions compiled and placed from earlier code,
and `written`, the source-file entries the store published
(`rule:config/an-edit-reaches-the-next-request-without-a-restart`). It also names the kinds the
`compile:` line of `--count` prints (`rule:testing/bench-counters`): `parsed`, the source files
parsed, `stat`, the stamps the check and the compile read, `store_reads` and `store_writes`,
the store entries read and written through the swap, `hashed`, the source texts the compile
hashed, the front end's whole-program steps: `entries`, `grants`, `packages` and `surfaces`,
and the back end's: `layouts`, `declared` and `cloned`.
`placed_files` counts the source files whose
code was placed. The writes made after the swap are on the `program stored` record that follows,
as `store_writes`, so each write is on exactly one record. A compile a newer change stopped, or
one whose files moved while it ran, writes `program compile stopped` at the `debug` level, with
`why` (`outdated` or `moved`) and the same five counts of the work it did. The `program loaded`
record of a start carries the same fields. They are counts and never a
clock, so a test and an operator read the same work on any machine. Each check that swapped or broke a program,
and every `nvs reload`, is one reload outcome for `on = "reload"` entries
(`rule:config/an-entry-runs-on-a-server-event`), and its `failed` count is every loaded program
that does not compile now, so a program that stays broken keeps the outcome `refused`.

- **Memory:** per process, one endpoint and one blocked accept, on a thread the server already has
  or one small thread of its own, and one 64-byte read buffer and one deadline thread per
  connection while it is answered. The command holds at most 64 KiB of each reply. A
  reload holds one reply until it is written. Nothing on the request path and nothing per request.
- **Latency:** none on the request path. A reload compiles the programs a timed pass would have
  compiled, sooner, on the same compile pool.

**Declined:**
- **A cache flush.** Stale code is not possible under content keys, and a flush recompiles every
  program in front of live traffic.
- **A TCP or HTTP endpoint.** A port is reachable by whatever else runs on the host, and an HTTP
  route would be one a request could name. A private file in the data folder is reachable only by
  the accounts that can already read the log.
- **`SIGHUP`.** It has no Windows equivalent and carries no reply, so the caller cannot learn whether
  the reload applied (`rule:config/the-config-is-an-immutable-snapshot`).
- **A systemd `ExecReload` or a Windows service control.** The command would then differ per
  platform, and the manager learns nothing it can report
  (`rule:packaging/a-service-answers-its-manager`).
- **Letting the running check end before the next one starts.** A burst of reloads then pays a
  whole check per reload that no reply comes from.
- **Reporting a program whose files keep moving as failed.** It is not broken, and a bound on the
  retries would fail a healthy program while somebody types.
- **A `--timeout`.** Every compile is bounded by its own limits, and a server that stops during a
  reload replies that it stops or closes the connection.
- **A deadline on a waiting reload.** The caller can close the connection, and the waiting slots
  already keep the endpoint answering.
- **The probe lines behind a cargo feature.** The tests run the one binary cargo builds, and need a
  server that answers the lines and one that does not.
- **A `never` value for `revalidate_freq` or `validate`.** A forgotten reload would then pin the old
  code until a restart; a long interval gives the same quiet with a bound
  (`rule:config/opcache-revalidation-is-system-class`).
