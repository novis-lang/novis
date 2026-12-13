---
looper: 1
title: "Core\\Db binds an Instant, the schema carries time precision and refuses an unknown key, and a request counts its statements"
summary: "Reached when an Instant binds as UTC with microseconds on all five backends, a zone-less column reads as an Instant through the declared zone, Schema::fromArray refuses an unknown key, datetime(n) and instant(n) round-trip on all five backends, MySQL's TEXT family reads back with its length, Core\\Db::statementCount counts a request's statements, and every feature the goal moved has its feature proofs."
context: [crates/nvs-db/src/sql.rs, docs/rules/core-classes/db-column-types.md, docs/rules/core-classes/schema-vocabulary-is-closed.md]
stages:
  - id: 1
    title: "a Core\\Time\\Instant binds as UTC with microseconds on every driver, and a connection that is not UTC throws naming its block"
    status: done
    context: [crates/nvs-stdlib/src/db/bind.rs, crates/nvs-db/src/pg.rs, crates/nvs-db/src/mysql.rs, crates/nvs-db/src/sqlite.rs, crates/nvs-db/src/tds/rpc.rs, docs/rules/core-classes/db-parameters.md]
  - id: 2
    title: "Row::instant and a derived Instant property read a zone-less column through the declared zone"
    status: done
    context: [crates/nvs-stdlib/src/db/row.rs, crates/nvs-stdlib/src/db/column.rs, crates/nvs-stdlib/src/db/execute.rs, crates/nvs-types/src/derive.rs]
  - id: 3
    title: "Schema::fromArray throws on an unknown key, and an unknown server type names its table and column"
    status: done
    context: [crates/nvs-db/src/schema.rs, crates/nvs-db/src/catalog.rs]
  - id: 4
    title: "datetime(n) and instant(n) round-trip on all five backends, an instant is a UTC DATETIME on MySQL, and MySQL's TEXT family reads back with its length"
    status: done
    context: [crates/nvs-db/src/schema.rs, crates/nvs-db/src/ddl.rs, crates/nvs-db/src/catalog.rs, crates/nvs-db/src/plan.rs, docs/rules/core-classes/schema-is-a-value.md]
  - id: 5
    title: "Core\\Db::statementCount returns the statements the request ran"
    status: done
    context: [crates/nvs-stdlib/src/db/span.rs, crates/nvs-stdlib/src/db/registry.rs, crates/nvs-runtime/src/ctx/mod.rs, docs/rules/observability/a-query-is-a-trace-event.md]
  - id: 6
    title: "every changed and new member has its feature proofs, and the website says what changed"
    status: done
  - id: 7
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: instant-bind
    stage: 1
    name: "each driver encodes an Instant as UTC with microseconds, and a bind on a connection that is not UTC throws naming the block"
    run: [cargo, test, --lib]
    tests: [pg_binds_an_instant_as_timestamptz_microseconds, mysql_binds_an_instant_as_a_utc_datetime, sqlite_binds_an_instant_as_utc_text, tds_binds_an_instant_as_a_utc_datetimeoffset, an_instant_bind_on_a_connection_that_is_not_utc_names_the_block]
    timeout: 1800
  - id: instant-bind-sqlite
    stage: 1
    name: "a program binds an Instant to SQLite and reads the same Instant back"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/core/db-an-instant-binds-as-utc-and-reads-back.nvst]
    timeout: 1800
  - id: instant-bind-server
    stage: 1
    name: "on the matrix leg's server, an Instant binds and reads back to the microsecond"
    run: [cargo, test, --test, db_stream]
    tests: [an_instant_binds_and_reads_back_on_this_server]
    timeout: 1800
  - id: zone-less-reads
    stage: 2
    name: "Row::instant and a derived Instant property read a zone-less column through the declared zone"
    run: [cargo, test, --lib]
    tests: [a_zone_less_column_reads_as_an_instant_through_the_declared_zone, a_derived_instant_property_reads_a_zone_less_column]
    timeout: 1800
  - id: schema-refusals
    stage: 3
    name: "fromArray throws naming an unknown key and its table, and an unknown server type names its table, its column and the type"
    run: [cargo, test, --lib]
    tests: [from_array_refuses_an_unknown_table_key_naming_it, from_array_refuses_an_unknown_column_key_naming_its_table, an_unknown_server_type_names_its_table_and_column]
    timeout: 1800
  - id: time-precision
    stage: 4
    name: "datetime(n) and instant(n) emit, read back and diff to an empty plan on every dialect, an instant is DATETIME on MySQL, and MySQL's TEXT family reads back with its length"
    run: [cargo, test, --lib]
    tests: [every_catalog_spelling_the_emitter_wrote_reads_back_as_its_own_type, a_time_precision_round_trips_on_every_dialect, an_instant_on_mysql_is_a_utc_datetime, mysql_text_family_reads_back_with_its_length, a_time_precision_and_the_text_family_introspect_back_to_an_empty_plan]
    timeout: 1800
  - id: statement-count
    stage: 5
    name: "statementCount counts every statement of the request once, a test case starts at zero, and a task's statements count to its request"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/core/db-statement-count-counts-each-statement-of-the-request.nvst]
    timeout: 1800
  - id: names
    stage: 5
    name: "the naming check is green with statementCount"
    run: [bun, nv, names, --check]
    timeout: 600
  - id: proofs
    stage: 6
    name: "every feature the goal's work reached has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, db-time-and-schema]
    timeout: 1800
  - id: close
    stage: 7
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, db-time-and-schema]
    timeout: 900
---

# Core\Db binds an Instant, the schema carries time precision and refuses an unknown key, and a request counts its statements

## Why

