Opens a database connection from settings that the program itself writes.

Use it when the program chooses the database while it runs, such as one per customer. For a
`[db.<name>]` block in `nvs.toml`, use `Core\Db::connect`.

The setting `driver` decides what else you give. MySQL, MariaDB, PostgreSQL and SQL Server take a
host, a database, a user and a password. SQLite takes a file path.

Two calls with the same settings return the same connection. With `shared: false`, every call opens
a new one. If a TLS connection fails, the error names the cause and the fix
([TLS connections](/guides/how-to-use/tls-connections/)).

**Good to know:** the person who runs the server gives the program capabilities (permissions) in
`nvs.toml`. When a capability it needs is missing, the call throws a `RuntimeError`.

- A database server needs `db.open` for its host.
- A SQLite file needs `fs.read` for its path. On a server, most files in the application folder need
  no capability. Without `fs.write`, the file opens read-only.
- The path `:memory:` is a database in memory and needs none.

A package (an installed library) that writes a SQLite file also needs `fs.write` in the `[grants]`
table of `package.toml`.
