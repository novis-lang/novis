Opens a database connection from settings the program itself writes.

Most programs name a connection instead. An operator puts the address and the password in a
`[db.<name>]` block in `nvs.toml`, and `Core\Db::connect` opens it by name. Use `Core\Db::open`
when the program chooses the database while it runs, such as one database per customer.

The settings are one of two shapes, and `driver` decides which. MySQL, MariaDB, PostgreSQL and SQL
Server take a host, a user and a password. SQLite takes a file path instead.

Two calls with the same settings give you the same connection. With `shared: false`, every call
opens a new one. Without a `timeout`, opening a connection to a server may take 30 seconds.

If a TLS connection fails, the error names the cause and the fix
([TLS connections](/guides/how-to-use/tls-connections/)).

**Good to know:** the operator still decides what you may reach. A database on another server needs
the `db.open` capability for its host. A SQLite file follows the rules for files. The path
`:memory:` gives a database that exists only in memory, and it needs no capability. On a server, a
SQLite file in the application folder opens read-only, unless `fs.write` includes it. The code of a
package also needs `fs.write` in its `[grants]` line to write the file.
