Every run of `ci.yml` runs every job that gates anything, whatever its event and whatever its diff
touched.

A push to `main`, a pull request, the nightly, a manual dispatch and a release's call of the workflow
run the same gating jobs, and no job carries an `if:` that reads the diff. The one exception is a
nightly on a commit a push run already tested, below. One workflow file holds every job,
and a job is never defined twice: a second copy of a suite drifts, and nothing compares the copies.

**The nightly runs the same jobs**, to catch what changes outside the tree on a day with no push: a new
advisory, a new nightly toolchain, a download that moved. No run searches with a fuzzer, and the
inputs the searches found are replayed by `cargo test` (`rule:testing/a-fuzz-search-gates-nothing`).
Miri and the `valgrind` leak check over every `examples/` program run in every push run. The `valgrind` job
is the one run that looks for leaks from end to end. The `asan` job looks for leaks in the runtime's,
the library's and the backend's tests (`rule:programs/memory-comes-back-to-its-baseline`).

**A job whose result gates nothing runs nightly.** The unsafe audit's counts, the comparison's `flood`
row in its smoke form and `build.yml`'s optional musl leg cannot turn a run red, so they run in the
nightly, a dispatch and a release alone, and the `dev` image does not wait for them. A push's run
saves about 60 runner minutes. What it spends: an unsafe count, a flood row or a musl break is seen up
to a day later.

**A nightly does not repeat a tested commit.** When the nightly's commit has a green push run from the
last day, the nightly runs only the jobs that read the outside world: the supply-chain audit, the
nightly-toolchain jobs, the image pulls, and the jobs that run nightly alone. The push run already
passed every other job on the same tree. Such a nightly is still a green `ci.yml` run of its commit,
and the push run it trusted is one too. What it spends: on a quiet day a changed runner image is found
by the next push, not by the nightly.

**A green run of a commit on `main` is the release's proof.** `bun nv release --tested` accepts a green
`ci.yml` run of that commit from a push, the nightly or a dispatch, and `release.yml`'s `test` job then
skips beside it. A pull request's run does not count: it tests a merge, not the commit.

**Every run builds the release binaries** through `build.yml`, with no version, and keeps the archives
as its artifacts, so a tester can take any commit's binaries from its run. Its `release-version` job
runs the release's version step on the next patch version in its own working copy and writes nothing
back. A green run of a push to `main` publishes the `dev` image through `image.yml`, from that run's
Linux archives, so the image never names a commit CI failed. A newer push to `main` cancels the older
push's run still going (`rule:testing/one-run-on-main`), and the newer run tests every commit the
cancelled one did.

What it spends: about 1,030 to 1,280 runner minutes per run, where a push run that skipped the jobs its
diff could not reach took about 620. The extra jobs run on Linux. A run may wait behind GitHub's limit
of 60 concurrent jobs. It spends nothing from security, latency or the simplicity of the language, and
no table of paths has to be kept in step with what each job reads.

`tools/nv/test/ci-push-builds.test.ts` guards the build, the version step and the `dev` image.

**Declined:**
- **Path lanes, which run only the jobs a diff reaches.** A lane table that missed an input let a red
  commit through, and a green push run that skipped jobs did not prove a release.
- **A separate workflow for the development build.** It is a second workflow and a second trigger for
  the same build `ci.yml` already runs.
- **A workflow-level path filter.** A workflow it filters out never reports, so a required status check
  on it waits forever.
