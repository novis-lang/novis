A fuzz search finds new failing inputs. It never decides whether a run, a push or a release is green,
and nothing runs it on a schedule. What gates is the replay of every input already found.

**The check is a function, and `cargo test` replays it.** Each target's properties are one function in
`crates/nvs-fuzz-checks`, and the file under `fuzz/fuzz_targets/` only calls it. That crate's tests run
every input under `fuzz/seeds/<target>/` through the same function, in the ordinary `cargo test` of
every CI platform. So the inputs a search found stay checked forever, and the replay gives the same
verdict on every run. The `clippy-workspaces` job compiles and lints the fuzz workspace, so a wrapper
never drifts from its check.

**A search runs after a change to the code a target reaches.** `bun nv fuzz <target>` runs it, and
`bun nv fuzz --all` runs every target and goes on after a crash, for 120 seconds each or for the time
`--seconds <n>` gives. A goal that changes a parser of untrusted input runs it until a run finds
nothing, copies each input found into `fuzz/seeds/<target>/`, and fixes each cause. A search of
unchanged code mostly repeats work done before.

**The build shows AddressSanitizer every free.** The fuzz workspace turns on `nvs-runtime/sanitizer`
and `nvs-host/asan`. The first keeps the runtime on the platform heap, because the sanitizer never sees
a recycled block freed and a use after free of one reads as valid memory. The second reports each switch
of a task's stack, so a report names a real fault and not poison an earlier task left. A target whose
check runs tasks runs without the sanitizer's fake stacks: `corosensei` never frees a finished task's,
about 640 KB each, so a job would be out of memory after a few seconds. That gives up the report of a
use of a local after its function returned, in those targets alone.

**A target checks safety, not fidelity.** A target asserts what must hold for every input and what an
attacker could use: no panic, a bound on output and work, sanitized output that sanitizing again does
not change, a streamed result equal to the whole one. A property with no written end, such as two
converters agreeing on what a document means, belongs in a fixed table of tests. As a fuzz property
it fails on a new input every few minutes, and each failure is fidelity, not safety.
`markdown_from_html` therefore checks no panic and that Markdown written from its own HTML comes back
the same, and `markdown_to_html_to_markdown_keeps_the_meaning` holds the round trip.

**`programs` checks that a program gives one result however it is lowered.** It draws a typed program from
its input and runs it with the ownership pass and the cheaper forms on, and with both off. The status, the
output and the uncaught error must be equal, no run may reach a `FATAL`, and the sanitizer must report
nothing. That property has a written end: a lowering switch never changes what a program does. A program that
does not type-check fails the check too, because the generator wrote it wrong.

**`programs` runs by hand, for hours, and goes on after a crash.** An input is two compiles and two runs,
so the few minutes `bun nv fuzz --all` gives a target replay its corpus and search almost nothing.
`bun nv fuzz programs --seconds <n> --keep-going` searches it after a change to lowering, code generation
or the runtime's ownership, and saves every failure, so failures are grouped by cause before any fix.
Each byte of an input is one choice, and a used-up input gives 0 for each later one. So the search of this
target and of `in_place` starts from new random inputs of a whole program's length (`DRAWS` in
`tools/nv/cmd/fuzz.ts`). `cargo test` runs its fixed seeds, and `crates/nvs-cli/tests/generated_projects.rs` runs the same generator
over the compile cache, which the target never reads.

**`runtime_arrays` compares the runtime with a model.** Each byte of an input is one choice in a sequence of
array operations. After each one, every array must equal a plain list of keys and values, and the sequence
must free every byte it took. An input takes milliseconds, so `--all` runs this target too. It calls only
safe methods, which must hold for any order of calls.

**`runtime_strings` does the same with a vector of bytes.** After each string operation, every variable must
equal its bytes, a grapheme count it has must equal a fresh scan, and its reference count must be the number
of variables that share the allocation. A call past a memory limit must give the string its method names.

**`runtime_objects` does the same with a map of owners.** After each object operation, the graph the variables
reach must equal the map, and the `free` hooks that ran must be those of the objects that lost their last
owner, each once. A collection may free only what no variable reaches. `NvsObj::new` and `clone` are unsafe
entries, so the target makes objects by class name and copies them with a graph copy.

