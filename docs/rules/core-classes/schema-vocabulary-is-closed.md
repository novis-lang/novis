The vocabulary is tables, columns, primary keys, unique constraints and indexes — the constructs all
five backends genuinely share. A column carries a name, a type, nullability, a default, and whether
it is the table's **identity**, which every backend has and spells differently. Identity is in because
it meets the admission test exactly: every backend has it, it is introspectable, and no schema anybody
writes fits a vocabulary in which a table cannot have an `id`. It carries the three rules the five
spellings share: an integer type, at most one per table, and a member of the primary key. A unique constraint
is the canonical spelling of uniqueness, so an index in the vocabulary is never unique: admitting
both would make one schema expressible two ways. Its nulls are distinct on every backend
(`rule:core-classes/a-unique-key-reads-nulls-as-distinct`), which is a property of the vocabulary and
not of whichever dialect is emitting it.

The column type enum is `rule:core-classes/db-column-types`'s map read in the **write** direction —
one canonical SQL type per Novis type per dialect, chosen so that introspecting the result maps back
to the type that was written. One table used twice, rather than a second table to keep in step.

**A time type states its precision, from 0 to 6 digits of a second.** `datetime(n)` and `instant(n)`
are written as each dialect's own type with that precision, and the microsecond is the most all five
hold, so a larger `n` is a `LogicError`. A bare `datetime` or `instant` is the backend's default
precision, and a precision equal to that default reads back bare. The plan folds both sides through
the emitter and the reader, so a round trip is an empty plan.

**On MySQL and MariaDB an `instant` is a `DATETIME` that holds UTC**, because an `Instant` binds there
as UTC (`rule:core-classes/db-parameters`). A bare one is `DATETIME(6)`, and its current-time default
states the same precision, as MySQL requires. A `TIMESTAMP` converts through the session's zone and
ends in 2038, so it is not written. It reads back as a `datetime`, and a hand-made `TIMESTAMP` still
reads as an `instant` and folds to the same column, so neither plans a change.

**MySQL's bounded text is a `VARCHAR` up to 16,383 characters**, the most a `utf8mb4` `VARCHAR` holds,
then `MEDIUMTEXT` up to 4,194,303 and `LONGTEXT` above. The `TEXT` family's limits are bytes, so each
reads back as the characters it always holds at four bytes each: 63, 16,383 and 4,194,303, and
`LONGTEXT` as unbounded. `TEXT` is never written, because it holds no more than the largest
`VARCHAR`. What all three spend is nothing on the request path.

Defaults are a closed set: a literal of a vocabulary scalar, or the current timestamp. An expression
default would be both an unbindable string reaching a DDL sink and the value a server is most likely
to spell back differently.

**A default is a typed literal, and no default text is written raw.** One function renders a default
for a dialect, and each case reaches it checked. A text default is quoted in the dialect's own
escaping. A decimal default is written unquoted, so its one constructor takes only an optional sign,
digits and at most one point, and both readers of a default, the array form and the catalog, build
it. A float default is finite: `NaN` and the infinities have no literal every backend writes alike.
Each refusal names the column, and a program catches it as `LogicError`. What it spends is one scan
of the digits when a schema is read, and nothing on the request path.

**The array form throws on a key it does not read.** The schema, a table, a column, a unique key, an
index and a default each read a fixed set of keys, and any other key is a `LogicError` naming the
key, its table (and its column, for a column's key) and the keys that node takes. A misspelled
`primary_key` would otherwise read as a table with no key, and a collation as one accepted and then
dropped. A type outside the vocabulary names its table and column the same way, whether a program
wrote it or a server's catalog stated it. What it spends is one pass over a node's keys when a schema
is read, and nothing on the request path.

**There is no raw escape hatch** — no opaque fragment anywhere inside a schema value. Two things
follow and both are the point: the diff is total, so "this tool does not understand part of your
schema" is not a state that exists; and a vendor shipping a new feature costs this project nothing,
because it is reachable through `Core\Db::execute` exactly as it is today. Foreign keys, partial
indexes, index types, collations, check constraints, triggers, views and partitioning are all out of
v1 for the same reason: no portable spelling, and admitting one would break the empty-plan property.
What is out of v1 is what a schema *value* may say. An emitter still writes whatever its dialect needs
to mean a construct that is in the vocabulary — SQLite's `CREATE UNIQUE INDEX` where the others write
a constraint, SQL Server's filtered index for a nullable unique key — and the introspector reads that
spelling back as the construct it stands for.

The vocabulary grows only when a construct exists on **all five backends** *and* something concrete
needs it, never because a release note appeared. Foreign keys are the exclusion most likely to be lifted,
and they are harder than they look: the backends agree on the syntax and disagree on the behaviour.
SQLite enforces them only under a pragma, adding one is `Locking` because the server validates existing
rows, and several backends create an implicit index for one, which is the normalization trap the
empty-plan property has to survive. They come in once that property holds on all five without them.

Identifiers are **validated, never delimited**: a table or column name that is not a plain identifier is
refused where it enters a schema value, by the same judgement `Core\Db::quoteIdentifier` makes, and is
never escaped into safety by a second answer.

**Declined:**
- **A raw SQL fragment inside a schema value.** It is the one change that would let the vocabulary cover
  everything, and it ends the diff's totality: a plan over an opaque fragment is best-effort, and every
  guarantee above becomes a hedge.
- **Refusing a `tainted` argument at the `Schema::fromArray` call site.** The array is `array<mixed>`,
  and `mixed` carries no qualifier, so the refusal would catch a typed string only while most schema
  data arrives as `mixed`. The shape checks above are the guard: a name passes the identifier check, a
  type its spelling, a decimal its digits, and text is quoted.
- **Collations and index kinds.** Both would let a schema say what its servers already do, and neither
  has a spelling all five backends share: a collation's name is the server's own, and a hash, GIN or
  full-text index exists on some backends only. `Schema::fromArray` throws on both keys, so a schema
  that asks for one fails where it is read and is never applied without it.
- **The `TEXT` family's byte limits as the read length.** `TEXT` would read as 65,535, and a column
  declared that long would not hold 65,535 characters of four bytes each. The read states what the
  column always holds instead.
