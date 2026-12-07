---
looper: 1
title: "TLS, SSH and the registry key are hybrid post-quantum"
summary: "Reached when every TLS session and SSH connection Novis opens offers a hybrid ML-KEM key exchange first and negotiates it with OpenSSL 3.5 and OpenSSH 10, and a registry key signs and verifies a note with Ed25519 and ML-DSA-65 together."
context: [docs/rules/security/one-tls-client.md, crates/nvs-host/src/tls.rs]
stages:
  - id: 1
    title: "every TLS session offers X25519MLKEM768 first, on both ends"
    status: done
    context: [crates/nvs-cli/src/debug/secure.rs, crates/nvs-cli/src/debug/remote.rs, crates/nvs-cli/tests/file_transfer_interop.rs]
  - id: 2
    title: "the SSH client and server offer mlkem768x25519-sha256 first"
    status: done
    context: [crates/nvs-ssh/src/kex.rs, crates/nvs-ssh/src/lib.rs, crates/nvs-ssh/tests/ssh_transport.rs, docs/rules/core-classes/ssh-client.md, crates/nvs-cli/tests/file_transfer_interop.rs]
  - id: 3
    title: "a registry key is an Ed25519 and ML-DSA-65 pair, and a note opens only when both halves verify"
    status: done
    context: [crates/nvs-cli/src/package/note.rs, crates/nvs-cli/src/registry.rs, crates/nvs-cli/src/package/manifest.rs]
  - id: 4
    title: "the rules, the website and the feature proofs"
    status: done
    context: [docs/rules/core-classes/crypto-interop-tier.md, website/src/data/changes.json]
  - id: 5
    title: "the goal is verified once, and every failure is fixed"
    status: done
    gate: true
checks:
  - id: tls-hybrid
    stage: 1
    name: "two Novis ends negotiate X25519MLKEM768, a server without it gets X25519 with no HelloRetryRequest, and a TLS 1.2 session never offers it"
    run: [cargo, test, --test, tls_hybrid]
    tests: [the_shared_provider_offers_the_hybrid_group_first, two_novis_ends_negotiate_the_hybrid_group, a_server_without_the_hybrid_group_gets_x25519_with_no_retry, a_tls12_session_never_offers_the_hybrid_group]
    timeout: 1800
  - id: tls-interop
    stage: 1
    name: "OpenSSL 3.5 negotiates X25519MLKEM768 with the Novis TLS client and with a Novis TLS server"
    run: [bun, nv, linux-test, --test, tls_interop]
    tests: [openssl_s_server_negotiates_the_hybrid_group, openssl_s_client_negotiates_the_hybrid_group]
    timeout: 3600
  - id: ssh-hybrid
    stage: 2
    name: "every key exchange completes with every cipher, mlkem768x25519-sha256 is offered first and agreed, and a hybrid value of the wrong length is refused"
    run: [cargo, test, --test, ssh_transport]
    tests: [every_key_exchange_completes_with_every_cipher, the_hybrid_key_exchange_is_offered_first_and_agreed, a_hybrid_value_of_the_wrong_length_is_refused]
    timeout: 1800
  - id: ssh-interop
    stage: 2
    name: "OpenSSH 10's sshd agrees on mlkem768x25519-sha256 with the Novis SSH client"
    run: [bun, nv, linux-test, --test, ssh_interop]
    tests: [openssh_agrees_on_the_hybrid_key_exchange]
    timeout: 3600
  - id: note-hybrid
    stage: 3
    name: "a hybrid key signs and opens a note, a forged half of either algorithm fails the note, and an Ed25519 key still opens its notes"
    run: [cargo, test, --bin, nvs, --, package::note]
    tests: [a_hybrid_key_signs_and_opens_a_note, a_hybrid_signature_with_a_forged_ed25519_half_is_refused, a_hybrid_signature_with_a_forged_ml_dsa_half_is_refused, an_ed25519_key_still_opens_its_notes, a_hybrid_signer_key_reads_back_from_its_file]
    timeout: 1800
  - id: proofs
    stage: 4
    name: "every feature the goal's work reached has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, post-quantum-hybrids]
    timeout: 1800
  - id: close
    stage: 5
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, post-quantum-hybrids]
    timeout: 900