**Every parser of outside bytes has a row here.** A new parser gets its row and its target in the same goal.
`tools/nv/test/fuzz-targets.test.ts` fails on a row whose file or target does not exist.

**The image decoders have no row.** They are crates that are fuzzed upstream, and they run in the image
component's sandbox under the request's limits. The spreadsheet and the PDF reader run in a sandbox too. They
have a target because the spreadsheet reader is ours, and the PDF reader reads through a patched crate.

| What it reads | Where | Target |
|---|---|---|
| a request's head | `crates/nvs-server/src/heads.rs` | `request_head` |
| a request's head and body, through `hyper` | `crates/nvs-server/src/serve.rs` | `hyper_head` |
| a query string and an urlencoded body | `crates/nvs-stdlib/src/uri.rs` | `form_fields` |
| the CSRF token of a query string or a body | `crates/nvs-server/src/route.rs` | `form_fields` |
| a multipart body | `crates/nvs-stdlib/src/multipart.rs` | `multipart` |
| a cookie | `crates/nvs-stdlib/src/request.rs` | `cookie` |
| `Range`, `If-Range` and `If-None-Match` | `crates/nvs-runtime/src/conditional.rs` | `conditional` |
| `traceparent` | `crates/nvs-runtime/src/trace_context.rs` | `proxy_headers` |
| `X-Forwarded-For` and `X-Forwarded-Proto` | `crates/nvs-server/src/forwarded.rs` | `proxy_headers` |
| a WebSocket's opening | `crates/nvs-server/src/serve.rs` | `socket_handshake` |
| a WebSocket client's frames | `crates/nvs-server/src/socket.rs` | `socket_handshake` |
| a URI | `crates/nvs-stdlib/src/uri.rs` | `uri` |
| JSON | `crates/nvs-stdlib/src/json.rs` | `json` |
| XML | `crates/nvs-stdlib/src/xml.rs` | `xml` |
| serialized values | `crates/nvs-stdlib/src/serialize.rs` | `serialize` |
| compressed data | `crates/nvs-stdlib/src/compress.rs` | `decompress` |
| Markdown | `crates/nvs-stdlib/src/markdown.rs` | `markdown` |
| HTML that becomes Markdown | `crates/nvs-stdlib/src/markdown.rs` | `markdown_from_html` |
| a pattern and the text it searches | `crates/nvs-stdlib/src/regex.rs` | `regex` |
| a received mail | `crates/nvs-stdlib/src/mail/receive.rs` | `mail_parse` |
| the head of an HTTP reply | `crates/nvs-stdlib/src/http/transport.rs` | `reply_head` |
| an FTP reply | `crates/nvs-stdlib/src/file_transfer/ftp.rs` | `ftp_reply` |
| an FTP listing | `crates/nvs-stdlib/src/file_transfer/ftp.rs` | `ftp_listing` |
| an SSH server's version line and packets | `crates/nvs-ssh/src/transport.rs` | `ssh_packet` |
| an SFTP server's messages | `crates/nvs-ssh/src/sftp.rs` | `sftp_message` |
| a signed token and a remote key set | `crates/nvs-stdlib/src/jwt.rs` | `jwt` |
| an encrypted token | `crates/nvs-stdlib/src/jwe.rs` | `jwe` |
| a passkey's reply | `crates/nvs-stdlib/src/passkey.rs` | `browser_keys` |
| the keys of a push subscription | `crates/nvs-stdlib/src/webpush.rs` | `browser_keys` |
| a zip archive | `crates/nvs-stdlib/src/zip.rs` | `zip_read` |
| CSV | `crates/nvs-stdlib/src/csv.rs` | `csv` |
| HTML that is sanitized | `crates/nvs-stdlib/src/html.rs` | `html` |
| a date's text | `crates/nvs-stdlib/src/time.rs` | `texts` |
| a media type | `crates/nvs-stdlib/src/mime.rs` | `texts` |
| the text of a queue job's id | `crates/nvs-stdlib/src/queue.rs` | `checked_texts` |
| an email address, a domain and a MAC address | `crates/nvs-stdlib/src/validate.rs` | `checked_texts` |
| a TLS server's certificate | `crates/nvs-host/src/tls.rs` | `certificate` |
| the body of an HTTP reply | `crates/nvs-stdlib/src/http/transport.rs` | `reply_body` |
| an event stream | `crates/nvs-stdlib/src/http/stream.rs` | `event_stream` |
| a WebSocket server's frames | `crates/nvs-stdlib/src/http/socket.rs` | `socket_handshake` |
| an OAuth server's reply | `crates/nvs-stdlib/src/mail/oauth.rs` | `mail_replies` |
| an SMTP server's reply | `crates/nvs-stdlib/src/mail/smtp.rs` | `mail_replies` |
| an IMAP server's reply | `crates/nvs-stdlib/src/imap/session.rs` | `imap` |
| a Redis server's reply | `crates/nvs-stdlib/src/cache/redis.rs` | `redis` |
| an LDAP server's reply | `crates/nvs-ldap/src/proto.rs` | `ldap` |
| a PostgreSQL server's reply | `crates/nvs-db/src/pg.rs` | `postgres` |
| a MySQL server's reply | `crates/nvs-db/src/mysql.rs` | `mysql` |
| an SQL Server's reply | `crates/nvs-db/src/tds/framing.rs` | `tds` |
| an xlsx, xlsm, xlsb or ods file | `extensions/spreadsheet/src/read/mod.rs` | `spreadsheet` |
| an xls file | `extensions/spreadsheet/src/read/xls.rs` | `spreadsheet` |
| the formulas of a workbook | `extensions/spreadsheet/src/eval/parse.rs` | `formulas` |
| an existing PDF | `extensions/pdf/src/read.rs` | `pdf_read` |