**An `Instant` cannot be bound.** Every driver's `encode` binds eight types, and anything else is
`unbindable` (`crates/nvs-db/src/sql.rs:946`), so `$db->execute("... ?", [$now])` throws for a
`Core\Time\Instant`. A program converts the value to text itself, in a format each backend reads
differently.

**A zone-less column does not read as an `Instant`.** A `DATETIME` or `TIMESTAMP` column without a
zone reads as a `Core\Time\DateTime` in the zone the connection declares
(`rule:core-classes/db-column-types`, `crates/nvs-stdlib/src/db/column.rs:275`). `Row::instant`
(`crates/nvs-stdlib/src/db/row.rs:1171`) and a derived `Instant` property (`row.rs:501`) accept only
an `Instant` value, which only a zoned column gives. So a `DATETIME(6)` column that stores UTC cannot
be read as an `Instant`.

**`Schema::fromArray` ignores a key it does not know.** `Table::from_node` and `Column::from_node`
(`crates/nvs-db/src/schema.rs:1113` to `:1188`) read the keys they know, and any other key is dropped
without an error. A schema that writes `foreign_keys`, a column `collation` or an index `kind` plans
as if they were not there. The catalog's `UnknownType` (`crates/nvs-db/src/catalog.rs:1138`) names only
the server's spelling, not the table and the column it came from.

**The time types have no precision, and MySQL's `instant` is a `TIMESTAMP`.** The vocabulary spells
`datetime` and `instant` with no fraction digits (`schema.rs:969` to `:970`). The emitter writes the
backend's default (`crates/nvs-db/src/ddl.rs:312` to `:313`, `:347` to `:348`, `:380` to `:381`,
`:406` to `:407`), and the catalog drops a written precision (`catalog.rs:556` to `:557`, `:589` to
`:590`, `:629` to `:630`, `:665` to `:666`). On MySQL and MariaDB `instant` is `TIMESTAMP`, which
ends in 2038 and converts through the session zone.

**MySQL's `TEXT` family is not in the vocabulary.** The catalog reads `varchar` and `longtext` and
nothing else (`catalog.rs:578` to `:581`). A plain `TEXT`, `TINYTEXT` or `MEDIUMTEXT` column is
`UnknownType`, and `planAgainst` throws for the whole database.

**A program cannot count its statements.** A test that checks a page runs a fixed number of queries
has nothing to read. The trace and the debug viewer show every statement
(`rule:observability/a-query-is-a-trace-event`), but a program cannot read them.

## Standing decisions

**An `Instant` binds as UTC with microseconds.** `bound_of` (`crates/nvs-stdlib/src/db/bind.rs:116`)
recognizes a `Core\Time\Instant` and gives `nvs-db` one driver-neutral parameter for it: microseconds
since the Unix epoch, in UTC. `nvs-db` cannot see `Core` classes (`rule:core-classes/db-crate-boundary`),
so the conversion is in `nvs-stdlib`. Nanoseconds below a microsecond are dropped (the floor), and the
reference card says so. **Each driver sends text, not a binary form** (built, decided in stage 1):
every wire driver sends every parameter as text with no type, so a binary timestamp would need a
per-marker type the protocols do not carry today. `nvs_db::sql::instant_text` builds the UTC civil
time with six fraction digits, and each driver's `encode_instant` adds its suffix:

- **PostgreSQL**: `+00`, read as `timestamptz`.
- **MySQL and MariaDB**: no suffix, the UTC civil time a `DATETIME(6)` stores.
- **SQL Server**: ` +00:00`, cast from `nvarchar` to `datetimeoffset`.
- **SQLite**: `+00:00`, stored as text. A column declared `TIMESTAMPTZ` or `... WITH TIME ZONE` is
  now `ColumnType::Instant` (`SqliteColumn::column_type`) and reads that text as an `Instant`. A
  `DATETIME`/`TIMESTAMP` cell whose text carries an offset reads by its offset
  (`crate::time::datetime_of_text`).

`Encoder`'s two variants (`crates/nvs-stdlib/src/db/pool.rs`) carry the instant encoder beside the
value encoder, and `rendering_of` returns the connection's zone (`nvs_db::Connection::time_zone`).

**A bind on a connection that is not UTC throws.** When `[db.<name>] time_zone` (`time_zone_for`,
`sql.rs:1160`) gives an offset other than zero, binding an `Instant` throws the error class
`unbindable` is thrown as today, before anything is sent. The message names the block and its zone,
and says to set `time_zone = "UTC"`. One rule on every backend. Only `Instant` becomes bindable in
this goal. A `DateTime`, a `Date` or a `TimeOfDay` still throws as today, and the message's list of
bindable types (`sql.rs:962`) gains `Core\Time\Instant`. **Cost:** one class check per bound value
that is an object, and no allocation beyond the encoded bytes.

**A zone-less column reads as an `Instant` through the declared zone.** `Row::instant` and a derived
`Instant` property accept the `DateTime` that a zone-less `DATETIME`/`TIMESTAMP`/`datetime2` column
gives (it is already in the declared zone), and return its moment as an `Instant`. One conversion
function serves both. **Cost:** one object per read, as today.

**`Schema::fromArray` throws on an unknown key.** Every node reader (the schema, a table, a column, a
unique key, an index, a default) checks its keys against the keys it reads. An unknown key is a new
`SchemaError::UnknownKey`, thrown as `LogicError` as the other schema refusals are. The message names
the key and its table (and its column, for a column key), and lists the keys that node takes. **Cost:**
one pass over a node's keys when a schema is read, nothing on the request path.

**`UnknownType` names its table and column.** `SchemaError::UnknownType` gains the table and the column.
The catalog (`catalog.rs:1138`) fills both, and `Column::from_node` fills them for a spelling a
program wrote. The message names the table, the column and the server's type.