---

# TLS, SSH and the registry key are hybrid post-quantum

## Why

An attacker who records encrypted traffic today can decrypt it once a large quantum computer exists.
That threat reaches every key exchange now, and it does not wait for the computer: the recording is
the attack. Signatures are different. A forged signature has to be made while it is checked, so only a
signature key that lives for years needs protection now.

The rest of the ecosystem has moved. NIST published ML-KEM (FIPS 203) and ML-DSA (FIPS 204) in August
2024. Hybrid `X25519MLKEM768` is the default key exchange in Chrome, Firefox, Safari, Go 1.24 and later,
OpenSSL 3.5 and Cloudflare. OpenSSH 10 offers `mlkem768x25519-sha256` first. CI's `ubuntu-26.04` and
the WSL distro both ship OpenSSL 3.5.5 and OpenSSH 10.2.

Novis offers none of it:

- **TLS.** Every TLS session uses `rustls` over the `ring` provider (`crates/nvs-host/src/tls.rs:1843`).
  `ring`'s groups are X25519, P-256 and P-384 alone (rustls 0.23.46, `src/crypto/ring/mod.rs:180`).
  `rustls` has ML-KEM only in its `aws-lc-rs` provider, which `Cargo.toml:348` keeps off as a C library
  built by cmake. So every outbound connection, to an API, a database, a mail server or a directory,
  is exposed to recording, and the debug service's mutual TLS is too
  (`crates/nvs-cli/src/debug/secure.rs:248`, `:883`).
- **SSH.** `crates/nvs-ssh/src/kex.rs:13` offers X25519, P-256 and P-384.
  `docs/rules/core-classes/ssh-client.md:123` declines `mlkem768x25519-sha256` until `ring` gains
  ML-KEM. `ring` has no plan to, so the wait has no end.
- **The registry key.** Every registry note is signed by one Ed25519 key, pinned as `DEFAULT_KEY`
  (`crates/nvs-cli/src/package/manifest.rs:95`). It is the one long-lived trust anchor in the tree, and
  replacing it after the fact is a key rollover for every installed client.

`Core\Crypto` stays as it is, and § *Standing decisions* says why.

## Standing decisions

**ML-KEM is `libcrux-ml-kem`, beside `ring`.** Cryspen's crate, Apache-2.0, pure Rust. Its ML-KEM is
formally verified with hax and F* for panic freedom, functional correctness and secret independence.
The same verified code is in OpenSSH, NSS and Firefox. The version is the newest on crates.io when the
row is written (0.0.12 when this goal was written), with only the `mlkem768` parameter set enabled if the
crate's features allow it. It takes its randomness as an argument, so every draw comes from `ring`'s
`SystemRandom`, the generator the handshake already uses. No `getrandom` feature is turned on.
- The workspace row goes beside `ring`'s at `Cargo.toml:933`, with the argued comment every crypto row
  carries. It answers `rule:packaging/a-c-dependency-answers-two-questions` by being pure Rust: the
  session confirms with `cargo tree -e build` that the crate adds no build script that compiles C. If it
  does, that row's comment answers the rule's second question with the verification record above.
- **Fallback:** if `libcrux-ml-kem` cannot be built on one of CI's targets, RustCrypto's `ml-kem` takes
  its place behind the same small module, and the comment says why.
- **Declined:** switching `rustls` to `aws-lc-rs`. It brings back the C and cmake dependency
  `Cargo.toml:348` refused, for one primitive.

**The TLS group is one module, `crates/nvs-host/src/tls/hybrid.rs`.** It implements `rustls`'s
`SupportedKxGroup` for `NamedGroup::X25519MLKEM768` (0x11EC), with `ring`'s X25519 as the classical half.
- The client's share is the ML-KEM-768 encapsulation key (1184 bytes) followed by the X25519 public key
  (32 bytes). The server's share is the ciphertext (1088 bytes) followed by its X25519 key (32 bytes). The
  shared secret is the ML-KEM secret followed by the X25519 secret. ML-KEM comes first in this group,
  unlike `SecP256r1MLKEM768`.
