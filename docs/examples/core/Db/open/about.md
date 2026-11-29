Opens a database connection from settings the program itself writes.

Most programs name a connection instead. An operator puts the address and the password in a
`[db.<name>]` block in `nvs.toml`, and `Core\Db::connect` opens it by name. `Core\Db::open` is for
what that block cannot cover: a customer whose database is chosen while the program runs, or an
administration tool a person types a host into.

The settings are one of two shapes, and `driver` decides which. MySQL, MariaDB, PostgreSQL and SQL
Server take a host, a user and a password. SQLite takes a file path instead.

Two calls with the same settings give you the same connection. The `shared` option turns that off,
and then every call opens a new one. If a TLS connection fails, the error names the cause and the
fix ([TLS connections](/guides/how-to-use/tls-connections/)).

**Good to know:** the operator still decides what you may reach. A database on another server needs
the `db.open` capability for its host, and the host's address is checked like any other connection.
A SQLite file follows the rules for files, and `:memory:` needs nothing. On a server, a SQLite file
in the application folder opens read-only, unless `fs.write` includes it.
