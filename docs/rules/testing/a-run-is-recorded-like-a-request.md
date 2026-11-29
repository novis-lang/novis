With `[debug] store` on, a scheduled job, a queue job and a command run are each recorded as one `run`
line, and its events, dumps and logs carry its trace id, so the viewer shows a run as it shows a
request.

A `run` line has `of` (`schedule`, `queue` or `command`), `name`, `start_us`, `duration_us` and
`outcome` (`ok`, `failed` or `cancelled`), and optional `memory_peak`, `memory_limit` and
`exception`, whose shape is the request's
(`rule:testing/a-recorded-exception-keeps-its-frames-and-never-a-value`). Its `name` is the
schedule's name, the queue job's script, or the command (`run` or `test`) and its script. A run
draws a trace id where it starts, as a request does, so every line it writes joins it. The field
table is `rule:testing/the-debug-stream-reaches-the-service-through-the-disk`'s.

**Where each kind of run writes it.** Each is a point where the runtime already knows the run's
outcome, so no new branch runs while `store` is off:

- a scheduled run, where its outcome already counts in `nvs_schedule_runs_total`
  (`crates/nvs-server/src/metrics.rs`);
- a queue job, where the worker settles an attempt as succeeded, failed or dead-lettered
  (`crates/nvs-cli/src/worker.rs`), one line per attempt;
- a command run, where the program's task ends, after its exit hooks and its session's
  write-back, so every event it filed is in (`crates/nvs-cli/src/main.rs`, `run_run`). A run
  whose task was cancelled is `cancelled`, and an `exit` with code `0` is `ok`;
- `nvs test` of a program's `#[Test]` methods, once per invocation, where the suite returns
  (`crates/nvs-cli/src/runner.rs`), named `test` and the entry file, and `failed` when a test
  failed. A `.nvst` tree writes no line of its own, because each case runs in an `nvs` process
  of its own, which writes its own line.

**The Runs view.** The viewer has a Runs view beside Requests: the same list, filters and paging,
and the same page with its tabs, without the Request and Response tabs, because a run has neither.
`GET /api/run` gives a run's profiles, copies and coverage by its trace id alone, because a run
owns its whole trace. The Timeline tab lists the profiles and copies, as a request's does, and the
Coverage tab shows when the run's lines were counted.
The index keeps runs in a `runs` table of their own
(`rule:testing/the-debug-index-holds-what-the-viewer-reads-for-a-bounded-time`). A long run's
oldest records are deleted first. When the index has deleted records from after a run started, the
run's page says the time before which they were deleted.

- **Memory:** nothing while `store` is off. With it on, one `run` line built per run, where today
  that run writes none.

**Declined:**
- **A run written as a `request` line with a made-up method.** Every list, filter, route view and
  count would then need to know the fake method and leave it out, and a run has no status, path or
  route to fill the request's required fields with.
- **A `run` line for each scheduled tick that does not start a job.** It records no work, and a
  schedule that ticks every second would fill the spool cap with nothing.
- **The run list saved as a filter.** The viewer's saved view and its `view` setting would each
  gain a value, and nothing has asked for it. A saved filter names a request list.
- **A cursor for an exception group's runs.** The group's first page lists at most `limit` of its
  newest runs, as plain links beside its requests. A group's runs are few next to its requests.
