Opens a database connection from settings the program itself writes.

Most programs use `Core\Db::connect`. It opens a database by name, and the address and the password
are in a `[db.<name>]` block in `nvs.toml`. Use `Core\Db::open` when the program chooses the database
while it runs, such as one database per customer.

The settings are one of two shapes, and `driver` decides which. MySQL, MariaDB, PostgreSQL and SQL
Server take a host, a user and a password. SQLite takes a file path instead.

`user`, `database` and `password` can each have at most 16 KiB. A longer one throws a `RuntimeError`.
So does a SQLite `path` that starts with `file:`. Write the path of the file only.

Two calls with the same settings give you the same connection. With `shared: false`, every call
opens a new one. Without a `timeout`, opening a connection to a server may take 30 seconds.

If a TLS connection fails, the error names the cause and the fix
([TLS connections](/guides/how-to-use/tls-connections/)).

**Good to know:** the person who runs the server decides what you may open. They give the program
capabilities (permissions) in `nvs.toml`. A database on another server needs the `db.open` capability
for its host.

A SQLite file needs `fs.read` for its path. Without `fs.write` for the path, it opens read-only. On a
server, a program can read the files in its application folder without a capability. The path
`:memory:` gives a database that exists only in memory, and it needs no capability.

The `[grants]` table in `package.toml` says which capabilities a package (a library your program
installs) may use. A package that writes a SQLite file needs `fs.write` in that table and in
`nvs.toml`.
