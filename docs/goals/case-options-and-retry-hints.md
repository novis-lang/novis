---
looper: 1
title: "every text search takes the case options, and every client error tells a job when to retry"
summary: "Reached when every Core\\Str member that searches or compares text takes ignoreCase and ignoreCaseByLetter, a database deadlock or an HTTP 429 in a job waits as a mail TryLater does, a dead-lettered job can be listed and retried, and the website explains the hybrid key exchange and the idle times."
context: [crates/nvs-stdlib/src/str.rs, crates/nvs-runtime/src/throwable.rs, crates/nvs-stdlib/src/queue.rs, docs/rules/core-classes/ignore-case-folds-and-by-letter-lowercases.md, docs/rules/concurrency/attempts-are-finite-and-a-dead-letter-is-kept.md]
stages:
  - id: 1
    title: "the nine Core\\Str members that search text take both case options"
    status: done
    context: [crates/nvs-types/src/case_options.rs, crates/nvs-ir/src/forms.rs]
  - id: 2
    title: "a deadlock and an HTTP 429 give a job its wait, and a dead-lettered job can be listed and retried"
    status: done
    context: [crates/nvs-cli/src/worker.rs, crates/nvs-cli/src/queue.rs, crates/nvs-stdlib/src/http.rs, crates/nvs-db/src/conn.rs]
  - id: 3
    title: "the option is maximumOutput, a test reads the commands a program ran, and the declined line is written down"
    status: done
    context: [crates/nvs-stdlib/src/test.rs, tools/nv/cmd/names.ts, docs/rules/core-classes/html-attributes.md]
  - id: 4
    title: "every new member has its feature proofs, and the website explains the hybrid key exchange and the idle times"
    status: open
    context: [crates/nvs-config/src/default.toml, docs/rules/security/every-key-exchange-is-hybrid-post-quantum-first.md]
  - id: 5
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: case-options
    stage: 1
    name: "contains, startsWith, endsWith, countOf, before, after, afterPrefix, beforeSuffix and split each take ignoreCase and ignoreCaseByLetter and agree with indexOf under the same option"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/core/str-every-search-takes-the-case-options.nvst]
    timeout: 1800
  - id: retry-hints
    stage: 2
    name: "a job that throws a deadlock waits at least one second, a job that throws for an HTTP 429 waits what Retry-After says, and a dead job is listed and runs again after a retry"
    run: [cargo, test, --test, queue_sqlite]
    tests: [a_deadlock_in_a_job_waits_at_least_a_second, a_retry_after_response_gives_a_job_its_wait, a_dead_job_is_listed_with_its_last_error, a_retried_dead_job_runs_again_with_its_attempts_reset]
    timeout: 1800
  - id: queue-commands
    stage: 2
    name: "nvs queue list --state dead prints one line per job, and nvs queue retry with an id moves the job back"
    run: [cargo, test, --test, queue_cmd]
    tests: [queue_list_prints_one_line_per_job_in_the_state, queue_retry_moves_a_dead_job_back]
    timeout: 1800
  - id: names
    stage: 3
    name: the naming check is green with maximumOutput and the new members
    run: [bun, nv, names, --check]
    timeout: 600
  - id: proofs
    stage: 4
    name: "every feature the goal's work reached has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, case-options-and-retry-hints]
    timeout: 1800
  - id: close
    stage: 5
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, case-options-and-retry-hints]
    timeout: 900
---

# every text search takes the case options, and every client error tells a job when to retry

## Why

The review of 0.0.7 looked at how the release's new features fit the rest of the language. Three of
them stop halfway.

**The case options.** 0.0.7 gave `Core\Str` the options `ignoreCase` and `ignoreCaseByLetter`
(`rule:core-classes/ignore-case-folds-and-by-letter-lowercases`). Six members take them: `indexOf`,
`lastIndexOf`, `compare`, `equals`, `replace` and `replaceAll` (`crates/nvs-stdlib/src/str.rs:298`,
`:312`, `:336`, `:350`, `:495`, `:510`). Nine members that search the same way do not: `contains`
(`:254`), `startsWith` (`:264`), `endsWith` (`:274`), `countOf` (`:326`), `before` (`:364`), `after`
(`:378`), `afterPrefix` (`:392`), `beforeSuffix` (`:405`) and `split` (`:431`).
`Core\Str::contains($text, 'a', { ignoreCase: true })` is E0402, checked by the review. A user who
learned the option on `indexOf` writes `indexOf(...) != null` to get a `contains`.

