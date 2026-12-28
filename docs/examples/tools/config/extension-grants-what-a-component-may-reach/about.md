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

When the call is in a package, that package needs a line in `[grants]`, in the `package.toml` of your
application. The line lists `fs.read` for an extension that reads, and `net.connect` for one that
connects. An extension that writes also needs `fs.write`. An extension can also contain Novis code.
That code is a package too, so it needs its own line in `[grants]`.

**Good to know:**

- An extension cannot use `..` or a symbolic link to open a file outside a granted folder.
- No extension can open the compile cache, also with a grant for its folder.
- On a server, one request can have at most 4,096 files, connections and pipes open. The open files of
  an extension count too. One more is an error.
