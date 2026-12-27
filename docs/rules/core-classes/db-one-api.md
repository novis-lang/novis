`Core\Db` is the only way to reach a database. There is no procedural twin, no second object API, and
no escaping function: the query-text parameter refuses `tainted` while bound parameters accept it
freely (`rule:core-classes/db-parameters`), and an escaper would be a second, weaker answer to a
question already settled.

There is **no `prepare` step**. `query` and `execute` take SQL and parameters together, and each
connection holds an LRU cache of server-side prepared statements keyed by SQL text plus expansion
arity, sized by `statement_cache` in the connection's config block. Two spellings of one operation
would buy nothing the cache does not already provide.

The cache is bounded in bytes too, because an `inList` makes one marker per value and a client may
decide how long the list is. The texts of one connection take at most 256 KiB together
(`nvs_db::STATEMENT_TEXT`), or one longer text alone. SQLite's compiled statements take many times
their text and are counted against no request, so one with a text past 16 KiB is compiled for each
run and not kept. The kept texts are the process's bytes
(`rule:concurrency/a-cross-request-stores-bytes-are-its-own-balance`). It costs a new prepare for
short statements after a long one evicted them. Never keeping a long text was declined for the
drivers with a wire, because a loop that repeats one would prepare it each time.

The cost is recorded rather than hidden: on MySQL and MariaDB a statement's first execution in a
request costs two round trips and cached re-executions cost one, while PostgreSQL's extended protocol
pays nothing extra. Emulated prepares — string interpolation inside the driver — do not exist in any
form.

Permanently refused, and not deferred: multi-statement queries, which are the amplifier that turns
one injection into a compromise. PostgreSQL's `Parse`, MySQL and MariaDB without
`CLIENT_MULTI_STATEMENTS`, and SQLite's prepare refuse a second statement before it runs. SQL Server
runs a batch as one request, and no client can refuse a second statement there reliably, so on SQL
Server the guard is the tainted check: statement text cannot carry a value from outside, and a
literal with a second statement does not compile (`rule:core-classes/db-compile-time-query-checking`).
Also refused: `LOAD DATA LOCAL INFILE`; `PDO::quote` and
`mysqli_real_escape_string`; by-reference parameter or column binding; connection-level
`lastInsertId` state; `PDO::ATTR_*`; and `PDO::inTransaction`. Query builders, ORMs and migration
tooling are not `Core` at all.

A dynamic identifier, a table or column name SQL cannot bind, goes through `Core\Db::quoteIdentifier`.
It checks syntax only, so it keeps a name from breaking out of the statement and does not keep a
visitor from naming a column the program never meant to show. A name a visitor chooses is checked
against an allow list first, and the member's help says so. It also refuses the names a backend reads
as a value when they are written bare, the SQL standard's niladic functions such as `current_user`,
`session_user` and `user` and MySQL's `UTC_*` ones (`nvs_db::NILADIC_NAMES`), in any case: the name
comes back with no delimiter, so `SELECT current_user FROM orders` would read the database account
into every row. A schema's own names are delimited where they are written, so `user` stays a column
there.

**Declined:**
- **Mirroring PDO**: `prepare`/`execute`, fetch-mode constants, `quote()`, `lastInsertId()`,
  `errorInfo()`. It is the most familiar shape and the easiest conversion target, and each piece breaks
  a `Core` rule: the flag constants are mode arguments (`rule:core-api/no-mode-strings`), the error
  accessors are ambient state where a throw belongs (`rule:core-api/failure-throws`), the binding is
  by reference, the prepare/query pair is two names for one operation
  (`rule:core-api/one-paradigm-per-operation`), and the escaper is the weaker answer above.
- **Drivers as sandboxed extensions.** A connection pool is state that outlives a request, which is
  the one thing a sandbox boundary cannot hold (`rule:core-classes/db-drivers-are-an-enum`).
- **A query text that must be a literal in the source.** It would block legitimate dynamic assembly,
  such as pagination or an allowlisted sort column, to buy a guarantee the untainted rule does not
  need. If real programs show untainted text too easy to build without validation, this is the
  stricter mode to reconsider.
- **Scanning SQL Server text for a second statement at run time.** T-SQL needs no `;` between two
  statements, so a scan without the vendor's grammar misses some, and a check that misses some
  would read as a guarantee. The tainted check is the guard there.
- **An allow list as a parameter of `quoteIdentifier`.** It would change the member's signature for
  a check one `Core\Arr::hasKey` already makes, and the help and the example show that check.