**Time precision.** The vocabulary takes `datetime(n)` and `instant(n)`, `n` from 0 to 6, the range
all five backends hold. `ScalarType::DateTime` and `ScalarType::Instant` gain `precision: Option<u8>`.

- **A bare `datetime` and `instant` keep today's meaning**: the backend's default precision. The one
  change is MySQL's `instant`, below.
- **Emit** (`ddl.rs:283`): PostgreSQL `TIMESTAMP(n)`/`TIMESTAMPTZ(n)`, MySQL `DATETIME(n)` for both,
  SQL Server `DATETIME2(n)`/`DATETIMEOFFSET(n)`, SQLite `DATETIME(n)`/`TIMESTAMPTZ(n)`. A default of
  the current time on a MySQL column with precision `n` is `CURRENT_TIMESTAMP(n)` (`ddl.rs:618`),
  because MySQL needs the two to agree.
- **Read**: each catalog reads the precision the server states. A precision equal to the backend's
  default reads as the bare spelling, so a round trip of a bare type stays bare.
- **Diff**: `stored_as` (`crates/nvs-db/src/plan.rs:543`) already folds the declared side through
  the emitter and the reader, so the empty-plan property holds with no new diff code.

**On MySQL and MariaDB, `instant` is a UTC `DATETIME`.** A bare `instant` emits `DATETIME(6)`, and
`instant(n)` emits `DATETIME(n)`. That is the column an `Instant` bind writes into, under the
UTC-connection rule above. The catalog reads it back as `datetime(n)`, and `stored_as` folds the
declared `instant(n)` to the same thing. The catalog doc's list *The map is not injective*
(`catalog.rs:443` to `:478`) gains this line. A hand-made `TIMESTAMP` column still reads as
`instant`. `same_column` (`plan.rs:582`) folds *both* sides through `stored_as`, so that column folds
to the same `DATETIME(6)` and the plan is empty (built, decided in stage 4). An existing `TIMESTAMP`
is not migrated: with the UTC connection it stores the same moments, and a forced type change on
every existing MySQL database costs more than the 2038 limit it removes. Only a new column changes.

**MySQL's `TEXT` family reads with the characters it always holds** (built, decided in stage 4,
replacing byte lengths). The family's limits are bytes and a `utf8mb4` character is up to four, so
`TEXT` read as 65,535 would claim a column that rejects 65,535 four-byte characters. `tinytext`,
`text` and `mediumtext` read as `Text` of 63, 16,383 and 4,194,303 characters, and `longtext` stays
unbounded. The emitter (`mysql_text`, `ddl.rs`) writes `VARCHAR(n)` up to 16,383, `MEDIUMTEXT` up to
4,194,303 and `LONGTEXT` above; `TEXT` is never written, since it holds no more than the largest
`VARCHAR`. A larger `VARCHAR` failed on the server before, so this also fixes the emitter. The rule's
Declined list says why the byte length is not the read length. **Cost:** none at run time.

**A precision equal to the backend's default is written and read bare** (built, decided in stage 4).
`with_precision` (`ddl.rs`) writes `TIMESTAMP` for `datetime(6)` on PostgreSQL, `DATETIME` for
`datetime(0)` on MySQL, and SQL Server's default of 7 is never stated. The defaults
(`POSTGRES_FRACTION`, `MYSQL_FRACTION`, `SQLSERVER_FRACTION`) live in `ddl.rs`, and `catalog.rs`'s
`fraction` reads through them, so a type reads back as the words it was written as. `ScalarType::DATETIME`
and `ScalarType::INSTANT` are the bare types.

**Foreign keys, collations and index kinds are not in this goal.** Foreign keys come in as a goal of
their own once the empty-plan property holds on all five backends without them, as
`schema-vocabulary-is-closed.md:39` to `:44` says. A gap record needs a goal on the chain to own it
(`bun nv owners`), and no foreign-key goal exists yet, so this goal writes no gap. Collations and
index kinds get a Declined bullet in `rule:core-classes/schema-vocabulary-is-closed`: neither has a
spelling all five backends share, and `Schema::fromArray` now throws on both keys.

**`Core\Db::statementCount(): int`.** It returns the number of statements the current request has
run. It counts what the trace records as query events: one per span filed, in `QueryWatch::file`
(`crates/nvs-stdlib/src/db/span.rs`), traced or not (built, decided in stage 5, replacing one per
watch built). A transaction builds one watch for its `BEGIN`, its commands and its `COMMIT`, so a
count per watch read one where the trace shows three. `executeMany` counts one, as the trace shows
it, and a statement the server refused files nothing and counts nothing. The queue's `Spans` counts
each statement it notes, and adds the ones nothing took when it files. It never holds statement
text or values.

- **Where.** One `u64` on the request's `Ctx` (`statements`, `crates/nvs-runtime/src/ctx/mod.rs`),
  with `count_statement`, `statement_count`, `take_statement_count` and `add_statements` in
  `ctx/trace.rs`. With no request (a command), it counts the program's statements. An isolate starts
  at zero, so a served request's count does not grow across a keep-alive connection.
- **A test case starts at zero**, because each case runs in its own isolate
  (`rule:testing/isolate-per-test`).
- **A task's statements count to its request** (built, decided in stage 5). `Ctx::child` starts at
  zero, and the group runner (`crates/nvs-host/src/group.rs`, `Child::run` and `collect`) takes the
  child's count into its `Slot` and adds it to the parent, beside its output and assertions. A task
  is made on its parent's core and the parent waits for it, so a plain word and no atomic.
- **Cost.** One integer add per statement, and eight bytes per context.
- **No listener.** A per-statement listener (`onStatement`) with the connection name, the text and the
  duration is declined now: it runs program code inside every statement, and the trace already shows
  each statement. The new rule's Declined list says so.