- The server half overrides `start_and_complete`, since the server encapsulates and never sends a key of
  its own first.
- `ActiveKeyExchange::hybrid_component` returns the X25519 half. `rustls` then sends a second, plain
  X25519 share from the same key in the same ClientHello. A server that does not know the hybrid answers
  X25519 at once, with no HelloRetryRequest, and the extra share costs no second key generation.
- `usable_for_version` is true for TLS 1.3 alone, so a session at the 1.2 floor never offers it.

**One provider, and every production config uses it.** `provider()` at `crates/nvs-host/src/tls.rs:1843`
becomes `pub` and returns `ring`'s provider with `kx_groups` set to the hybrid, then X25519, P-256 and
P-384. The three production sites outside `tls.rs` call it: `crates/nvs-cli/src/debug/secure.rs:249`,
`:883` and `crates/nvs-cli/src/debug/remote.rs:534`. Test servers that build `ring::default_provider()`
on purpose (`crates/nvs-stdlib/src/http/transport.rs:6093`, `mail/smtp.rs:1140`, `webpush.rs:993`,
`crates/nvs-db/src/tds/prelogin.rs:700`, `crates/nvs-cli/src/package/git.rs:1205`,
`crates/nvs-host/src/net.rs:2987`) stay as they are. They stand for servers that do not speak the
hybrid, which is the case a client must still handle.

**There is no setting to turn the hybrid off.** A middlebox that drops a large ClientHello is the one
known failure, and the plain X25519 share does not help there. No report of one exists for Novis, and a
setting would be a second behaviour on every platform. A real report opens a new goal.

**SSH follows draft-ietf-sshm-mlkem-hybrid-kex.** The client's `C_INIT` is the encapsulation key followed
by its X25519 key, the server's `S_REPLY` is the ciphertext followed by its X25519 key, and they travel in
messages 30 and 31, the numbers `MSG_KEX_ECDH_INIT` and `MSG_KEX_ECDH_REPLY` already use. The shared
secret `K` is SHA-256 over the ML-KEM secret followed by the X25519 secret, and it enters the exchange
hash and the key derivation encoded as a `string`, not an `mpint` like the ECDH exchanges. That
encoding is the trap: the session reads the draft's section on it before writing the hash. The hybrid
goes first in `KEY_EXCHANGES`, and `Exchange` gains a case. The in-process server half (`crates/nvs-ssh/src/server.rs`) gets the encapsulating
side, so the transport tests run both ends.
- **Declined:** `sntrup761x25519-sha512`. Every server that offers it offers the ML-KEM hybrid too, and
  Streamlined NTRU Prime is not a NIST standard.
- **Declined:** ML-DSA host keys. No SSH standard defines one yet.

**A registry key is a hybrid pair, and a note opens only when both halves verify.**
- **The crate is `libcrux-ml-dsa`, at 0.0.8 or later.** RUSTSEC-2026-0077 was a verification bug in
  0.0.7 and earlier that accepted bad ML-DSA-65 signatures. The session runs `cargo deny check
  advisories` after adding the row. Requiring both halves is the reason a bug like that does not forge
  a note: the Ed25519 half still has to verify.
- **Fallback:** RustCrypto's `ml-dsa`, for the same reason as ML-KEM's fallback.
- **The parameter set is ML-DSA-65**, signing with an empty context string. Its public key is 1952 bytes and its
  signature 3309 bytes. A signer key stores the two 32-byte seeds, the Ed25519 seed and ML-DSA's
  key-generation seed, and derives both keys from them.
