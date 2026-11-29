With `[debug] store` on, `nvs test` records each test as one `test` line under its run's trace id,
and `nvs test` and `nvs run` keep the newest 64 KiB of what they wrote to the terminal as the run's
output, in `development` only. `GET /api/run` gives both with the run.

**A test line is one case of the suite.** It has the test's `class`, its method as `name`, the
`file` and `line` it is declared on, its `outcome` (`passed`, `failed`, `skipped` or `flaky`), its
`duration_us` with its retries, and an optional `message`: the first failure for a failed or flaky
test, and the reason for a skipped one, at most 4 KiB. A test that called `exit` is `failed`. A
flaky test is its own outcome, because `rule:testing/runner-is-strict` never reports a retried
test as passed. The lines are written where the suite returns, beside the run's own line
(`rule:testing/a-run-is-recorded-like-a-request`), so a test that runs on another core needs no
writer of its own. A `.nvst` case runs in an `nvs` process of its own and writes its own run.

**The output is what the terminal showed.** Every byte the run writes to standard output or
standard error through its context is kept: `echo`, a dump, the report `nvs test` prints and an
uncaught exception's report. The keeper holds the newest 64 KiB and counts every byte. The run's
line carries the count as `output`, and one `body` line of `of: "output"` carries the kept bytes,
with the offset where they start. A cut inside a UTF-8 character starts at the next character.
`nvs test`'s closing summary and a machine format's document are printed outside the context and
are not kept.

**The run page reads them.** `GET /api/run` gives `tests`, the failed and flaky tests first and
then in the order they ran, at most 5000, so a cut never hides a failure, and `cut.tests`.
`counts` counts every test by outcome. `output` gives the kept bytes as text or base64, their
`offset` and the total `bytes`. The index keeps tests in a `tests` table, deleted with their trace
or by their own time, as an event is. The run's page has a *Tests* tab, with a count of each
outcome and each test's outcome, name, site, duration and message, and an *Output* tab that says
when older bytes were not kept. Each tab shows only when the run has what it draws.

**What it spends:** nothing while `store` is off, and on a server nothing at all, because only
`nvs run` and `nvs test` arm the keeper. With it on, one line per test with at most 4 KiB of
message. In `development`, at most 64 KiB of output per process while the run lasts, and one
`body` line of it per run. Unarmed, each terminal write costs one relaxed load.

**Declined:**
- **Keeping every byte of output.** A long run's output grows with its work, so only the newest
  bytes are kept, which is where a failure's last lines are.
- **Keeping output in production.** A production command's output can hold data its operator
  did not mean to record. Its `Core\Log` lines are recorded, as every run's are.
- **One `test` line written by each test's own core.** The suite's thread already holds every
  verdict in declaration order where it returns, so one place writes them all.
