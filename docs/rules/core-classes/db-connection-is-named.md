`Core\Db::connect` resolves a root-owned `[db.<name>]` block, so a credential never appears in
program source, never enters the repository, and is rotated without a deploy. `Core\Db::open` covers
what a name cannot — one database per tenant, chosen at request time — from a `Db\Settings` value.

Both memoize per request: `connect` keys on the *name*, `open` on a hash of every settings field
that says what the connection *is*. Keying `connect` on the name keeps two identically-configured
blocks as two connections, because an operator who wrote two blocks meant two. `timeout` is not in
the hash of `open`: it limits the opening and not the connection, so hashing it would only split a
pool. Hashing a `secret` password is safe, because a hash of a secret is neutral.

Opening a connection to a server always ends. A call with no `timeout` has 30 seconds
(`DB_CONNECT_TIMEOUT`, `crates/nvs-config/src/defaults.rs`) for the name lookup, the TLS handshake
and the login, so a server that accepts and then sends nothing does not keep a request and its pool
slot. The wait for a slot has `acquire` alone, and a statement gets no limit from this default.
`{shared: false}` bypasses memoization, which is how a program writes an audit row that must survive
a rollback, holds session-scoped state — advisory locks, `SET LOCAL`, temporary tables — off the
shared connection, or writes while a stream occupies another. It bypasses memoization within the
request, not the pool across requests: a dedicated connection is still drawn from and returned to
its core's pool (`rule:security/db-pool-reset-is-a-boundary`).

`Db\Settings` is a discriminated union over enum-case types rather than one loose shape: SQLite takes
a `path` and has no `host`, so a `host` on a SQLite settings object is a compile error rather than a
silently ignored field.

The `user`, the `database` and the `password` of `Db\Settings` have at most 16 KiB each
(`CREDENTIAL_BYTES`, `crates/nvs-stdlib/src/db/open.rs`). A longer one throws before the name is looked
up, because the target and the login packet of each driver copy the text with no ask of the memory limit.

A connection is released by the runtime at request teardown — the job a destructor would have done,
done by the arena instead. `close()` releases one early, and the name is then free for the next
`connect`.

**Declined:**
- **`[db.<name>.pool] acquire` as the limit of the opening too.** Its `0` means "never wait for a
  slot", and a handshake cannot take no time.
- **A key for the default.** The `timeout` of the call already changes it, and a second place for one
  value costs more than it gives.
- **A DSN string**, `connect("pgsql:host=db;dbname=shop", $user, $pass)`. It is a mode string
  encoding structure the type system should carry (`rule:core-api/no-mode-strings`), and it puts
  credentials in source by default.