**The retry hints.** A job that throws `Core\Mail\SendError` with the kind `TryLater` waits as long as
the mail server asked (`rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`). The queue
knows three classes for this: `Core\Mail\SendError`, `Core\Queue\TryLater` and `Core\Queue\GiveUp`
(`Thrown::retry`, `crates/nvs-runtime/src/throwable.rs:887`, read by `next_after`,
`crates/nvs-cli/src/worker.rs:1750`). Two other clients have errors that say the same thing and give
the queue nothing:

- A database deadlock is known to the driver (`DbErrorKind::Deadlock`, `crates/nvs-db/src/conn.rs:617`,
  from SQLSTATE `40P01` at `crates/nvs-db/src/pg.rs:1556` and error 1213 at
  `crates/nvs-db/src/mysql.rs:1507`). A job that hits one retries on the plain schedule.
- `Core\Http\Response` (`crates/nvs-stdlib/src/http.rs:1869`) has no member for the `Retry-After`
  header. The client reads the header for its own retries
  (`crates/nvs-stdlib/src/http/transport.rs:2946`), and a program has to parse it by hand.

**Dead jobs.** A job that used all its attempts is kept in the `dead_letter` table
(`crates/nvs-stdlib/src/queue.rs:205`). `Core\Queue::status` (`queue.rs:2447`) reads one job by its
id, and `stats` (`:2476`) counts. No member lists the dead jobs, none runs one again, and `nvs queue`
has one subcommand, `migrate` (`crates/nvs-cli/src/queue.rs:84`). An operator with a dead job needs
SQL.

Four smaller things:

- The option `maxOutput` (`queue.rs:2270`, `:2430`, `:2656`) is the one option in `Core` that
  abbreviates, against `rule:core-api/members-are-full-words`.
- `Core\Test` reads what a program sent as mail, HTTP and socket traffic (`sentMail`, `sentHttp`,
  `sentSocket`, `crates/nvs-stdlib/src/test.rs:882`, `:939`, `:968`). It has no member for the
  commands a program ran.
- The website has no page that explains the hybrid key exchange 0.0.7 turned on
  (`rule:security/every-key-exchange-is-hybrid-post-quantum-first`), and none that lists the idle
  times a server acts on.
- In `crates/nvs-config/src/default.toml`, the comments of a mail pool's `max` (`:1014`) and of
  `connections` under `[mail.default.limits]` (`:1041`) describe two bounds on the same thing, and
  neither names the other.

## Standing decisions

**All nine members take both options, with the code the six use.** Each gets the option table the six
have (`IGNORE_CASE`, `IGNORE_CASE_BY_LETTER`, `str.rs:1747`, `:1754`) and goes through `case_option`
and `case_mapped_text` (`str.rs:2991`, `:3065`). No member gets matching code of its own. A call with
no option compiles to what it compiles to today, so it costs nothing. A call with an option costs what
`indexOf` with that option costs.

- **Usability.** One rule for the whole class: a member that looks for text takes the options.
- **Simplicity.** Nine more option tables, no new concept.
- **`split`.** The separator is matched under the option, and the parts keep their own case.
- **W1040 covers the search members, and I1001 does not.** `contains`, `startsWith` and `endsWith`
  over a `lower`, `upper` or `fold` call with a literal needle the mapping changes, and no option
  bag, raise `W1040` (`check_mapped_search`, `crates/nvs-types/src/case_options.rs`): the call is
  always `false`, and the help names the option. No `I1001` and no forms row for a search of two
  mapped strings: the table holds only same-result rows, and `contains(lower($a), lower($b))` tests
  grapheme boundaries in the lowered text, which the option tests in the original. An info that
  says "the same result" where the result can differ costs correctness for no gain. Both rules say
  so.

**`Core\Arr` gets no case option.** An array search compares values, not text, and an option that
applies to the string elements alone would be a second kind of equality. The rule's Declined list
says so.

**A deadlock is a retry hint with a floor of one second.** `Thrown::retry` gives
`Retry::After(1 s)` for a `Core\Db\DbError` whose kind is a deadlock or a serialization failure. The
plain backoff still applies on top, as it does for a mail hint (`retry_after_hint`, `queue.rs:1393`).
The session checks that SQLSTATE `40001` maps to a kind first, and adds the mapping in
`crates/nvs-db/src/conn.rs:1697` if it does not. A general interface that any class could implement to
give a hint stays declined, as the rule says: the queue reads classes of `Core` alone.

