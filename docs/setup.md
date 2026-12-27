# Setting up a machine

What a machine needs before `bun nv verify` or the acceptance run mean anything. One-time, per
machine, and this file is the whole of it: the install list, then the few things a `git clone` does not
carry. How the repo is *driven* once it is set up — `nv verify`, `nv splice`, WSL one-liners, valgrind,
fuzzing — is [docs/agent/commands.md](agent/commands.md).

**On Windows, WSL is not optional.** That is the step a new machine gets wrong. The rest is a Rust toolchain that installs itself.

**Moving development to another machine is this file and nothing else.** Everything that decides what
happens next is committed — the chain and its live goal, the goal's handoff record — so a clone plus the steps
below lands the new machine where the old one stopped. § *What a clone does not carry* is the part that is
not an install; § *Picking up where the last machine left off* is the order to do it all in.

## The short path

To build the tree and run its tests once, without the loop, this is all a machine needs:

```sh
git clone https://github.com/novis-lang/novis
cd novis
bun install              # Bun, at the version package.json names, from https://bun.sh
cargo build              # rustup installs the pinned Rust on this first cargo command
bun nv verify --fast     # the build and the tests; bun nv verify adds fmt, the .nvst trees and clippy
```

Rust comes from [rustup](https://rustup.rs), and on Windows it also needs the MSVC build tools
(§ *Versions no manifest pins*). The rest of this file is for a machine that runs the whole gate or
the unattended loop: WSL on Windows, Node for the editor extension, Docker for the database tests,
and what a clone does not carry.

## Getting the repository

```sh
git clone https://github.com/novis-lang/novis
```

**Where the tree lands does not matter.** Nothing in the repository hardcodes a checkout path: every tool
that needs the WSL side's `/mnt/<drive>/…` derives it from wherever the repo actually is. Keep it on the
Windows filesystem rather than inside the distro — the native build is the primary one. `bun nv
linux-test` does not run over the slow 9p mount: it syncs its own copy of the tree onto the distro's disk
before each build.

## Every platform

| Need | Why | Check |
|---|---|---|
| Rust, the version pinned in [rust-toolchain.toml](../rust-toolchain.toml) | `rustup` installs it on the first `cargo` command inside the tree — nothing to do by hand. Never a different channel: the pin is what makes three platforms the same compiler. | `cargo --version` |
| The `claude` CLI on `PATH` — **the unattended loop only** | The loop's driver, looper, runs one `claude -p` per session. **An IDE extension does not count.** The VS Code extension carries its own `claude` binary inside its versioned extension directory and never puts it on `PATH`, so a machine that runs Claude Code all day can still have none; `claude install stable`, runnable from that bundled binary, lands one in `~/.local/bin` (`%USERPROFILE%\.local\bin` on Windows) that updates itself independently of the editor. Nothing in the tree itself spawns a session: `nv verify` never does. | `bun -e "console.log(Bun.which('claude'))"` — the CLI's own `--version` can pass on a shell alias that a spawned process cannot see |
| Node.js 20 LTS or newer, with `npm` | `editors/vscode` is TypeScript, and its headless tests — the TextMate grammar snapshots and the LSP protocol round-trip against the real `nvs lsp` binary — are acceptance checks. Without Node they do not fail, they cannot run. Only the machine's native side needs it: those checks run once, not once per leg, so the WSL distro does not. | `node --version`, `npm --version` |
| Bun, at the version `package.json`'s `packageManager` pins, or any version its `engines.bun` range allows | It runs the repository's tools: `bun nv <command>`, from `tools/nv/`. Run `bun install` once after a clone and again whenever `bun.lock` changes. It installs `typescript`, `@types/bun` and `smol-toml` into the git-ignored `node_modules/`. `nv verify`'s `nv` step runs `bun nv selftest`, so a machine without Bun fails the gate. Its Windows installer does not always land on `PATH`. | `bun --version`, then `bun nv selftest` |
| Docker, with Compose — Docker Desktop on Windows and macOS | The floor's database matrix, `bun nv db-matrix --all`, runs each database server in a container, and a goal whose record names `env.docker` stops before its first session when `docker` is not on `PATH` or its daemon does not answer (`tools/nv/cmd/services.ts`). `bun nv bench-proxied` is containers too. `--driver sqlite` needs no container. | `docker compose version` |
| VS Code | Two different things. `@vscode/test-electron` downloads its **own** pinned build into `editors/vscode/.vscode-test/` for the extension-host tier, so a system install is not what that test runs against; the system install is what you drive the extension in by hand. Fetch the test build once (below) and nothing afterwards touches the network. | `code --version` |

Novis generates native code, so "it compiles here" is a weaker claim in this repository than in most. CI
builds all three supported targets — `x86_64-pc-windows-msvc`, `x86_64-unknown-linux-gnu`,
`aarch64-apple-darwin` — and a developer machine is expected to cover two of them (see below).

## Versions no manifest pins

Rust is pinned in `rust-toolchain.toml`, every crate in a `Cargo.toml`, every npm package and Bun in a
`package.json`, and CI's tools in its workflows. The rest have a version only here, which is this list's
one home and the row of [dependency-update.md](agent/dependency-update.md) that `bun nv deps` does not read:

| Tool | Version | Used by |
|---|---|---|
| MSVC build tools, with the Windows SDK | 14.50, SDK 10.0.26100 or newer | linking on Windows |
| `cargo-fuzz` | 0.13.2, on a nightly toolchain | fuzzing, inside WSL on Windows (`bun nv wsl --setup` reads the version from `tools/nv/cmd/fuzz.ts`'s `CARGO_FUZZ`) |
| `valgrind` | the distro's package | the leak sweep and callgrind, inside WSL on Windows |
| WSL's test distro | Ubuntu 26.04 (`IMAGE` in `tools/nv/cmd/wsl.ts`) | every Linux step on Windows |

## Claude Code needs the pointer file

The rules every agent reads live in [AGENTS.md](../AGENTS.md), and the root carries no harness's own file.
Claude Code cannot find that name: its project-doc loader reads `CLAUDE.md`, `.claude/CLAUDE.md`,
`CLAUDE.local.md` and `.claude/rules/`, and nothing else. So the tree ships
[.claude/CLAUDE.md](../.claude/CLAUDE.md), whose whole job is the `@../AGENTS.md` line that inlines the
real file — the import resolves against the directory of the file holding it, which is why the `../` is
load-bearing.

A clone carries it, so there is normally nothing to do. **If it is absent — an older revision, or a machine
that keeps `.claude/` out of git — write it before the first session**, with that import line and nothing
project-specific in it. Without it a Claude session opens with no project instructions whatsoever and reads
like a model that has never seen this repository; the unattended loop fails the same way, because
looper spawns that same `claude` binary. No other harness needs anything here: Codex reads
`AGENTS.md` at the root directly.

## Windows

The primary development platform, and the only one with real setup:

1. **The MSVC C++ build tools** — the linker. The `x86_64-pc-windows-msvc` target has no other.
2. **WSL, with the test distro `bun nv wsl --setup` makes.** Required, not a convenience: three things
   have no Windows story at all — `valgrind`/`callgrind` (no native build,
   `rule:testing/perf-two-mechanisms`), `cargo-fuzz` (needs libFuzzer), and the
   acceptance run's second leg, which exists because a JIT is exactly where a calling-convention
   divergence between two targets hides. § *The test distro* below is the whole setup.
3. **The live service check's task.** `nvs service install`, `start` and `stop` talk to the service
   control manager, which only an elevated process may do, and neither a terminal nor an agent
   session is one. UAC is not weakened for that: `tools/service-live.ps1` registers **one**
   scheduled task, `novis-service-live`, whose only action is that script, elevated, and which its
   owner then starts from any shell with no prompt. From the repository root, once — this is the
   one UAC prompt:

   ```powershell
   powershell -NoProfile -ExecutionPolicy Bypass -File tools\service-live.ps1 -Register
   ```

   From then on the same line without `-Register` runs the check — install, start, a request,
   stop, `sc qc`, the event log, uninstall — and prints what it saw; `-Unregister` takes the task
   away. The task points at the clone that registered it, so a clone moved runs `-Register` again.

### The test distro

Every Linux step on Windows runs in a WSL distro of its own, `novis-test`, which holds nothing but this
repository's caches. Your own distros are never used, and the default distro does not matter. One command
makes it, from the repository root, after WSL itself is installed (`wsl --install --no-distribution` on a
machine that has never had it):

```sh
bun nv wsl --setup        # about 20 minutes the first time
bun nv wsl                # checks it: healthy disk, every tool present
```

`--setup` installs Ubuntu 26.04, the release CI's Linux jobs run on, and runs
[tools/wsl/provision.sh](../tools/wsl/provision.sh) in it. That installs the build packages, valgrind,
Node, Rust as `rust-toolchain.toml` pins it, nightly with Miri and `rust-src`, cargo-nextest, cargo-fuzz
and Bun, each at the version CI reads, and sets `vm.max_map_count` (§ *One sysctl* below). Run it again
after a version bump: it installs only what changed. Nothing in it names a machine, a path or a Windows
user, so every developer gets the same distro.

- **Where its disk goes.** WSL's own default folder, unless the first `--setup` gets `--location <dir>`.
  The disk grows with the target directories; `bun nv disk --deep` reports them.
- **Another name.** Set `NVS_WSL_DISTRO` before every `bun nv` command, for a second clone or a name that
  is taken.
- **Docker.** Turn on Docker Desktop's WSL integration for `novis-test` once (Settings > Resources > WSL
  integration). A second Docker engine inside the distro would share the WSL VM's network with Docker
  Desktop's.
- **When its disk breaks.** Every WSL step checks the disk before it syncs the tree, and stops at the
  first sign of an ext4 error. `bun nv wsl --reset` deletes the distro and makes it again. Only build time
  is lost. `--reset` and `--remove` delete only a distro `--setup` made.

## Linux and macOS

The native build already *is* the second target, so nothing runs in WSL, and `bun nv valgrind` runs
directly. Install a C toolchain and (on Linux) `valgrind` the same way;
`cargo-fuzz` still needs a nightly toolchain, with `rust-src` on it for the same reason the WSL one needs
it. macOS has no valgrind, so the leak sweep is a Linux or WSL machine's job, and so is `tools/tsan.sh`:
`-Zsanitizer=thread` targets `x86_64-unknown-linux-gnu`.

**One sysctl, Linux only.** `bun nv wsl --setup` sets it in the test distro, so this is for a Linux
machine. A task's stack is a
reservation that leaves more than one mapping behind
(`rule:concurrency/a-task-stack-is-reserved-wide-and-pooled`), and a Linux process may hold only
`vm.max_map_count` of those. The stock setting is well under what the release-only test holding a hundred
thousand tasks at once needs, so on an unraised kernel that test fails naming this sysctl — it demands the
kernel rather than shrinking to fit, because a run proving 32k tasks on the platform servers deploy to has
not proved the claim. `nvs serve` itself runs on the stock setting and refuses connections past its share
of it, so for the tree's own work this is only worth doing on a machine that runs the release checks:

```sh
sudo sysctl -w vm.max_map_count=262144                  # until the next boot
echo 'vm.max_map_count=262144' | sudo tee /etc/sysctl.d/99-novis.conf   # across one
```

## What a clone does not carry

Three things sit outside what git tracks. The first is not optional, and neither is the trust flag in the
third if anyone will work in this tree interactively.

1. **The git hooks.** git does not version `.git/hooks`, so `tools/git-hooks/` is inert until this clone
   is pointed at it. One setting enables every hook in that directory, and a hook added there later
   needs nothing more:

   ```sh
   git config core.hooksPath tools/git-hooks
   git config core.hooksPath                   # prints tools/git-hooks when it is set
   ```

   `nv verify` prints a line every run until it is set. There is one:

   | Hook | Refuses | Cleared by |
   |---|---|---|
   | `commit-msg` | a commit message carrying an attribution trailer — [docs/agent/conventions.md](agent/conventions.md) § *A commit message* | deleting the lines it names |

   It is never bypassed with `--no-verify`. On Linux and macOS a hook must also be executable, which
   the repository records; if a checkout lost the bit, `chmod +x tools/git-hooks/*` puts it back.
2. **A git identity**, if the machine has no global one — `git config user.name` and `user.email`. Every
   session ends in commits, so a machine that cannot commit cannot finish one.
3. **Machine-local harness settings.** `.claude/settings.json` is committed and carries the shared
   permission allowlist; `.claude/settings.local.json` is per-machine, is not, and is optional.
   **Trusting the workspace is not.** Until this clone is trusted the committed allowlist is ignored
   entirely — one `Ignoring N permissions.allow entries … this workspace has not been trusted` line, and
   then a prompt for every call the file already allows. Trust is per-machine state in
   `~/.claude.json`: open the tree in an interactive `claude` once and accept, or set
   `projects["<absolute path to the tree>"].hasTrustDialogAccepted: true`. The loop needs it
   too: its sessions run under `--permission-mode auto`, where the allowlist is what lets a session run
   `cargo`, `git commit` and `bun nv` without each call going to the harness's classifier.

CI installs `cargo-deny` and `cargo-geiger`; a development machine needs neither. `cargo-fuzz` is the WSL
side's, above.

## What does not travel, and should not

`.loop/`, `.agent-tmp/`, `.cache/`, `target/` and `.nvs-cache/` are gitignored, and copying one to the new
machine is worse than leaving it: `.cache/select.sqlite` holds what every check was observed to use and
whether it was green *on this machine's build and platform*, and `bun nv select --seed` records it again. `.agent-tmp/` is scratch. A stale
green is what costs a debugging session, so do not archive them "just in case".

## Proving the machine is set up

```sh
bun nv verify                                            # build, fmt, test, the .nvst trees, clippy, the extension
```

The leak check is CI's: its nightly `valgrind` job runs `bun nv valgrind` over every `examples/`
program. On Linux you run it by hand after `cargo build`, with `--nvs target/debug/nvs`.

One more one-time step, because the extension-host tier downloads a VS Code build and the acceptance run
must never go to the network:

```sh
cd editors/vscode && npm ci && npm run test:prepare       # fetches the pinned VS Code into .vscode-test/
npm run test:headless                                     # grammar, contributions, protocol -- no editor
```

## Picking up where the last machine left off

Once those are green, in this order:

1. `git status` and `git log --oneline -5`. The old machine's last session committed everything it did, so
   a clean tree sitting at `origin/main` *is* the handover.
2. **`looper orient --full`** — the live goal, its stage, its handoff and the traps. Step 1 of every
   session, machine move or not ([AGENTS.md](../AGENTS.md)).
3. The live goal's handoff, the `## Handoff` of its file under [goals/](goals/README.md), which the
   orientation prints: where the work stands now, and the next group of slices with the file set they
   share. It is overwritten each session, so it is state rather than history.
4. looper's loop, if the unattended loop is what runs next; what is specific to Novis is
   [docs/agent/coordinator.md](agent/coordinator.md). It is the one thing here that needs a `claude` on
   `PATH` (§ *Every platform*), and the only step above will not have caught its absence.

None of that is machine-specific, which is the point: the handover is the repository.
