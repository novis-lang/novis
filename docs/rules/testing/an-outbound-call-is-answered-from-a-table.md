Once a test registers one answer with `Core\Test::answerHttp(string $url, uint $status, {json?, body?,
headers?, tls?})`, **every** outbound call that test makes is answered from the table, and an unmatched
one throws a `LogicError` naming the URL. A `$url` matches exactly, or as a prefix ending in `*`. A later
answer for the same `$url` replaces the earlier one, and
`Core\Test::sentHttp(): array<Core\Test\SentRequest>` hands back what the program sent, in order.

An answer reports no TLS session unless its `tls` option names one:
`Core\Test::tlsSession({version?, cipher?, verified?, subject?, issuer?, expiry?}): Core\Http\TlsInfo`
describes a session over a real leaf certificate for `subject`, signed by a CA certificate for
`issuer`, and every reply that answer serves reports it. A `tls` session on an `http://` URL is a
`LogicError`, because a reply over plain `http` has none.

All-or-nothing is the whole point. A table that answers the calls it knows and lets the rest reach the
network is a suite that passes on a laptop, talks to a partner's production API from CI, and says nothing
about either — so the first registered answer takes the test off the network entirely. A faked call is
still judged where the judging is about *text* — the scheme and the outbound grant, per
`rule:security/outbound-url-is-a-sink` — while resolution and the address check are skipped, there being
no connection for an address to be pinned to
(`rule:http-server/allow-url-pins-the-address`). It files no `http` trace event either: nothing crossed a
network.

`SentRequest` is readonly — `method()`, `url()`, `header()` and `body()` — and nothing on it is
`tainted`, unlike every member of a real reply: a sent request is text the program itself authored, which
is the one question `rule:security/tainted-qualifier` answers. This is what makes the client's own
conformance cases writable with no listener and no outbound grant, the same way
`rule:testing/in-process-request` makes a request testable with no socket; what it cannot reach is
everything below the table — the pool, the framing, a content coding, a redirect hop, a handshake — which
is proved against a loopback origin instead. A described session is what a handshake *reports*, not a
handshake: nothing verifies its chain and no anchor trusts its CA.

**A `secret` the program sent reads back from a `SentRequest` as plain text.** A request is recorded as
the text of its URL, headers and body, and nothing in that text says which part was `secret`. The
record exists only after the program itself called `answerHttp`, which throws in work a server runs, so
no served request reaches it. A test compares the token its client sent, and that is what the record is
for.

`tlsSession` is what puts the seven `Core\Http\TlsInfo` members within a Novis program's reach without
a network, so each has its example, bench and attack (`rule:testing/feature-proofs`), and a test of a
program that audits its outbound sessions can be written. Every option has a default: `TLSv1.3` over
`TLS_AES_128_GCM_SHA256` (`TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256` for `TLSv1.2`, the AES-128-GCM
suite each version uses with the leaf's ECDSA key), verified, subject `CN=example.com`, issuer
`CN=Novis Test CA`, and an expiry 90 days after `Core\Time::now()`, so a test with a fixed clock gets
the same value every run. A cipher must be one this build negotiates over that version; a subject or
issuer takes the keys `CN`, `O`, `OU`, `C`, `ST` and `L`, each at most once; an expiry lies between
1950 and the end of 9999. Anything else is a `LogicError` naming the field. The chain is two
certificates, leaf first, each over a fresh P-256 key, because a real server sends its leaf and an
intermediate and a `peerChain()` example should show that order. A prefix row whose URL names no
scheme is not checked for `http://`.

A command a program runs is answered the same way, with a switch of its own.
`Core\Test::answerProcess(string $path, {stdout?, stderr?, exitCode?})` adds a row matched on the path
exactly, and a later row for one path replaces the earlier one. From the first row on, `Core\Process::run`
starts nothing: it returns the row's result, and a path with no row throws a `LogicError` naming it.
The `process.exec` grant, the refused shell targets, the folder and the environment are still judged
first, so a test reaches no program its code could not start. A bare name is not looked up on `PATH`.
`Core\Test::sentCli(): array<Core\Test\SentCommand>` returns each command run since the first row,
oldest first, with `path()` and `argv()`. A command that threw is recorded too. `Core\Process::spawn`
reads the same rows and starts nothing either. Its handle's `readStdout` and `readStderr` return the
row's output in chunks, `writeStdin` discards what it is given, `wait` returns the row's exit code and
what no read took, and `kill` ends it. An answered child has no `timeout` and files no trace event,
because nothing ran. The two switches are separate: an HTTP row does not stop a real
command, and a process row does not take the test off the network, so a row of one kind never changes
a call of the other.

`answerHttp`, `tlsSession`, `answerSocket`, `answerProcess` and `Core\Test::answerCli` throw a `LogicError` in work
a server runs: a request, a connection, a scheduled fire and a job, outside `nvs test`. A test left in a
served program would otherwise give it replies no host sent. A test, a request or run a test makes, and
a CLI program may call them, because every example and attack that calls a host runs under `nvs run`
and answers itself from this table.

**Outside `nvs test`, only the application's own code reaches the table.** The table belongs to the whole
program. A package with no grants that could fill it would stop the application's requests, commands
and prompts, and `sentHttp` would give it their tokens. So the five members above, `sentHttp`,
`sentSocket` and `sentCli` throw a `LogicError` for a call in a namespace a `[grants]` line matches. The
member cannot see its caller, so the checker hands the application's call a prepared word, as it does for
`Core\Config::set` (`rule:security/package-authority-is-granted-one-line-at-a-time`). A method reference
carries no word and throws too. A package's own tests run under `nvs test` and call every member. The
word costs one constant and one compare per call, and no memory.

- **Memory:** one copy of a described chain, about 1 KB, per registered answer that names a session,
  for the life of the test's context, and a fresh `Core\Http\TlsInfo` per reply that answer serves,
  released with the reply. A process row is its path and its two outputs, and a sent command its
  path and arguments, both for the life of the test's context. An answered `spawn` copies its row's
two outputs once, for the life of the task that holds the handle. A program outside a test pays nothing
  beyond one check of an empty list per `Core\Process` call.

**Declined:**
- **`header()` and `body()` that return `secret` text.** `Core\Test::assertSame` refuses a `secret`, so
  every test of a header or a body would need `Core\Secret::reveal()`, also where nothing was secret.
- **One switch for HTTP rows and process rows.** A test that answers one HTTP call would then fail
  every real command it runs, such as a `git` its fixture needs. Each switch takes the test off the
  one outside world its rows describe.
- **Refusing these members everywhere outside `nvs test`.** Every example, attack and bench that
  calls a host would need a test class around it, and an application that fakes its own calls harms
  nobody but itself.
- **A compile error for a package's call.** The package's own tests make the same call, and the checker
  does not know whether a method runs under `nvs test`.
- **Skipping the Novis proofs for `Core\Http\TlsInfo`.** Rust tests alone leave seven public members
  with no example a reader can learn from, and the audit test above still could not be written.
- **A local TLS test server beside `Core\Test::serverUrl`.** A real handshake would need a certificate
  and trust setup and far more code than reading a session back needs. It stays open as a question of
  its own.
- **The session's fields as a nested bag in `answerHttp`'s `tls` option.** An option is never itself a
  bag, so that form would need a compiler change; a member of its own takes an ordinary bag.
- **Seven flat `tls*` options on `answerHttp` in place of the one `tls` option.** They would give
  that member ten options instead of four.
- **A PEM the test pastes in.** It puts a block of base64 in every example, and one certificate
  compiled into the binary could not show three different uses of `subject`.