**`Core\Http\Response::retryAfter(): ?Core\Time\Duration`.** It returns the wait the `Retry-After`
header gives, for both forms of the header, the seconds and the date. It returns `null` when the
header is missing or cannot be read. A date in the past gives a zero duration. The queue does not read
it by itself, because a response is not an error. A job writes
`throw new Core\Queue\TryLater($response->retryAfter() ?? ...)`, and the `about.md` shows that line.
The name is checked with `bun nv names --check` before the member is written.

**Two members and two commands for dead jobs.**

- `Core\Queue::jobs(string $queue, Core\Queue\State $state, int $limit): array<Core\Queue\JobStatus>`
  returns at most `$limit` jobs of that queue in that state, newest first. The queue is a parameter
  as it is for `stats`. The limit is required and is 1 to 1000, so no call reads a whole table by
  accident. `JobStatus` gains `id(): Core\Queue\Id`, so a listed job can be retried.
- `Core\Queue::retry(Core\Queue\Id $job): bool` moves a dead job back to waiting with its attempts at
  zero. It takes the receipt, as `delete` does, so a guessed number reaches no job. It returns
  `false` when no dead job has that receipt.
- **Both ask `queue.purge`**, as `delete` and `purge` do. A listing returns other jobs' receipts, and
  without the grant any request could cancel or rerun another's work.
- **The dead-letter table keeps a job's `grants` and `limits`.** Without them a retried job would
  run at the worker's ceiling, wider than it was pushed. Two nullable columns per dead row. A row
  dead-lettered before the columns existed has `null` in both, and a retry of it runs at the
  ceiling, as a row pushed before grants existed does. Pre-alpha, so no migration note.
- **A retried job's dedupe key** is put back only while no pending job holds it. Otherwise the job
  is moved with no key.
- `nvs queue list --state <state> [--limit N]` prints one line per job: id, class, attempts, and the
  last error's first line. The default limit is 50. `nvs queue retry <id>` calls the second member.
- **Security.** Both commands run as the operator, against the connection `nvs queue migrate` already
  takes. A job's error text is printed through the function that escapes control characters, which
  `mail-queue-hardening` moves to a shared place.
- **Memory.** A list holds at most `$limit` rows. **Simplicity.** Two members beside `status` and
  `stats`, and two columns on the dead-letter table.

If `bun nv names --check` refuses `jobs` or `retry`, the session takes the name it accepts and records
it here.

**`maxOutput` becomes `maximumOutput`.** Pre-alpha, so the old name is not kept. The changelog entry
is the record. `tools/nv/cmd/names.ts` applies the full-word rule to option fields (`:64`), and the
item finds why `maxOutput` passed and closes that.

**Every option that put a math name inside a longer name is renamed with it.** `maxOutput` passed
because `names.ts` judged option fields for truncations alone and never for a math name inside a
longer name, which `rule:core-api/members-are-full-words` refuses in an option field name too. With
the check closed, it named 22 more: `maxDepth` (seven JSON members), `maxAge` (`addCookie`,
`Jwt::verifyIssued`), `tlsMinVersion` (the HTTP client, `Db::open`, `Ldap::open`), `maxDuration`
and `maxMessage` (`openStream`, `openSocket`). Loosening the check would keep a rule nobody enforces,
so they become `maximumDepth`, `maximumAge`, `tlsMinimumVersion`, `maximumDuration` and
`maximumMessage`. Pre-alpha, so no old name is kept. The `[limits]` and `[tls]` config keys
(`max_output`, `min_version`) are snake_case config keys, not option fields, and keep their names.

- **Usability.** One rule with no exceptions; a few more characters at each call that names one.
- **Performance and memory.** None: an option name is resolved at compile time.

**`Core\Test::sentCli`.** The first item checks whether a run of `Core\Cli` under a test is recorded
the way mail, HTTP and socket traffic are. If it is, `sentCli` returns the recorded commands in the
shape `sentHttp` gives. If nothing is recorded, the member is not written, and `### Backlog` says what
a recording would need. **Checked in stage 3: nothing is recorded**, so `sentCli` is not written.
`Core\Process` spawns for real under a test, and `nvs_runtime`'s `AnswerTable`
(`crates/nvs-runtime/src/ctx/answers.rs`) records HTTP and socket traffic alone.