**The `nvs` binary's own parsers take changed bytes in `cargo test`.** `nvs-cli` has no library, so no
target can import it. A test gives each parser some thousand copies of a valid file, and each copy has a
few changed bytes from a fixed random source (`nvs_repo::Changed`). `cargo test changed_bytes` runs them
all: a package's archive, a signed note, an index file, `package.lock`, `package.toml`, a stored record
of the compile cache, a debug spool file and the frames of the debug adapter and the language server. No
coverage leads these copies, so they reach less than a search does.

**The targets that read outside bytes keep their corpus as seeds.** `cookie`, `decompress`, `json`,
`multipart`, `reply_head`, `request_head`, `uri`, `xml`, `markdown` and `markdown_from_html` each have
the minimized corpus of the earlier searches (`cargo fuzz cmin`) under `fuzz/seeds/<target>/`. So the
replay covers what those searches reached, not only the inputs that failed. A later search adds its
new corpus the same way. A target over the compiler's own input keeps only its hand-written seeds.
`ssh_packet`, `sftp_message`, `ftp_reply`, `ftp_listing`, `hyper_head`, `form_fields`, `conditional`,
`proxy_headers`, `socket_handshake`, `jwt`, `jwe`, `browser_keys`, `zip_read`, `csv`, `html`, `texts`, `checked_texts`, `certificate`, `redis`,
`reply_body`, `event_stream`, `mail_replies`, `imap`, `ldap`, `postgres`, `mysql` and `tds` start from hand-written seeds, and the first search of each adds its corpus. `hyper_head`'s seeds are one input per wire limit of the server's request head and body.

What it spends: a parser bug that no search has found yet waits for the next change to that parser
or the next search a person runs, where a search in every run might have found it sooner. The seeds
are about 21,000 files and 1.2 MB in the repository, and the replay takes about 8 seconds of a debug
`cargo test`. It saves
the 300 s per target that each CI run spent, the nightly toolchain and `cargo-fuzz` install in CI, the
corpus cache, and every red run that was luck.

**Declined:**
- **A fuzz search in every CI run, or in the nightly, as a job that can go red.** A green search says
  only that nothing was found in its time, so the gate passed by chance. A young target found the next
  input in nearly every run, and a loop that waited for a green search never ended.
- **A search that runs but cannot fail the run.** Nobody reads a report that is never red, and it
  spends runner time on every run.
- **Replaying a corpus cached between CI runs.** The cache is not in the repository, so a local run and
  CI would replay different inputs.
