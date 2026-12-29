# Security Policy

Novis is a language whose selling point *is* a set of security claims — untrusted data cannot reach a
sink, secrets cannot leak, downloaded code does only what it was granted. A hole in one of those claims is
a vulnerability in the language, not a bug in the program that hit it. That is what this policy is about.

## Supported versions

| Version | Supported |
|---|---|
| the latest Pre-Alpha release | yes |
| `main` | yes — fixes land here first |
| everything else | no |

**Novis is Pre-Alpha.** Any release can change the language, and Novis is not ready for production use.
There is no backport branch. A fix ships in the next release.

## Reporting a vulnerability

**Report privately, through GitHub:**
[**Security → Report a vulnerability**](https://github.com/novis-lang/novis/security/advisories/new).

Do not open a public issue, a discussion, or a pull request containing a fix for an unreported flaw — the
patch discloses the bug.

Please include, as far as you have it: the affected component (crate, `Core` class, rule), the version or
commit, a minimal `.nvs` or Rust reproducer, what you expected the boundary to do, and what it did instead.

What to expect:

- **Acknowledgement within 3 days**, an initial assessment within 10.
- **Every security fix gets a GitHub advisory**, whether you reported the flaw or we found it
  ourselves. The advisory names the affected versions and the release that has the fix, and it names
  you as reporter unless you'd rather stay anonymous. A security fix never lands as a plain `fix`
  commit with no advisory behind it.
- **Every security fix gets a CVSS 4.0 score**, as the next section says.
- **Coordinated disclosure, 90 days by default**, shortened once a fix is out and extended only by
  agreement.
- There is no bug bounty. This is a pre-1.0 project with no money behind it; credit is what we can offer.

Good-faith research is welcome and we will not pursue you for it. Test against your own machine: do not
access other people's data, do not run denial-of-service against third parties or public infrastructure,
and do not pivot beyond what is needed to demonstrate the issue.

## Severity

Every security fix gets a [CVSS 4.0](https://www.first.org/cvss/v4.0/specification-document) base
vector and its score, whether you reported the flaw or we found it ourselves. The advisory states the
vector. The release notes list each fix with its score, highest first. The feature's changelog on the
website shows the same score.

- **Every score starts with what the attacker sends or does.** That is a request, a mail, a file or the
  reply of another server, a package, another account on the machine, or another website. A fault that no
  attacker can cause is fixed as a bug and has no score.
- **Base metrics only.** The threat and environmental metrics describe your deployment, so you set them.
- **The worst case of a program that uses the feature as documented.** That is how FIRST's user guide
  scores a flaw in a library. A flaw that needs a particular program pattern or a non-default setting is
  scored with *Attack Requirements: Present* (`AT:P`). Its impact metrics are not lowered.
- **Another request in the same process is part of the vulnerable system.** One request reading or
  changing another's data counts as a high impact on the system itself (`VC:H` or `VI:H`).
- **The score does not decide what is fixed first.** Every security fix comes before other work.

We compute each score with FIRST's reference algorithm (`bun nv cvss <vector>`). How we answer each
metric for Novis is
[`rule:security/a-security-fix-carries-a-cvss-4-0-vector`](docs/rules/security.md#security-a-security-fix-carries-a-cvss-4-0-vector).
A score in your report is welcome, and we check it with the same answers.

## What counts as a vulnerability

The security model is one page: [docs/ground-rules.md](docs/ground-rules.md) § *Security and
isolation*, and each rule there links its reasons. Anything that defeats one of these is in scope:

- **Qualifier bypass** — a `tainted` value reaching a sink unlaundered, a `secret` reaching output, a log,
  a dump, a `Throwable` or serialization, or a sink that should refuse and doesn't
  (`rule:security/sink-predicate`,
  `rule:security/secret-sinks-refuse`,
  `rule:security/unclassified-parameter-refuses-tainted`).
- **Request or isolate boundary escape** — **one request affecting another is a security bug**,
  whatever the effect: reading its data, changing its state or output, or changing what a later
  request on the same worker sees. Anything shared between requests but compiled code is one, and so
  is a poisoned artifact or hot-reload cache
  ([`security/isolate-shares-nothing`](docs/rules/security.md#security-isolate-shares-nothing),
  [`config/a-request-keeps-the-unit-it-resolved`](docs/rules/config.md#config-a-request-keeps-the-unit-it-resolved),
  [`concurrency/cross-request-state-is-explicit`](docs/rules/concurrency.md#concurrency-cross-request-state-is-explicit)).
- **Extension sandbox or capability escape** — a wasm component reaching outside its grant, or a manifest
  loosening the qualifier analysis instead of tightening it
  ([`packaging/an-extension-is-a-sandboxed-wasm-component`](docs/rules/packaging.md#packaging-an-extension-is-a-sandboxed-wasm-component),
  [`security/extension-manifest-only-tightens`](docs/rules/security.md#security-extension-manifest-only-tightens)).
- **Memory unsafety** — any undefined behaviour reachable from safe Novis or from safe Rust, including in
  the eight audited `unsafe` crates, and any JIT miscompilation that emits unsound code.
- **Process-wide impact from one request** — a panic, resource-limit bypass or budget evasion that takes
  down the process or another request instead of dying alone
  ([`rule:programs/memory-priority`](docs/rules/programs.md#programs-memory-priority),
  `rule:errors/escalation-ladder`).
- **A closed door found open** — any route to FFI or native loading, stream wrappers and scheme dispatch,
  cross-request state, or `eval` (`rule:security/closed-doors`).
- **Unsafe protocol or platform defaults** — request smuggling, header or cookie parsing flaws, CSRF/CORS
  defaults that fail open, session-record forgery, a shell string accepted by `Core\Process` or argv
  quoting that recombines, an outbound request that ignores address pinning
  ([`rule:core-classes/process-is-argv-only`](docs/rules/core-classes.md#core-classes-process-is-argv-only),
  [`rule:http-server/allow-url-pins-the-address`](docs/rules/http-server.md#http-server-allow-url-pins-the-address),
  [`rule:http-server/an-unsafe-or-unbounded-default-is-a-defect`](docs/rules/http-server.md#http-server-an-unsafe-or-unbounded-default-is-a-defect),
  [`rule:http-server/a-session-store-answers-six-operations`](docs/rules/http-server.md#http-server-a-session-store-answers-six-operations)).
- **Supply chain** — anything that makes a build produce something other than these sources.

## What does not count

- **A program using a documented escape hatch as documented.** `Core\Html::toSource` with a written
  reason, a capability the operator granted, a launderer applied to the wrong string — that is the
  application's bug. A *missing* refusal is ours.
- **Running adversarial Novis source in-process.** An isolate is exactly as strong as the request boundary
  and no stronger; sandboxed wasm is the boundary for code you must assume hostile
  ([`security/isolate-shares-nothing`](docs/rules/security.md#security-isolate-shares-nothing),
  [`packaging/an-extension-is-a-sandboxed-wasm-component`](docs/rules/packaging.md#packaging-an-extension-is-a-sandboxed-wasm-component)).
- **The built-in server exposed directly to the internet.** It is a development server and a proxied
  origin — no TLS listener, no h2c, no FastCGI
  (`rule:http-server/two-deployments-and-nothing-a-proxy-owns`). Findings that require ignoring that
  are documentation questions.
- **A fault that kills one request and only that request.** That is the design; report it as a normal bug.
- **Scanner output with no demonstrated path**, missing hardening flags with no exploit, and advisories
  against a dependency that is not reachable. Open an ordinary issue instead.

## Dependencies

`cargo deny` gates advisories with **no blanket ignores** ([deny.toml](deny.toml)), Dependabot watches the
tree, and a RUSTSEC advisory or a yanked crate is the one thing allowed to interrupt planned work
([`rule:packaging/the-sweep-is-fired-by-a-human`](docs/rules/packaging.md#packaging-the-sweep-is-fired-by-a-human)).
If you find one we've missed and
it is reachable, report it privately as above; if it isn't reachable, an issue is fine.

## How the claims are checked

[`data/security-claims.json`](data/security-claims.json) is a register of the claims above. It has one
row for each path that could break a claim, such as a sink, a permission, a file with `unsafe` code or a
workflow. Each row names the test or the check that fails when the claim breaks there. CI runs
`bun nv security-claims --check`, which fails when a path has no row or when a named guard does not exist.
Each confirmed finding was also searched for in the rest of the code, by its cause, before it was fixed.

CI runs on four platforms: Linux on x86_64 and aarch64, Windows on x86_64 and macOS on aarch64. On
top of the tests it runs Miri over the front end and the runtime and standard library's unit tests,
ASAN over the JIT-bearing crates, libFuzzer targets, `cargo deny`, and an audit that keeps `unsafe`
out of every crate but the nine that are allowed it: `nvs-runtime`, `nvs-stdlib`, `nvs-codegen`,
`nvs-host`, `nvs-config`, `nvs-cli`, `nvs-db`, `nvs-ext` and the `abi-probe` bench, which no shipped crate
depends on. The roster and each crate's reason are `UNSAFE_CRATES` in
[`tools/nv/cmd/lints.ts`](tools/nv/cmd/lints.ts). The conformance suite also runs many
cases on one shared worker and compares each with its fresh run, and a nightly soak fails when the
memory one worker holds grows with the requests it served.

A release runs the full suite on every platform before it builds. It stops when a fix its notes list
is not in the commit its binaries were built from. Each binary is built with `cargo auditable`, so
`cargo audit bin nvs` checks the exact dependency versions inside it.

None of that is a proof — which is why this file exists.