**`allowAnyUrl` stays a boolean.** The review asked whether it should be a list of schemes. A list
moves the decision of what is safe into every call. The Declined list of
`rule:core-classes/html-attributes` (`docs/rules/core-classes/html-attributes.md:89`) says so.

**The three `nvs queue` commands are one reference chapter and one feature.** `migrate`, `list`
and `retry` work on the same tables with the same connection, so one chapter of
`docs/reference/tools/10-cli.md` says what all three do, and its feature
(`tools:cli/nvs-queue-migrate-nvs-queue-list-and-nvs-queue-retry`) owes one set of proofs where
three features would owe three. The tests' `covers:` markers name it.

**Pages.** One handwritten page under the website's production guides on encrypted connections: what
the hybrid key exchange is, that it is on with no setting, and what a peer that does not know it gets.
One section in `website/src/content/docs/guides/production/limits-and-logs.mdx` that lists every idle
time a server acts on and the setting for each. Both follow AGENTS.md § *Text an end user reads*.

**Website.** `website/src/data/changes.json` entries: `changed` for each of the nine `Core\Str`
members, `new` `Core\Http\Response::retryAfter`, `new` `Core\Queue::jobs`, `new` `Core\Queue::retry`,
`new` `nvs queue list`, `new` `nvs queue retry`, `changed` `Core\Queue` (a deadlock waits), `changed`
for each member whose option was renamed (`maximumOutput`, `maximumDepth`, `maximumAge`,
`tlsMinimumVersion`, `maximumDuration`, `maximumMessage`). `Core\Test::sentCli` is not written.

**What stops it.** One attempt per item and two sessions per stage. An item that cannot land in one
attempt is written to `### Backlog` with what blocked it.

**Lanes.** Stage 1 owns `str.rs`. Stage 2 owns the queue and runs after `mail-queue-hardening`, which
edits `worker.rs` and `capped`. Stage 3 is small and shares `queue.rs` with stage 2, so it runs after
it. Stage 1 may run as a side goal.

## Stages

### 1. the nine Core\Str members that search text take both case options

- [x] `tests/conformance/core/str-every-search-takes-the-case-options.nvst:1`: each of the nine
  members with each option, on ASCII text, on `ß` and `ẞ`, and on the Turkish dotless `ı`, against the
  answer `indexOf` gives under the same option. Written first.
  - [x] the case written, every line `agrees=true`
  - [x] its output read by hand and written into `--EXPECT--`
- [x] `crates/nvs-stdlib/src/str.rs:254` to `:431`: the nine option tables and the shared matching
  code. `rule:core-classes/ignore-case-folds-and-by-letter-lowercases`.
  - [x] option tables and reference cards for the nine
  - [x] `prefix_end` and `suffix_start` for the four edge members
  - [x] `rfind_in` returns the match length, and `split` searches the whole subject
  - [x] the unit tests' calls take the new arity, and `every_search_member_takes_both_case_options`
- [x] `crates/nvs-types/src/case_options.rs:60` and `crates/nvs-ir/src/forms.rs:1601`: W1040 and I1001
  cover the nine.
  - [x] decide what "cover" means for a search member (see `## Standing decisions`)
  - [x] a warning in `case_options.rs`, `check_mapped_search`
  - [x] the warning's tests in `crates/nvs-types/tests/mapped_literal.rs`; a conformance case pins
    output and errors, never a warning
- [x] `docs/rules/core-classes/ignore-case-folds-and-by-letter-lowercases.md:1`: the rule lists
  fifteen members, and its Declined list has `Core\Arr`.

### 2. a deadlock and an HTTP 429 give a job its wait, and a dead-lettered job can be listed and retried

- [x] `crates/nvs-runtime/src/throwable.rs:887`: the deadlock hint, with
  `a_deadlock_in_a_job_waits_at_least_a_second` in `crates/nvs-stdlib/tests/queue_sqlite.rs`.
  `rule:concurrency/attempts-are-finite-and-a-dead-letter-is-kept`.
  - [x] SQLSTATE `40001` already maps to `SerializationFailure`, and SQLite's busy refusal to `Deadlock`.
  - [x] `Thrown::retry` reads `Core\Db\DbError`'s kind slot, with the ordinals held by a unit test.
  - [x] The test meets a real SQLite writer conflict and checks the wait.
  - [x] The rule states the hint and declines the interface.
- [x] `crates/nvs-stdlib/src/http.rs:1869`: `retryAfter`, with its reference card and
  `a_retry_after_response_gives_a_job_its_wait`.
  - [x] `retry_after_wait` in `http/transport.rs` is the one reader, shared with the client's retry.
  - [x] the member, its card, and the test; `names --check` green.
