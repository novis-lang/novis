`[capabilities]` lists what a program may do outside its own memory.

`fs.read` and `fs.write` are for files. `script.spawn` starts a script, and `process.exec` starts a
program. `net.connect`, `net.listen` and `net.local` are for the network. Others cover databases,
LDAP directories, mail and the shared cache. `file_transfer.connect` lists the
`[file_transfer.<name>]` blocks that a program may open with `Core\FileTransfer::open`. The grants `tls.anchors`, `tls.pin`,
`tls.any_name` and `tls.insecure` list the hosts where a TLS certificate check may skip a step.

With no `[capabilities]`, a command-line program may use any file, connect to public hosts and
loopback, and run any program. A server program may read its application folder, except `nvs.toml` and names that start with `.`. It may write only in folders that `Core\IO::createTemporaryDirectory` returns, and connect to public hosts.
Both may start a script from the application folder. Every other capability is denied until you write a grant for it.

A grant is `true` for all, or a list of directories, hosts or block names. `false` or `[]` allows nothing.
A capability you write replaces its default.

A call without its grant throws a `RuntimeError` that names the method, the capability and the
argument.

**Good to know:** paths compare whole folder names, so `data2` is not inside `data`. `fs.read` does
not allow running a script.
