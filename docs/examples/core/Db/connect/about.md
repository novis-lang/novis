Opens the database an operator set up, under the name they gave it.

A `[db.<name>]` block in `nvs.toml` holds the address, the user and the password. `Core\Db::connect`
opens the block with that name. Your program writes the name and nothing else, so a password never
reaches your source code. A deployment can also point the same program at a different server.

Every call with the same name gives back the same connection while the request runs. So each function
that needs the database can call `Core\Db::connect` itself. You do not need to pass the connection as a parameter. The `shared` option
turns that off, and then every call opens a new connection.

A server keeps a limited number of connections for each name. When they are all busy, the call waits.
The `timeout` option limits the whole call, and then the call throws an `IOError`. Without it, opening
a connection may take 30 seconds.

On a server, one request can have at most 4,096 files, connections and pipes open, or fewer where the
operating system allows few. One more connection throws an `IOError`.

**Good to know:** the operator decides which blocks a program may open. `[app.capabilities.db]
connect` in `nvs.toml` lists the names. A name that is not in that list throws an error.