- [x] `crates/nvs-stdlib/src/queue.rs:2447`: `jobs` and `retry` beside `status`, with their reference
  cards and the two tests. `rule:concurrency/queue-members` is renamed or rewritten for the
  member count it now has.
  - [x] the statements in four dialects (`JOBS_*`, `JOBS_DEAD_*`, `REQUEUE_*`) and the roster rows.
  - [x] the members, `JobStatus::id`, the cards, and the `queue.purge` grant.
  - [x] the tests in `queue_sqlite.rs`, and the rule renamed to `queue-members`.
- [x] `crates/nvs-cli/src/queue.rs:84`: `list` and `retry`, with their help text and
  `crates/nvs-cli/tests/queue_cmd.rs`. The help follows AGENTS.md § *Text an end user reads*.
  - [x] `nvs_stdlib::queue::listed` and `requeued` share the members' statement code.
  - [x] the two subcommands, their help, and the block resolution `migrate` shares.
  - [x] the two tests in `queue_cmd.rs`, green on SQLite, and the rule states both commands.

### 3. the option is maximumOutput, a test reads the commands a program ran, and the declined line is written down

- [x] `crates/nvs-stdlib/src/queue.rs:2270`, `:2430` and `:2656`: the option's name. An `Explore`
  subagent lists every use in `docs/examples/`, `tests/` and `benches/` first.
  `rule:core-api/members-are-full-words`.
- [x] `tools/nv/cmd/names.ts:64`: the check refuses `maxOutput`, and `bun nv names --check` is green.
  It named 22 more options, each renamed as § *Every option that put a math name …* says.
- [x] `crates/nvs-stdlib/src/test.rs:939`: the check and the member of § *`Core\Test::sentCli`*.
  Nothing is recorded, so no member; `### Backlog` says what one needs.
- [x] `docs/rules/core-classes/html-attributes.md:89`: the declined line for `allowAnyUrl`.
- [x] `crates/nvs-config/src/default.toml:1014` and `:1041`: each comment names the other key, unless
  `mail-queue-hardening` already wrote them.

### 4. every new member has its feature proofs, and the website explains the hybrid key exchange and the idle times

**Split:** writing subagents write the feature proofs, one per member: `retryAfter`, `jobs` and
`retry`. Their folders are disjoint. None of them builds, and the session builds once they all
end. The nine changed `Core\Str` members get one more example each from one further subagent.

- [x] For each new member: `about.md`, three examples, one bench with its growth, one attack and the
  tests from Novis and from Rust, at the paths `bun nv proofs --id '<feature>'` prints.
  `rule:testing/feature-proofs`.
  - [x] `retryAfter`, `jobs`, `JobStatus::id` and `retry`, each green under `proofs --run`
  - [x] one more example for each of the nine `Core\Str` search members
- [x] The two commands' pages and their help in the binary. The three `nvs queue` commands are one
  chapter of `docs/reference/tools/10-cli.md`, so one feature
  (`tools:cli/nvs-queue-migrate-nvs-queue-list-and-nvs-queue-retry`) with its own proofs.
- [x] The two handwritten pages of § *Pages*. Both cover no feature, so there is nothing to stamp.
- [x] `website/src/data/changes.json:1`: the entries of § *Website*.
  `rule:testing/every-change-reaches-the-website`.
- [ ] `bun nv proofs --owed --goal case-options-and-retry-hints`, and every proof it names is written.
  - [x] every `about`, `examples`, `hostile` and `tests` proof
  - [ ] `perf`: `--record-perf` for every stale group
  - [ ] `reviewed`: the newcomer review of every changed text, then `site --review --stamp`
    - [x] six reader batches over the 115 texts, every finding fixed, 114 stamped
    - [ ] the 44 texts still listed: review, fix, stamp

### 5. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1, 2 and 3 are done, and stage 4's writing is done. Every `about`, `examples`, `hostile`
and `tests` proof the goal owes is written and green under `proofs --run --nvs
target/release/nvs.exe`. Its new conformance cases pass by name. The nightly-run fixes (e17d1c282c
to 06fb5b8151) are still not pushed, and the sweep still lists that run (48605834825).

The last session:

