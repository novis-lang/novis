An extension can read files, write files and send HTTP requests only when three parties all allow
it.

The person who runs the server writes `grants` on the extension's `[[extension]]` entry in
`nvs.toml`. `read` and `write` are lists of folders, and `connect` is a list of hosts. An entry
without `grants` gives the extension no files and no hosts.

The author of the extension lists the files and hosts that it needs. This list is in the manifest, a
description inside the `.nvsx` file. If the manifest does not ask to write files, the extension
cannot write. `nvs ext inspect` prints what an extension asks for.

The program that calls the extension sets the last limit. An extension never reaches more than that
program may reach.

A package that calls such an extension needs a line in `[grants]`, in the `package.toml` of your
application. The line lists `fs.read` for an extension that reads, and `net.connect` for one that
connects. An extension that writes also needs `fs.write`. Novis code inside an extension is a package
too, and it needs its own line.

**Good to know:**

- An extension cannot use `..` or a symbolic link to open a file outside a granted folder.
- On a server, the files that an extension has open count with the files, connections and pipes of the
  request. One request can have at most 4,096 open. If an extension opens one more, it gets an error.