- **One key string carries both public keys, and one signature line carries both signatures**, the
  Ed25519 signature first. C2SP signed-note reserves type byte `0xff` for unassigned signature types,
  followed by an identifier unlikely to collide. The session reads the current
  `c2sp.org/signed-note`, uses an assigned byte if one exists for this pair, and otherwise `0xff`
  followed by the identifier `ed25519+mldsa65`. It records the exact bytes in `note.rs`'s module doc.
  The key id follows the rule `key_id` already implements (`crates/nvs-cli/src/package/note.rs:93`),
  taken over the typed key.
- **Callers do not change.** `open` (`note.rs:312`) still takes `&[Verifier]`, and a `Verifier` is
  either kind. `index.rs:360`, `advisory.rs:121` and `DEFAULT_KEY` keep their shape.
- **`nvs registry key` writes a hybrid key and nothing else** (`crates/nvs-cli/src/registry.rs:244`).
  Novis is pre-alpha, so no option keeps the old kind. An Ed25519 key still verifies, so the pinned
  production key keeps working.
- **Go interop holds for Ed25519 keys only.** `note.rs:9` says a key works in Go's `sumdb/note` too. A
  hybrid key does not, and the module doc says so.
- **The production key is not this goal's.** Making the registry's hybrid key, pinning it as
  `DEFAULT_KEY` and re-signing the registry log are the user's steps after this goal. The private key
  lives outside the repository, and no session reads it.
- **Cost:** each note grows by about 4.4 KB of base64 for the signature. Opening a note costs one
  ML-DSA-65 verification on top of the Ed25519 one, per note read, with nothing kept afterwards.

**`Core\Crypto` gains nothing, and its rule says when that changes.** Its symmetric half (AES-256-GCM,
XChaCha20-Poly1305, HKDF, PBKDF2) is already safe against a quantum computer. Its ECDH and signatures are
there for a browser, an identity provider or WebAuthn. None of them uses ML-KEM or ML-DSA yet, so a new
algorithm would have nothing to talk to. RFC 9964 defines ML-DSA for JOSE, so the trigger is WebCrypto
shipping ML-KEM or ML-DSA, or an identity provider issuing RFC 9964 tokens. Stage 4 writes this as a
Declined bullet in `docs/rules/core-classes/crypto-interop-tier.md:60`.

**No new API.** `Response::tls()` (`rule:http-server/a-reply-reports-its-tls-session`) does not gain the
negotiated group in this goal. The tests read it from the `rustls` connection directly.

**Where it is written down.** A new rule fragment,
`docs/rules/security/every-key-exchange-is-hybrid-post-quantum-first.md`, says what every TLS session
and SSH connection offers, in what order, and its cost. Its Declined list holds the
`aws-lc-rs` switch, the off switch and `sntrup761`. `tls/hybrid.rs`'s module doc and the workspace
`Cargo.toml` rows carry the construction and the crate choice. `note.rs`'s module doc carries the hybrid
key's bytes.

**Interop is tested against the real programs, in WSL and on CI's Linux runners.** The two new
interop files are `#[cfg(unix)]` and follow `crates/nvs-cli/tests/file_transfer_interop.rs:19`. Where
`openssl` 3.5 or `sshd` 10 is missing, a case prints why and passes, unless `NVS_INTEROP` is set. CI's
Linux job sets it (`.github/workflows/ci.yml:347`), and `ubuntu-26.04` ships `openssl` and installs
`openssh-server` there. A server whose version cannot do the hybrid fails the case under `NVS_INTEROP`.
It never skips. If looper cannot read test names through `bun nv linux-test`, the session removes the
`tests:` list from the two interop checks and keeps their exit code, and says so in the commit.

**Cost, in the priority ordering's terms.** Security gains the recording threat's fix on every
connection. Latency: about 1.2 KB more in each ClientHello and 1.1 KB more in the server's reply, and one
ML-KEM key generation and decapsulation per handshake, tens of microseconds. No extra round trip, because
of the plain X25519 share. Memory: the ML-KEM decapsulation key, about 2.4 KB, is held from the
ClientHello to the ServerHello, per handshake in flight. Nothing is kept per request. Simplicity: one
module per protocol, and no setting.

