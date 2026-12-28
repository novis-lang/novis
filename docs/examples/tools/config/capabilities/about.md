`[capabilities]` lists what a program may do outside its own memory.

`fs.read` and `fs.write` are for files. `script.spawn` starts a script, and `process.exec` starts a
program. `net.connect`, `net.listen` and `net.local` are for the network. Others cover databases,
LDAP directories, mail and the shared cache. `file_transfer.connect` lists the
`[file_transfer.<name>]` blocks that a program may open. `tls.anchors`, `tls.pin`,
`tls.any_name` and `tls.insecure` list the hosts for which the TLS certificate check may be less strict.

With no `[capabilities]`, a command-line program may use any file, connect to public hosts and
loopback, and run any program. A server program may read its application folder, except `nvs.toml` and
names that start with `.`. It may connect to public hosts. It may write only in folders from
`Core\IO::createTemporaryDirectory`. Both may start a script from the application folder.

Every other capability needs a grant, which is a line under `[capabilities]`. The value is `true` for
all, or a list of directories, hosts or block names. `false` or `[]` allows nothing. A capability you
write replaces its default.

A call without its grant throws a `RuntimeError` that names the method, the capability and the
argument.

**Good to know:** paths compare whole folder names, so `data2` is not inside `data`. `fs.read` does
not allow running a script. Some folders are closed to every program and every extension, and no
grant opens them. These are `cache` and `run` in the data folder, and the folder that
`[opcache] file_cache_dir` names.