**The rules.** `docs/rules/core-classes/db-parameters.md`: the bindable types, `Instant` among them,
and the UTC rule. `docs/rules/core-classes/db-column-types.md:12` to `:13`: a zone-less column reads as
an `Instant` through the declared zone; `:19`: `Instant` is bindable. `docs/rules/core-classes/schema-vocabulary-is-closed.md`:
precision, the unknown-key refusal, MySQL's `instant` and `TEXT` family, and the Declined bullet. A new
rule `observability/a-request-counts-its-statements` (the pair of
`data/rules/observability/a-request-counts-its-statements.json` and
`docs/rules/observability/a-request-counts-its-statements.md`, `status: shipped`, `guardedBy` the
`statement-count` case), placed after `observability/a-query-is-a-trace-event` in
`data/rules/observability.json`. `bun nv rules --render` after each.

**Website.** `website/src/data/changes.json` entries: `changed` `Core\Db\Connection::query` (an
`Instant` binds), `changed` `Core\Db\Row::instant` (a zone-less column), `changed`
`Core\Db\Connection::queryAs` (a derived `Instant` property), `fixed` `Core\Db\Schema::fromArray`
(an unknown key throws), `changed` `Core\Db\Schema::fromArray` (`datetime(n)`, `instant(n)`),
`changed` `Core\Db\Schema::planAgainst` (MySQL's `instant` and `TEXT` family), and `new`
`Core\Db::statementCount`. The MySQL `instant` change is `breaking: true`.

**What stops it.** One attempt per item and two sessions per stage. An item that cannot land in one
attempt is written to `### Backlog` with what blocked it.

**Lanes.** Stages 1 and 2 own `nvs-stdlib`'s `db/` files and the four encoders. Stages 3 and 4 own
`nvs-db`'s `schema.rs`, `catalog.rs`, `ddl.rs` and `plan.rs`, and run in order. Stages 1 and 2 are
disjoint from stages 3 and 4, and stage 5 (`span.rs`, `registry.rs`, `ctx/`) is disjoint from all
four, so stages 3 and 5 may each run as a side goal beside stage 1. Stage 2 edits `derive.rs`, so this
goal runs after `derive-gaps`.

## Stages

### 1. a Core\Time\Instant binds as UTC with microseconds on every driver, and a connection that is not UTC throws naming its block

- [x] `tests/conformance/core/db-an-instant-binds-as-utc-and-reads-back.nvst:1`: an `Instant` with
  nanoseconds bound to SQLite and read back with `Row::instant`, equal to the microsecond floor.
  Written first. `rule:core-classes/db-parameters`.
- [x] `crates/nvs-stdlib/src/db/bind.rs:116`: recognize the `Instant`, check the connection's zone,
  build the parameter. `an_instant_bind_on_a_connection_that_is_not_utc_names_the_block` in its test
  block.
- [x] `crates/nvs-db/src/pg.rs:2083` and `crates/nvs-db/src/sqlite.rs:384`: encode it, with
  `pg_binds_an_instant_as_timestamptz_microseconds` and `sqlite_binds_an_instant_as_utc_text`.
  `crates/nvs-stdlib/src/db/execute.rs:1450`: SQLite reads the text with an offset.
- [x] `crates/nvs-db/src/mysql.rs:3968` and `crates/nvs-db/src/tds/rpc.rs:594`: encode it, with
  `mysql_binds_an_instant_as_a_utc_datetime` and `tds_binds_an_instant_as_a_utc_datetimeoffset`.
- [x] `crates/nvs-db/src/sql.rs:946`: the message lists `Core\Time\Instant`.
- [x] `crates/nvs-stdlib/tests/db_stream.rs:82`: `an_instant_binds_and_reads_back_on_this_server`,
  which returns without asserting when no matrix leg is set, as the file's other cases do. Run the
  stage's Rust tests once by name.
- [x] `docs/rules/core-classes/db-parameters.md:1` and `docs/rules/core-classes/db-column-types.md:19`:
  the text of § *The rules*.

### 2. Row::instant and a derived Instant property read a zone-less column through the declared zone

- [x] `crates/nvs-stdlib/src/db/row.rs:1171`: `Row::instant` converts a zone-less column's `DateTime`,
  with `a_zone_less_column_reads_as_an_instant_through_the_declared_zone`, and its reference card
  says which columns it reads. `rule:core-classes/db-column-types`.
  - [x] `crate::time::instant_of_datetime`, the one conversion.
  - [x] `nvs_core_db_row_instant` calls it, and `ROW_INSTANT_DOC` names every timestamp column.
  - [x] The test, and the SQLite case rewritten with a `+02:00` block.
- [x] `crates/nvs-stdlib/src/db/row.rs:501`: a derived `Instant` property does the same, with
  `a_derived_instant_property_reads_a_zone_less_column`. `crates/nvs-types/src/derive.rs:2647`:
  nothing changes in `db_reachable` unless the test shows a refusal there.
  - [x] `zone_less_instant` in `hydrate`, outside the borrowing `hydrated`.
  - [x] The test.
- [x] `docs/rules/core-classes/db-column-types.md:12`: the zone-less sentence. Then
  `bun nv rules --render`.

### 3. Schema::fromArray throws on an unknown key, and an unknown server type names its table and column

- [x] `crates/nvs-db/src/schema.rs:1234`: `SchemaError::UnknownKey`, and `UnknownType` (`:1292`) with
  its table and column, and their messages at `:1371`.
- [x] `crates/nvs-db/src/schema.rs:1066`, `:1113`, `:1170` and `:1218`: every node reader checks its
  keys. `from_array_refuses_an_unknown_table_key_naming_it` and
  `from_array_refuses_an_unknown_column_key_naming_its_table`.
- [x] `crates/nvs-db/src/catalog.rs:1138`: the catalog fills the table and the column, with
  `an_unknown_server_type_names_its_table_and_column`. Run the three tests once by name.
- [x] `crates/nvs-stdlib/src/db/schema.rs:1`: the reference card of `Schema::fromArray` names the new
  error.

### 4. datetime(n) and instant(n) round-trip on all five backends, an instant is a UTC DATETIME on MySQL, and MySQL's TEXT family reads back with its length

- [x] `crates/nvs-db/src/schema.rs:969` and `:992`: the precision on both types, its spelling and its
  parse, refusing `n` above 6.
- [x] `crates/nvs-db/src/ddl.rs:283` to `:410` and `:618`: emit the precision per dialect, MySQL's
  `instant` as `DATETIME(n)`, the `TEXT` family thresholds, and `CURRENT_TIMESTAMP(n)` on MySQL.
- [x] `crates/nvs-db/src/catalog.rs:556`, `:578` to `:590`, `:629` and `:665`: read the precision and
  the `TEXT` family. `catalog.rs:443`: the two lines in *The map is not injective*.
- [x] `crates/nvs-db/src/catalog.rs:2551`: `a_time_precision_and_the_text_family_introspect_back_to_an_empty_plan`
  beside the existing empty-plan cases, asserting on whichever matrix leg runs it. The other tests of
  the `time-precision` check in the `ddl.rs` and `catalog.rs` test blocks. Run them once by name, then
  `bun nv db-matrix --all` once, and every leg is `ok`.
- [x] `docs/rules/core-classes/schema-vocabulary-is-closed.md:12` and `:50`: precision, the unknown
  key, MySQL's `instant` and `TEXT` family, and the Declined bullet for collations and index kinds.
  Then `bun nv rules --render`.

### 5. Core\Db::statementCount returns the statements the request ran

- [x] `tests/conformance/core/db-statement-count-counts-each-statement-of-the-request.nvst:1`:
  through `Core\Test::request`, a handler that runs a `query`, an `execute`, an `executeMany` and a
  statement inside a `Core\Task`, and prints the count after each. Written first.
- [x] `crates/nvs-runtime/src/ctx/mod.rs:338` and `crates/nvs-runtime/src/ctx/isolate.rs:471`: the
  count and the add at a task's end.
- [x] `crates/nvs-stdlib/src/db/span.rs:63`: one add where a watch is built.
- [x] `crates/nvs-stdlib/src/db/registry.rs:300`: `Core\Db::statementCount` beside `quoteIdentifier`,
  with its card, body and `address()` arm. `bun nv names --check` is green.
- [x] `data/rules/observability/a-request-counts-its-statements.json:1` and
  `docs/rules/observability/a-request-counts-its-statements.md:1`: the rule, its cost and its Declined
  list. Then `bun nv rules --render`.

### 6. every changed and new member has its feature proofs, and the website says what changed

**Split:** writing subagents write the feature proofs, one per feature: `Core\Db::statementCount`,
`Core\Db\Row::instant`, `Core\Db\Schema::fromArray` and `Core\Db\Connection::query`. Their folders
are disjoint. None of them builds, and the session builds once they all end.

- [x] For `Core\Db::statementCount`: `about.md`, three examples, one bench with its growth, one attack
  and the tests from Novis and from Rust, at the paths `bun nv proofs --id 'Core\Db::statementCount'`
  prints. `rule:testing/feature-proofs`.
  - [x] about.md and three examples, blessed
  - [x] bench and attack, run green
  - [x] a second Novis case (transaction, refused statement), run green by name
- [x] For `Core\Db\Row::instant`, `Core\Db\Schema::fromArray`, `Core\Db\Schema::planAgainst`,
  `Core\Db\Connection::query` and `Core\Db\Connection::queryAs`: each `about.md` names the change, with
  one example where it is new, and what `bun nv proofs --id '<feature>'` names as owed.
  - [x] Row::instant: skip file deleted, bench and attack on SQLite, example 02 reads a zone-less column
  - [x] query and queryAs: about.md and example 03 each
  - [x] fromArray (`datetime(3)`, unknown key) and planAgainst about.md; the cards of query and fromArray
- [x] Each page `bun nv site --check stale` names after the change, reread and stamped with
  `bun nv site --stamp`.
  - [x] the newcomer review of 26 texts, every finding fixed, stamped
  - [x] 15 stale keys reread and stamped
  - [x] the five pages and five cards left, and `changes.json`
- [x] `website/src/data/changes.json:1`: the entries of § *Website*.
  `rule:testing/every-change-reaches-the-website`.
- [x] `bun nv proofs --owed --goal db-time-and-schema`, and every proof it names is written.
  - [x] every about, example, bench, attack and case written
  - [x] the stale perf figures of every `Core\Db`, `Core\Time` and `Core\Queue` class recorded
  - [x] `statementCount`'s Rust test with its `covers:` marker
  - [x] the seven `reviewed` proofs `--owed` still lists, under the item above

### 7. the goal is verified once, and every failure is fixed

- [x] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1 to 6 are done. **The seventh verify is green** (`bun nv verify`, 578 s, at 9e638392b1),
and `bun nv verify --doc` is green. `bun nv ci --check` had two reds. The website render was
stale (`core.json` and `llms-full.txt` lacked `statementCount`), and it is rerendered
(42d2e1c205). `site questions` remains: 12 pages are stale.

- **The last red of `a_disk_change_grows_nothing` is fixed** (e68608d7ff). A record kept each name
  as the `Arc<str>` of the check that made it. Two records made by two analyses (a worker's plan
  and its parts, or an analysis on the server's thread) held two copies of a shared name, such as
  `Framework\Helper`. Which worker checked which file depends on timing. `SymbolIndex::post` now
  makes each name the key already posted under its text (`share_posted`), so `remove_shared` is
  gone. Debug build, 40 alternating disk changes, three processes: every rest at one figure. The
  coverage build with `bun nv copies --test lsp_zero_growth`: 0 of 64 red.
- **`bun nv copies` is the copy runner** (3cf3519e98), named in `docs/agent/commands.md`.
- **Nightly 49004866603 ran on a786f45b5d, 82 commits back.** Its causes were the rustfmt drift,
  the `rules --check` citation in `lean-front-end.md`, the site stamps, the walk table, the request
  rosters, the coverage floor, the corpus layout, the LSP work counts and the growth tests.
  `cargo fmt --check` and `bun nv rules --check` are green at HEAD. Later commits fixed the others,
  and the green verify confirms them, `whole_hit` and `walk.rs`'s reference counts among them.

### Next

Stage 7, at a full gate. Verify is green, so it does not run again.
- **Rewrite the questions of the 12 stale `Core\Db` pages, then stamp each** with `bun nv site
  --questions --stamp <page>`. The pages: `/reference/core/db/`, `db-connection/` `query`,
  `queryas`, `execute`, `executemany`, `db-row/instant/`, `db-schema/` `fromarray` and
  `planagainst`, and `db-transaction/` `query`, `queryas`, `execute`, `executemany`. Reread each
  page first. They are a batch of similar files, so give them to writing subagents, about four
  pages each. The prose rules are AGENTS.md § *Text an end user reads*.
- Then `bun nv ci --check` again (Docker is down on this host, so its postgres snippets skip),
  then `bun nv close --goal db-time-and-schema`, fix each red, and `DONE`.
- Tests that may go red: none known.
- Any edit to `crates/nvs-stdlib/src/db/registry.rs` makes every `Core\Db` figure stale again. Then
  rerun `bun nv proofs --record-perf --group <class>` for each class `--owed` names, on an idle
  machine. The ten groups took about an hour.
- A red server leg in CI: look first at `instant_read_back` (`crates/nvs-stdlib/tests/db_stream.rs`)
  and at how the server prints `CURRENT_TIMESTAMP(n)` and `datetime2(n)`.

### Backlog` with what blocked it.

**Lanes.** Stages 1 and 2 own `nvs-stdlib`'s `db/` files and the four encoders. Stages 3 and 4 own
`nvs-db`'s `schema.rs`, `catalog.rs`, `ddl.rs` and `plan.rs`, and run in order. Stages 1 and 2 are
disjoint from stages 3 and 4, and stage 5 (`span.rs`, `registry.rs`, `ctx/`) is disjoint from all
four, so stages 3 and 5 may each run as a side goal beside stage 1. Stage 2 edits `derive.rs`, so this
goal runs after `derive-gaps`.

## Stages

### 1. a Core\Time\Instant binds as UTC with microseconds on every driver, and a connection that is not UTC throws naming its block

- [x] `tests/conformance/core/db-an-instant-binds-as-utc-and-reads-back.nvst:1`: an `Instant` with
  nanoseconds bound to SQLite and read back with `Row::instant`, equal to the microsecond floor.
  Written first. `rule:core-classes/db-parameters`.
- [x] `crates/nvs-stdlib/src/db/bind.rs:116`: recognize the `Instant`, check the connection's zone,
  build the parameter. `an_instant_bind_on_a_connection_that_is_not_utc_names_the_block` in its test
  block.
- [x] `crates/nvs-db/src/pg.rs:2083` and `crates/nvs-db/src/sqlite.rs:384`: encode it, with
  `pg_binds_an_instant_as_timestamptz_microseconds` and `sqlite_binds_an_instant_as_utc_text`.
  `crates/nvs-stdlib/src/db/execute.rs:1450`: SQLite reads the text with an offset.
- [x] `crates/nvs-db/src/mysql.rs:3968` and `crates/nvs-db/src/tds/rpc.rs:594`: encode it, with
  `mysql_binds_an_instant_as_a_utc_datetime` and `tds_binds_an_instant_as_a_utc_datetimeoffset`.
- [x] `crates/nvs-db/src/sql.rs:946`: the message lists `Core\Time\Instant`.
- [x] `crates/nvs-stdlib/tests/db_stream.rs:82`: `an_instant_binds_and_reads_back_on_this_server`,
  which returns without asserting when no matrix leg is set, as the file's other cases do. Run the
  stage's Rust tests once by name.
- [x] `docs/rules/core-classes/db-parameters.md:1` and `docs/rules/core-classes/db-column-types.md:19`:
  the text of § *The rules*.

### 2. Row::instant and a derived Instant property read a zone-less column through the declared zone

- [x] `crates/nvs-stdlib/src/db/row.rs:1171`: `Row::instant` converts a zone-less column's `DateTime`,
  with `a_zone_less_column_reads_as_an_instant_through_the_declared_zone`, and its reference card
  says which columns it reads. `rule:core-classes/db-column-types`.
  - [x] `crate::time::instant_of_datetime`, the one conversion.
  - [x] `nvs_core_db_row_instant` calls it, and `ROW_INSTANT_DOC` names every timestamp column.
  - [x] The test, and the SQLite case rewritten with a `+02:00` block.
- [x] `crates/nvs-stdlib/src/db/row.rs:501`: a derived `Instant` property does the same, with
  `a_derived_instant_property_reads_a_zone_less_column`. `crates/nvs-types/src/derive.rs:2647`:
  nothing changes in `db_reachable` unless the test shows a refusal there.
  - [x] `zone_less_instant` in `hydrate`, outside the borrowing `hydrated`.
  - [x] The test.
- [x] `docs/rules/core-classes/db-column-types.md:12`: the zone-less sentence. Then
  `bun nv rules --render`.

### 3. Schema::fromArray throws on an unknown key, and an unknown server type names its table and column

- [x] `crates/nvs-db/src/schema.rs:1234`: `SchemaError::UnknownKey`, and `UnknownType` (`:1292`) with
  its table and column, and their messages at `:1371`.
- [x] `crates/nvs-db/src/schema.rs:1066`, `:1113`, `:1170` and `:1218`: every node reader checks its
  keys. `from_array_refuses_an_unknown_table_key_naming_it` and
  `from_array_refuses_an_unknown_column_key_naming_its_table`.
- [x] `crates/nvs-db/src/catalog.rs:1138`: the catalog fills the table and the column, with
  `an_unknown_server_type_names_its_table_and_column`. Run the three tests once by name.
- [x] `crates/nvs-stdlib/src/db/schema.rs:1`: the reference card of `Schema::fromArray` names the new
  error.

### 4. datetime(n) and instant(n) round-trip on all five backends, an instant is a UTC DATETIME on MySQL, and MySQL's TEXT family reads back with its length

- [x] `crates/nvs-db/src/schema.rs:969` and `:992`: the precision on both types, its spelling and its
  parse, refusing `n` above 6.
- [x] `crates/nvs-db/src/ddl.rs:283` to `:410` and `:618`: emit the precision per dialect, MySQL's
  `instant` as `DATETIME(n)`, the `TEXT` family thresholds, and `CURRENT_TIMESTAMP(n)` on MySQL.
- [x] `crates/nvs-db/src/catalog.rs:556`, `:578` to `:590`, `:629` and `:665`: read the precision and
  the `TEXT` family. `catalog.rs:443`: the two lines in *The map is not injective*.
- [x] `crates/nvs-db/src/catalog.rs:2551`: `a_time_precision_and_the_text_family_introspect_back_to_an_empty_plan`
  beside the existing empty-plan cases, asserting on whichever matrix leg runs it. The other tests of
  the `time-precision` check in the `ddl.rs` and `catalog.rs` test blocks. Run them once by name, then
  `bun nv db-matrix --all` once, and every leg is `ok`.
- [x] `docs/rules/core-classes/schema-vocabulary-is-closed.md:12` and `:50`: precision, the unknown
  key, MySQL's `instant` and `TEXT` family, and the Declined bullet for collations and index kinds.
  Then `bun nv rules --render`.

### 5. Core\Db::statementCount returns the statements the request ran

- [x] `tests/conformance/core/db-statement-count-counts-each-statement-of-the-request.nvst:1`:
  through `Core\Test::request`, a handler that runs a `query`, an `execute`, an `executeMany` and a
  statement inside a `Core\Task`, and prints the count after each. Written first.
- [x] `crates/nvs-runtime/src/ctx/mod.rs:338` and `crates/nvs-runtime/src/ctx/isolate.rs:471`: the
  count and the add at a task's end.
- [x] `crates/nvs-stdlib/src/db/span.rs:63`: one add where a watch is built.
- [x] `crates/nvs-stdlib/src/db/registry.rs:300`: `Core\Db::statementCount` beside `quoteIdentifier`,
  with its card, body and `address()` arm. `bun nv names --check` is green.
- [x] `data/rules/observability/a-request-counts-its-statements.json:1` and
  `docs/rules/observability/a-request-counts-its-statements.md:1`: the rule, its cost and its Declined
  list. Then `bun nv rules --render`.

### 6. every changed and new member has its feature proofs, and the website says what changed

**Split:** writing subagents write the feature proofs, one per feature: `Core\Db::statementCount`,
`Core\Db\Row::instant`, `Core\Db\Schema::fromArray` and `Core\Db\Connection::query`. Their folders
are disjoint. None of them builds, and the session builds once they all end.

- [x] For `Core\Db::statementCount`: `about.md`, three examples, one bench with its growth, one attack
  and the tests from Novis and from Rust, at the paths `bun nv proofs --id 'Core\Db::statementCount'`
  prints. `rule:testing/feature-proofs`.
  - [x] about.md and three examples, blessed
  - [x] bench and attack, run green
  - [x] a second Novis case (transaction, refused statement), run green by name
- [x] For `Core\Db\Row::instant`, `Core\Db\Schema::fromArray`, `Core\Db\Schema::planAgainst`,
  `Core\Db\Connection::query` and `Core\Db\Connection::queryAs`: each `about.md` names the change, with
  one example where it is new, and what `bun nv proofs --id '<feature>'` names as owed.
  - [x] Row::instant: skip file deleted, bench and attack on SQLite, example 02 reads a zone-less column
  - [x] query and queryAs: about.md and example 03 each
  - [x] fromArray (`datetime(3)`, unknown key) and planAgainst about.md; the cards of query and fromArray
- [x] Each page `bun nv site --check stale` names after the change, reread and stamped with
  `bun nv site --stamp`.
  - [x] the newcomer review of 26 texts, every finding fixed, stamped
  - [x] 15 stale keys reread and stamped
  - [x] the five pages and five cards left, and `changes.json`
- [x] `website/src/data/changes.json:1`: the entries of § *Website*.
  `rule:testing/every-change-reaches-the-website`.
- [x] `bun nv proofs --owed --goal db-time-and-schema`, and every proof it names is written.
  - [x] every about, example, bench, attack and case written
  - [x] the stale perf figures of every `Core\Db`, `Core\Time` and `Core\Queue` class recorded
  - [x] `statementCount`'s Rust test with its `covers:` marker
  - [x] the seven `reviewed` proofs `--owed` still lists, under the item above

### 7. the goal is verified once, and every failure is fixed

- [x] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1 to 6 are done. The sixth verify's one red was `a_disk_change_grows_nothing`; nightly
49004866603 was handled before. Its main cause is fixed (c3d5db9313), and a smaller one stays.

- **The main cause: the first analysis with `Helper` missing.** It leaves the kept analyses
  (`analyse_through_kept`), the check cache (`CheckCache::keep_walked`) and the type interner in
  another shape, about 176 bytes larger in the debug build, and every later change keeps that
  shape. A write that Windows reports as a truncate and a write passes through the empty file. So
  whether a measured run first reached that state decided the figure. It is a one-time warm-up
  state, not growth: a long mix of both write orders rests at one figure from the first empty pass
  on. The warm-up now passes through the empty file itself (`through_empty`), and the bound stays
  zero. The plain debug build reproduces this when a test writes the empty file on purpose.
- **The coverage build went from 13 of 64 red to 1 of 64**, eight copies at once, all four tests.
  The one red was -32 bytes.
- **The second cause: one extra `Arc<str>` copy of a declared name, 32 bytes.** After a run that
  passed through the empty file, a rest sometimes keeps one more block, allocated by
  `QName::join` in `Resolver::declare` (`crates/nvs-hir/src/qname.rs:61`). It came through
  `resolve_lent` and `analyse_lent` from `analyse_through_kept`
  (`crates/nvs-lsp/src/document.rs:1749`), under `SymbolIndex::refresh` and `absorb`. The next
  plain write frees it. So a second kept analysis, or a kept `Resolution` (`keep`, the worker plan
  and the siblings table), outlives the run that made it. Debug build, 40 runs alternating both
  orders: 3 of 40 rests had it.

### Next

Stage 7, at a full gate.
- The coverage build: `CARGO_TARGET_DIR=target/covws`,
  `RUSTC_WORKSPACE_WRAPPER=tools/covwrap/target/release/covwrap.exe`, `cargo test --target
  <triple> --test lsp_zero_growth --no-run` (add `--features nvs-lsp/blocks` for dumps). Set
  `LLVM_PROFILE_FILE`, `NVS_FOOTPRINT_LOG` and `TMP` per copy, as verify does.
- **Symbolized frames need `NVS_TEST_PDB=1`.** Every integration test links with `/DEBUG:NONE`
  without it (`tools/build/tests_without_pdb.rs`). That is why earlier traces read `<unknown>`. A
  stale `.pdb` beside the exe gives wrong frames instead, so delete it first.
- **Reproduce in the plain debug build, not the coverage build.** Add a scratch test to
  `lsp_zero_growth.rs` that starts with `through_empty` and then, for 40 runs, alternates
  `through_empty` with the plain renamed and back write. Call `at_rest` after each run. Run it with
  `--features nvs-lsp/blocks`, `NVS_TEST_PDB=1`, `NVS_BLOCKS_TRACE=32` and `NVS_BLOCKS_DIR`. Count
  the 32-byte blocks in each `blocks-<n>.txt`, and diff a dump that has one more against its
  neighbour, netted by backtrace text (trace ids differ per file). Keep scratch results out of a
  `Vec` in the test: its own growth shows in the dumps.
- **Find who holds the second copy of the name**, then fix the server so a rest after either
  write order keeps the same copies. Start at `analyse_through_kept`'s `keep` and the `siblings`
  table, and at what `SymbolIndex::absorb` keeps between events. A fix is in `nvs-lsp`, never a
  looser bound.
- **The copy runner is now written twice, so make it a `bun nv` command first.** It runs a test
  binary in N copies at once for R rounds. Each copy gets its own `TMP`, `LLVM_PROFILE_FILE` and
  `NVS_FOOTPRINT_LOG`. It kills a copy after 300 s and keeps the folder and output of each failed
  copy. The coverage binary: `CARGO_TARGET_DIR=target/covws`,
  `RUSTC_WORKSPACE_WRAPPER=tools/covwrap/target/release/covwrap.exe`, `cargo test --target
  x86_64-pc-windows-msvc --test lsp_zero_growth --no-run`. The check: 8 copies, 8 rounds, 0 red.
- Once the coverage build has 0 red in 64, run `looper verify` again: the seventh. If it is green,
  run `bun nv verify --doc` and `bun nv ci --check`, then `bun nv close --goal
  db-time-and-schema`, and fix each red.
- Tests that may go red: `a_disk_change_grows_nothing`, by ±32 bytes, about once in 64 copies
  under load.

- Any edit to `crates/nvs-stdlib/src/db/registry.rs` makes every `Core\Db` figure stale again. Then
  rerun `bun nv proofs --record-perf --group <class>` for each class `--owed` names, on an idle
  machine. The ten groups took about an hour.
- A red server leg in CI: look first at `instant_read_back` (`crates/nvs-stdlib/tests/db_stream.rs`)
  and at how the server prints `CURRENT_TIMESTAMP(n)` and `datetime2(n)`.

### Backlog

- A SQLite `TIMESTAMPTZ` cell with offset `+25:00` reads as a moment; an offset past `±18:00`
  should throw. `9999-12-31 23:59:59` is refused in both column kinds, although `Instant` holds that
  year. Found by the `Row::instant` attack; outside this goal.

- SQL Server's `NVARCHAR(n)` takes `n` up to 4,000, and the emitter writes `NVARCHAR(n)` for any
  `text(n)`, so a `text(5000)` fails on that server. It is outside this goal; the fix is
  `NVARCHAR(MAX)` above 4,000, as `mysql_text` does for MySQL, read back with the length folded.