**What stops it.** One attempt per item and two sessions per stage. An item that cannot land in one
attempt is written to `### Backlog` with what blocked it.

**An outside worker's uncommitted edits are landed by that worker (d34).** The user decided that the
worker who owns edits in this tree commits them, rustfmt-clean, or stashes them. The loop never
commits, reverts or stashes somebody else's live work, and it claims `DONE` once the tree is clean.

**Lanes.** The stages run in order, on the chain. Stages 1 and 2 share the `libcrux-ml-kem` row that
stage 1 adds, and stage 3 adds its own row beside it, so all three write `Cargo.toml` and `Cargo.lock`.

## Stages

### 1. every TLS session offers X25519MLKEM768 first, on both ends

- [x] `Cargo.toml:933`: the `libcrux-ml-kem` row and its comment, per § *ML-KEM is `libcrux-ml-kem`*.
  The `rustls` comment at `Cargo.toml:338` gains one sentence naming the hybrid group and where it
  lives. `crates/nvs-host/Cargo.toml:55` takes the dependency.
- [x] `crates/nvs-host/src/tls/hybrid.rs:1`: the group, both halves, per § *The TLS group*. It is
  declared beside `mod diagnosis;` at `crates/nvs-host/src/tls.rs:171`.
- [x] `crates/nvs-host/src/tls.rs:1843`: `provider()` is `pub` and sets the four groups. The module doc
  says what a session offers and in what order.
- [x] `crates/nvs-cli/src/debug/secure.rs:249`, `:883` and `crates/nvs-cli/src/debug/remote.rs:534`
  call `nvs_host::tls::provider()`.
- [x] `crates/nvs-host/tests/tls_hybrid.rs:1`: the four tests the check `tls-hybrid` names. The retry
  test reads `handshake_kind()` against a server built over `ring::default_provider()`, and it is
  `HandshakeKind::Full`. Then `cargo test --test tls_hybrid` once.
- [x] `crates/nvs-host/tests/tls_interop.rs:1`: `openssl s_server -groups X25519MLKEM768` on a loopback
  port the test picks, reached by the Novis client. Then an in-process Novis server reached by
  `openssl s_client -groups X25519MLKEM768`. Each case checks the negotiated group by name.
  Then `bun nv linux-test --test tls_interop` once.
- [x] `docs/rules/security/every-key-exchange-is-hybrid-post-quantum-first.md:1`: the fragment, TLS half,
  per § *Where it is written down*. Then `bun nv rules --render` and `bun nv rules --check`, after
  staging the new file.

### 2. the SSH client and server offer mlkem768x25519-sha256 first

- [x] `crates/nvs-ssh/Cargo.toml:43`: takes `libcrux-ml-kem`. The comment above `ring` says the hybrid's
  ML-KEM half is the one primitive not from `ring`.
- [x] `crates/nvs-ssh/src/kex.rs:13`: `mlkem768x25519-sha256` first in `KEY_EXCHANGES`, a new
  `Exchange` case, both halves, `K` encoded as a `string` per § *SSH follows*. The module doc at
  `kex.rs:1` names the draft.
- [x] `crates/nvs-ssh/src/lib.rs:10`: the offer order says the hybrid comes first.
- [x] `crates/nvs-ssh/tests/ssh_transport.rs:75`: the existing loop covers the new exchange unchanged.
  Two new tests beside it, the ones the check `ssh-hybrid` names. Then `cargo test --test
  ssh_transport` once.
- [x] `crates/nvs-ssh/tests/ssh_interop.rs:1`: `sshd -i` started as `file_transfer_interop.rs` starts
  it, the Novis client connects, and `Algorithms::kex` is `mlkem768x25519-sha256`. Then `bun nv
  linux-test --test ssh_interop` once.
- [x] `docs/rules/core-classes/ssh-client.md:123`: the Declined bullet becomes the `sntrup761` bullet
  alone, per § *SSH follows*. The new security fragment gains its SSH half. `.github/workflows/ci.yml:338`'s
  comment names the two new interop files beside `file_transfer_interop.rs`. Then
  `bun nv rules --render`.

