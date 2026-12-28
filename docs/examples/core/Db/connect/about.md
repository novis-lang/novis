Opens a connection to a database that is set up in `nvs.toml`. You give the name of its block.

A `[db.<name>]` block in `nvs.toml` has the address, the user and the password. Your program writes
only the name, so the password is not in your source code. To use a different server, change the
block. The program stays the same.

Every call with the same name returns the same connection while the request runs. So each function
that needs the database can call `Core\Db::connect` itself. You do not need to pass the connection as
a parameter. With `shared: false`, every call opens a new connection.

A server keeps a limited number of connections for each name. When they are all busy, the call waits.
The `timeout` option limits how long the whole call may take. When that time is over, the call throws
an `IOError`. Without `timeout`, opening a connection may take 30 seconds.

On a server, one request can have at most 4,096 files, connections and pipes open. Some operating
systems allow the whole server fewer than 16,384 open files. The limit of a request is then a quarter
of that number. Opening one more connection throws an `IOError`.

**Good to know:** the person who runs the server decides which blocks a program may open. `[app.capabilities.db]
connect` in `nvs.toml` lists the names. A name that is not in that list throws an error.
