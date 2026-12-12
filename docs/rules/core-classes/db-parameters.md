The params argument is a single `array<mixed>`. A list-keyed array means positional `?` placeholders;
a string-keyed one means `:name`; mixing the two in one call throws `LogicError`. Both are rewritten
for the driver, and a `:name` used twice binds one value once, which positional form cannot express.
The rewriter skips string literals, comments and PostgreSQL's `::` cast and jsonb operators, which is
why `??` escapes a literal question mark.

**One parameter is always one value.** A list bound to a placeholder is a single value — a PostgreSQL
array column, a JSON document — and `Core\Db::inList($values)` is the explicit marker that expands
into a parenthesised placeholder list. Automatic expansion was refused on the explicit-typing rule
rather than on how common array columns are: it would make the SQL *text* depend on a runtime value's
type, so a `mixed` that turned out to be a list would reshape the query instead of failing.

`inList([])` throws. An empty list means "match nothing" inside `IN` and "match everything" inside
`NOT IN`, the rewriter cannot tell which it is in, and picking one silently is worse than making the
caller branch. Expansion changes the statement's arity, so the statement cache keys on it.

**The bindable types** are `null`, `bool`, `int`, `uint`, `float`, `decimal`, `string`, `bytes` and
`Core\Time\Instant`. Anything else throws `LogicError` naming its type, before anything is sent. A
`DateTime`, a `Date` and a `TimeOfDay` are not bindable: a program converts one to text or to an
`Instant` first.

**An `Instant` binds as UTC with microseconds.** `nvs-stdlib` reads the `Instant` and gives the
driver its microseconds since the Unix epoch, because `nvs-db` cannot see `Core` classes
(`rule:core-classes/db-crate-boundary`). The count is the floor: nanoseconds below a microsecond are
dropped, and a moment before 1970 rounds down. Every driver sends text its server casts to the
column's type, since a parameter is text on every wire:

- PostgreSQL: `YYYY-MM-DD HH:MM:SS.ffffff+00`, which `timestamptz` reads as the moment.
- MySQL and MariaDB: the UTC civil time with no offset, which a `DATETIME(6)` stores.
- SQL Server: the UTC civil time and ` +00:00`, which `datetimeoffset` reads as the moment.
- SQLite: the UTC civil time and `+00:00`, stored as that text. A column declared `TIMESTAMPTZ` reads
  it back as an `Instant`, and a zone-less `DATETIME` column reads it by its own offset.

**A bind on a connection that is not UTC throws.** A zone-less column and MySQL's `DATETIME` store
the civil time without an offset, and a connection whose `[db.<name>] time_zone` is not UTC reads
that civil time back as another moment. So binding an `Instant` there throws `LogicError` naming the
block and its zone, and says to set `time_zone = "UTC"`. The rule is the same on every backend, so a
program moved from one to another keeps its behaviour. **Cost:** one class check per bound value,
and no allocation beyond the encoded text.

**Declined:**
- **Binary timestamp parameters.** A binary `timestamptz` or `DATETIME` would need a parameter type
  per marker, and every driver sends text with no type today. The text is one format call per bound
  `Instant`.
- **Converting to the connection's zone instead of throwing.** It would store a civil time in a zone
  the column does not say, and a second connection with another zone would read it as another moment.