### 3. a registry key is an Ed25519 and ML-DSA-65 pair, and a note opens only when both halves verify

- [x] `Cargo.toml:933`: the `libcrux-ml-dsa` row and its comment, per § *A registry key is a hybrid
  pair*. Then `cargo deny check advisories`. `crates/nvs-cli/Cargo.toml` takes the dependency.
- [x] `crates/nvs-cli/src/package/note.rs:37`: the hybrid key type beside `ALG_ED25519`. `Verifier`
  (`:154`) and `Signer` (`:223`) carry either kind, and `sign` (`:284`) and `open` (`:312`) handle both.
  The module doc at `note.rs:1` gains the hybrid's bytes and the Go interop limit.
- [x] `crates/nvs-cli/src/registry.rs:244`: `nvs registry key` writes a hybrid key. Its help text says
  what the key is, held to AGENTS.md § *Text an end user reads*.
- [x] `crates/nvs-cli/src/package/note.rs:492`: the five tests the check `note-hybrid` names, in the
  existing `mod tests`. Then `cargo test --bin nvs -- package::note` once.
- [x] `crates/nvs-cli/src/package/fixture.rs:44` and `crates/nvs-cli/src/package/index.rs:984`: the
  fixtures make hybrid keys, so every registry test runs the hybrid path. A test that pins an Ed25519
  key on purpose keeps it.

### 4. the rules, the website and the feature proofs

- [x] `docs/rules/core-classes/crypto-interop-tier.md:60`: the Declined bullet of § *`Core\Crypto` gains
  nothing*. Then `bun nv rules --render`.
- [x] `website/src/data/changes.json:1`: three `changed` entries, written to AGENTS.md § *Text an end
  user reads*. Outbound TLS and the debug service offer post-quantum key exchange. SFTP offers it.
  `nvs registry key` makes a key with two signatures. Each entry's `features` are the ids
  `bun nv proofs --owed --goal post-quantum-hybrids` names for that work.
- [x] Every page and `about.md` that lists the key exchanges or the registry key's kind is reread and
  stamped with `bun nv site --stamp`. An `Explore` subagent lists them first: a search of `website/`
  and `docs/examples/` for `X25519`, `curve25519`, `key exchange` and `registry key`.
- [x] `bun nv proofs --owed --goal post-quantum-hybrids` names nothing.

### 5. the goal is verified once, and every failure is fixed

- [x] The newcomer review, [prose.md](../agent/prose.md) § *A newcomer reads it*, over the entries and
  pages stage 4 wrote.
- [x] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [x] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Every stage is done, and the full gate was green on the goal's last commit, interop in WSL too.

- The sweep's nightly reds are all run 47642876237's, which the Backlog holds. The production
  hybrid key, its `DEFAULT_KEY` pin and the log re-signing are the user's steps.
- **The tree is dirty.** An outside worker's telemetry removal, 99 paths across `apps/telemetry/`,
  `crates/nvs-cli/`, `data/rules/` and `docs/`. Per d34 no session commits, reverts or stashes
  it, and none claims `DONE` while it is there. Its deletions are staged, so commit a slice with
  `git commit -F <msg> -- <its paths>`. At 10:30 the worker was still writing:
  `docs/reference/tools/10-cli.md`, `docs/examples/tools/cli/nvs-update-check/about.md` and
  `website/src/content/docs/tools/cli/index.mdx` changed that minute, and at 10:35 the tree was
  unchanged, still 99 paths, with no file written after 10:30. The sweep's `floor-debt` log was still the 10:05 run. `looper lint` is
  red on the worker's uncommitted edit of
  `docs/agent/playbook/writing-novis/a-core-cache-memory-value-two-novis-tests-both-write-is-shar.md`
  (it names no path in backticks). That edit is the worker's to fix, and lint is rerun once it lands.
- **`985d6c1495`: a full run's log says why a proof ran red or stayed owed** (`proofNotes`,
  `tools/nv/select/seed.ts`), four lines at most.
