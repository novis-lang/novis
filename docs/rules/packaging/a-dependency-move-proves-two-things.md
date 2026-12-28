The dependency sweep re-runs a battery whose full order and conditional legs are the sweep
procedure's to state. Two of its rules are not negotiable, and this rule fixes them.

**A guard-test failure in `benches/abi-probe/` is never fixed by editing the threshold.** The guards
encode premises other decisions rest on — no native unwinding through JIT frames, what the sandbox
contains, a coroutine round trip's cost class, the regex engine's linear-time bound. If one fails
after a bump, the decision it names is what gets revisited, and the sweep stops until that is done.
The guards run on all three platforms in every CI run.

**A change to the dependency graph regenerates and commits `THIRD-PARTY-LICENSES.txt` in the same
commit.** CI fails otherwise, and correctly: the notice is a licence obligation, not a report
(`rule:testing/attribution-is-diffed-in-ci`). `cargo deny check` and the attribution generator's
`--check` run in every CI run, including the nightly and the release's
(`rule:testing/every-run-runs-every-job`); they are what make a hold, a vendored fork and this rule enforceable
rather than aspirational.

**A crate under `vendor/` is its published release and a recorded patch.** Cargo checks no checksum of a
crate it builds from a path. `data/vendored.json` has the checksum of each release from the index of
crates.io, and one digest per file that we changed or added. `bun nv vendored --check` compares every
file with the release, in CI's `lint` job and in `bun nv ci --check`. `--diff <crate>` prints the patch
for a reader, and `--write` records it. Cost: a new edit under `vendor/` needs one `--write`, and a
machine without the archives downloads them once per run.

**What a release downloads is named by its content.** `bun nv pinned --check` reads the workflows, every
lockfile, `docker/Dockerfile` and the manifest of the editor extension, in CI's `lint` job and in `bun nv
ci --check`. Each action is a full commit id, each image has a digest, and each locked package is from
crates.io or the npm registry and has its hash. So no extension's crate comes from a git address either.
Each write permission of a job is on the list `WRITES` in `tools/nv/cmd/pinned.ts`, with its reason. A
release restores no compiled cache, because any job on `main` may write one. `attest` of `build.yml` is
the one job that signs the archives, and it runs no code of the repository or of a dependency. `publish`
checks those attestations against the commit it was approved for, before it runs any code of the newest
`main`. The extension packs the `files` of its manifest and nothing else. Cost: a release compiles every
crate again on each platform, and a security update of a base image needs a commit. Declined: a floating
tag for the bases, which takes such an update by itself and also anything else that is pushed there.

**`cargo deny` reads every lockfile in the tree, not the root's alone.** The root `Cargo.lock` gets
the whole check: advisories, licences, bans and sources. The eight others get `check advisories`
under the root's `deny.toml`: `extensions/image`, `extensions/intl`, `extensions/pdf`,
`extensions/spreadsheet`, `fuzz`, `tools/covwrap`, `tools/nv-scan` and
`website/guides/highlight-extension`. Licences stay root-only, because what the binary ships is
`gen-attribution`'s to judge. CI's `supply-chain` job and `bun nv ci --check` run all nine, and
`LOCKFILE_DIRS` in `tools/nv/cmd/ci.ts` is the list's home. A lockfile CI does not read can
carry a live advisory nobody sees. Cost: one advisory pass per lockfile, a few
seconds each.