- **Newcomer review** (2abba36f7c). Six `reader` batches reviewed the 115 texts `site --review`
  listed. Five writers fixed every finding in the texts, and 114 are stamped. The Http client
  cards' `RuntimeError` text is still one entry per class: `crates/nvs-cli/tests/meta.rs:149`
  asserts that convention, so a split into two entries was merged back.

- **Before it:** the proofs, the two pages and `changes.json`'s seven entries (`site --check
  changes` green). The deadlock entry names `Core\Db\DbError`, because `Core\Queue` is not a
  roster feature.

### Next

Stage 4's check, `bun nv proofs --gate --goal case-options-and-retry-hints`, is red for two kinds
of proof alone:

1. **`reviewed`: 44 texts left.** `bun nv site --review` lists them. They are:
   - the 36 `.nvs` examples under `docs/examples/core/Queue*/` other than `jobs`, `retry` and
     `JobStatus/id`, whose setup comment about `nvs queue migrate` and a database not saved to
     disk was reworded in every file;
   - `tests/hostile/core/Queue/retry/01-jobs-it-may-not-retry.nvs`, whose findings are still
     open: "The retry should not break the rule of one waiting job per key" (state the rule),
     "The id still names `other`" (unclear), and "token" (define it as the random part of the id,
     as `tests/hostile/core/Queue-JobStatus/id/01` does);
   - `help:Core\Http\Identity::read` and the `compare`, `equals`, `indexOf`, `lastIndexOf`,
     `replace` and `replaceAll` cards of `Core\Str`, which took the rewritten shared texts.

   Brief two or three `reader` batches with `site --review --brief <key>...`, fix, then stamp.
   Leftovers a reader named outside the batch: `docs/rules/concurrency/queue-members.md` quotes
   the old `Core\Queue` help wording, and `docs/examples/core/Queue-JobStatus/id/01-the-id-is-the-receipt.nvs`
   keeps "receipt" in its file name.
2. **`perf`.** `bun nv proofs --record-perf` for each stale group: `Core\Str`, `Core\Queue` and
   each nested class (`Core\Queue\JobStatus` and the rest, as the playbook's `--group` bullet
   says), `Core\Http\Response`, `Core\Http\Client`, `Core\Http\Socket`, `Core\Http\Stream`,
   `Core\Json`, `Core\Response`, `Core\Jwt`. Check `tasklist | grep rustc` is empty first, and read
   each run's `unit =` line.

Then rerun the gate check, set stage 4 to done, and take stage 5. Also restamp the stale pages
`site --check stale` names (the members whose option was renamed) in one call.

Tests that may go red at the gate: a snapshot of `nvs queue --help` or `nvs --help`, whose text
changed; the CLI pages built from `10-cli.md`; every `site --check stale` and question stamp of
the members whose option was renamed (restamp them with one `site --questions --stamp` call, as the
playbook's `nvs meta --json` bullet says); a conformance `.nvst` whose expected column moved with a
longer option name; a hostile `.out` or a card snapshot that quotes a renamed option; the webcrypto
vectors check; the `tests/queue.rs` dialect cases for the new texts and columns, which only
`bun nv db-matrix` runs; and a snapshot of `nvs meta --json` or the LSP's signatures.

### Backlog

- **`==` on two `Core\Queue\Id` values for the same job is `false`.** It compares the objects, so
  `$listed->id() == $pushed` is `false`, and the proofs compare `toString()`. Whether `Id` gets
  value equality is a design call for a later goal.
- **`Core\Queue::jobs` throws for the whole list when one row cannot be read**, such as a text
  `id` or an `attempts` of `'many'`. Skipping the row is the other choice.
- A page or a card for W1040 on the website. The card exists in the binary
  (`crates/nvs-diagnostics/src/code/warnings.rs:429`). Whether the website builds a page from every
  card was not checked.
- `REQUEUE_SQLSERVER` against a real SQL Server: the multi-statement `identity_insert` text through
  the driver's prepared call is unproven. `bun nv db-matrix` with the SQL Server leg runs it.
- `Core\Test::sentCli`, a test that reads the commands a program ran. Nothing records them:
  `Core\Process` (`crates/nvs-stdlib/src/process.rs`) spawns for real under a test, and
  `AnswerTable` (`crates/nvs-runtime/src/ctx/answers.rs`) records HTTP and socket traffic alone. A
  member needs a scripted-process table there first: an `answerProcess` that gives a command its
  output and exit code, and `Core\Process` reading it under a test before it spawns. Then
  `sentCli` returns the recorded commands in the shape `sentHttp` gives.