- **The sweep's `floor-debt` red ran before `985d6c1495`, so it gives no reason.** It named
  `tests/hostile/core/Db/open/03-a-wait-past-the-time-limit.nvs` and
  `tests/hostile/core/Task-Channel/close/02-a-wait-past-the-time-limit.nvs` red, and left
  `tests/hostile/core/Storage/get/02-an-object-larger-than-the-limit.nvs` owed. Each is green
  alone, and the two wall-time attacks stop at 1006 and 1009 ms of 1000.

### Next

Nothing for this goal's own work, and the chain has no goal after it. No test is expected red.

1. Wait until `git status --short` is empty, which means the telemetry worker has landed its edits.
   Then claim `DONE`. The sweep reruns `floor-debt` over that worker's commits.
2. If `floor-debt` names the same two wall-time attacks again, they are load-sensitive. A wall-time
   stop's sweep line is written when the stop is claimed (`write_wall_sweep_line`,
   `crates/nvs-runtime/src/ctx/safepoint.rs:1722`). `used` is read later, in
   `wall_time_message` (`crates/nvs-runtime/src/ctx/limits.rs:1125`), after the parked request
   thread wakes. Under load that wake can come more than one `POLL_GAP` after the claim, and
   nothing measures it. The `floor-debt` log now has a `select: proof:<path> ran red: <why>` line
   for each red proof, so read it first and fix the check it names. Do not widen `explainedMs` to
   make it pass. A sweep line written where `wall_time_message` reads `used` is that same widening:
   its `late` is `used - limit` by definition, so it would explain every overshoot, including a
   native call that stops polling.

### Backlog

CI reds that are not this goal's work, carried from `lsp-analysis-child`. Each failed a nightly run
before that goal began:

- **Heap growth, Linux, aarch64 and macOS:** `crates/nvs-cli/tests/zero_growth.rs:371` and `:278`
  (every reload, request, failing-request, cancelled and scheduled-job kind) and
  `cold_memory.rs:1061` and `:1101`, and on macOS `crates/nvs-lsp/tests/lsp_zero_growth.rs:149`
  (`a_disk_change_grows_nothing`). The deltas pair up: +1203 in one kind and -1203 in the next,
  +1179/-1179, ±5. So one allocation of about 1.2 KB is in the heap at one rest and not at the next,
  and it lands in a different kind each run. `cold_memory` reads +336 on Windows and aarch64. The
  ignore-case session found `every_request_kind_grows_nothing` green alone in WSL. Run it with the
  verify runner's environment (`NVS_FOOTPRINT_LOG`), and read the playbook's timed-event bullets
  before bisecting. Candidates: the every-minute job clock, the pool idle close
  (`nvs_runtime::pool::close_idle`), and the glibc trim in `alloc::return_freed_memory`.
- **`crates/nvs-codegen/tests/revocable.rs:317`, aarch64 and macOS only:**
  `a_cycle_of_a_map_and_its_member_is_reclaimed_cleanly` holds 550,916 bytes against its 524,288
  ceiling. Find which commit raised it (the contains-index value index is a candidate) and fix the
  growth. Do not raise the ceiling.
- **Miri `nvs-stdlib 16/18`:** in nightly run 47642876237 the shard timed out
  `ext_record::tests::the_resource_classes_stop_at_their_bound_and_the_made_ones_keep_working` at
  300 s, with no Miri error. The mail-pool panic of push run 47674895452 is fixed by
  `61068af12f`, so the next nightly decides whether the timeout remains.
- **`proofs / windows-x86_64 (part 1/2)`, nightly only:**
  `tests/hostile/config/limits-fatal_reserve_time/01-...nvs` used 140 ms against 15 ms, 125 ms
  over, with 115.6 ms explained. Look at whether `used` counts the `onLimit` handler's reserve time
  before `explainedMs` in `tools/nv/proofs/run.ts:414` is touched.

Nightly run 47642876237's other Miri reds were fixed by `192f0c62ee`, and its `asan` red by
`b157d6e824`.
