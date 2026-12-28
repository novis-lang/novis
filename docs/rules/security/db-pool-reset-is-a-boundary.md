A connection released at request teardown returns to a per-core pool, and **a released connection is
reset before it is reusable**. The reset is not best-effort: a connection that cannot be proven clean
is closed, and a driver with no reset primitive is not poolable at all.

What the reset must remove is stated as a **property, not a command list**: after it, no transaction,
no temporary table, no session variable, no assumed role, no advisory lock, no listener, no open
cursor, no generated id a request left, no count of the rows it read or changed, no seed it gave
the server's random numbers, and no prepared statement the cache does not still account
for. The session's default database and charset are the ones the block configured. A backend added
later satisfies that property or is not pooled.

**The pool key includes every credential**, so two configuration blocks are two pools and two database
users never share a connection. It is additionally scoped to the configuration generation it was read
from: a reload can publish the same block name under a different user, and a pool keyed on the name
alone would hand the new generation's request a connection authenticated as the old one's. A reload
is therefore two pools, and the superseded generation's connections retire against their own
`lifetime`.

**The key of a `Core\Db::open` includes the address that call approved.** The host is a name, and the
address policy (`rule:security/net-address-policy`) judges the address it leads to at each call. A
connection pooled under the settings alone could lead to an address that a reload or a changed DNS
record no longer allows. A reload splits this pool only where it changes the certificates the host
trusts or its TLS version floor, because the settings and the address say everything else the
connection is. **What it spends:** a pool, with its own `max`, per address a name leads
to, and one per change of that trust.

The pool is **per core and never shared between cores**: a task never migrates, so the acquire path
takes no lock, which is the reason to prefer it over one process-wide pool. Per backend, PostgreSQL
rolls back, then runs `SET SESSION AUTHORIZATION DEFAULT`, `RESET ROLE`, `RESET ALL`, `CLOSE ALL`,
`UNLISTEN *` and `pg_advisory_unlock_all()`, drops the session's temporary schema, and runs
`DISCARD SEQUENCES` so `currval` and `lastval` return nothing. The tenth command lists the session's
prepared statements, because a request's own SQL can run `DEALLOCATE` or `PREPARE`. When the list is
not the statement cache's, the reset runs `DEALLOCATE ALL` and empties the cache. The eleventh is
`setseed()` with a number Novis draws, because a request's own `setseed()` survives even `DISCARD ALL` and
would choose what the next request's `random()` returns. The eleven go out in one
pipelined batch, one round trip, and a list that differs costs a second one. `RESET ALL` skips the role
and the session authorization, so each has its own
command. The database and the charset are startup parameters, which a reset does not move. MySQL,
MariaDB and SQL Server use their atomic reset command, which also drops prepared statements, so the
statement cache goes with it. `COM_RESET_CONNECTION` keeps a schema a request's `USE` chose and sets
the charset to the server's default, so MySQL and MariaDB then send `COM_INIT_DB` with the configured
database and one `SET` for the three charset variables, the collation and the declared zone. A
connection that logged in with no database asks `SELECT DATABASE()` in its place, and is closed when
the answer is not `NULL`, because no command deselects a schema. The reset also keeps a role a
request's `SET ROLE` chose, so a connection reads `CURRENT_ROLE()` once when it opens, and the reset
runs `SET ROLE` back to those roles. **What it spends:** one `COM_INIT_DB` and one `SET ROLE` round
trip per pooled release, since the `SET` already ran for the zone, and one round trip per opened
connection. **Declined:** `COM_CHANGE_USER`, which authenticates again on every release, and MySQL's
`SET ROLE DEFAULT`, which MariaDB lacks and which misses `activate_all_roles_on_login`. On SQL Server,
`sp_reset_connection` returns the database and the session context, and it fails on a session a
request's `EXECUTE AS` left impersonating, so that connection is closed. A `REVERT` before every reset
would cost a round trip per release and undoes one level only. `crates/nvs-db/src/reset.rs` names
each kind of session state per driver, and a live test walks it on every server. SQLite allows a `PRAGMA` by name from one table, and refuses every other one when the
statement is prepared, so a pragma a later SQLite adds is refused until it has a row. A row only
reads, reads a file's value with no argument, or names session state with the value the reset writes
back. A process-wide pragma never has a row, and neither does `writable_schema`, because a schema it
let a request damage stays in the file after any reset. SQLite's reset rolls back, writes every session row's
value back, drops every table, view and trigger in the `temp` schema, and returns
`last_insert_rowid()` and `changes()` to zero. SQLite cannot set `total_changes()` back, so every
connection replaces that function with one that throws a `Permission` error. The authorizer could not
refuse it, because SQLite does not ask the authorizer about a function in a column's `DEFAULT`.
**What it spends:** one table scan per prepared `PRAGMA`, and a cached
statement pays nothing. A reset after a write runs four statements on a `temp` table, and an open
connection has one function entry more. A SQLite connection refuses `ATTACH` and `DETACH` when a statement
is prepared, `VACUUM INTO` with them, because an attached database is a file no `fs` grant was
asked about; the unnamed temporary database a plain `VACUUM` attaches is the one exception, and a
reset that finds a database still attached closes the connection. A SQLite connection whose `main`
database is private to it, `:memory:` or the empty path, is never reused: its tables are the data of
the request that opened it, so the pool closes it and the next request opens a new one, which costs
that request an open and its own schema. The pool exists to keep a
connection's handshake and statement cache across requests; Novis code cannot observe whether a
handshake happened.

Bounds are finite with nothing configured: `[db.<name>.pool]` writes `max` (per core, default 16),
`idle`, `lifetime` (a connection is retired regardless of health) and `acquire` (waiting for a free
connection throws rather than hangs). **The `lifetime` starts when the connection is opened, and a
release does not start it again**, so a busy connection ends too, and a password or a right the server
took away stops working within one `lifetime`. A request that has the connection at that moment keeps
it, and its release closes it. It costs a busy core one handshake per connection per `lifetime`. `max` being per core makes a deployment's ceiling on the server
`cores × max`, the number an operator sizes `max_connections` against. An `open` whose settings hash
matches a block's takes that block's bounds, since it is already the same pool; any other settings
literal gets the defaults. `pool = false` restores connect-per-request exactly, for an audited
environment where each connection must map to one request, and may be written unscoped under `[db]`
to reach every connection the process opens, including one a program's own settings named. Only the
switch is unscoped: a `[db.pool]` table of bounds is refused at boot, because no one server's
`max_connections` is what a pool keyed on a credential hash would be sized against.

- **Memory:** each core holds up to `max` open connections per pool key, with their statement caches,
  for as long as `lifetime` allows. That is per process and bounded by configuration, never by
  traffic served. The read buffer of a connection is freed at the release where one message made it
  larger than 64 KiB, and an LDAP connection frees the results of a search nobody read to its end. So
  an idle connection does not keep the largest value a request ever read. A later large message
  allocates its buffer again.

**Declined:**
- **`DISCARD ALL` on PostgreSQL.** It also deallocates every prepared statement, which would throw
  away the statement cache (`rule:core-classes/db-one-api`) that pooling exists to preserve.
- **Closing a SQLite connection that changed a row,** so that `total_changes()` could stay. Every
  request that writes would then open its own connection.
- **One process-wide pool.** It needs a lock on every acquire.
- **Sending the reset in the same write as the request's first statement.** A reset that failed
  would run that statement under the last request's role. The reset's own commands share one write,
  and every answer to them is read before the connection is handed out.
