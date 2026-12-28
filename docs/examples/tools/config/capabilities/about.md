`[capabilities]` lists what a program may do outside its own memory. `fs.read` and `fs.write` are for
files, `net.connect` is for the network, and `process.exec` starts another program.

With no `[capabilities]`, a command-line program may use any file, connect to public hosts and
loopback, and run any program. A server program may read its application folder, except `nvs.toml` and
names that start with `.`. It may connect to public hosts. It may write only in folders from
`Core\IO::createTemporaryDirectory`. Both may read environment variables and start a script from the
application folder.

Every other capability needs a grant, which is a line under `[capabilities]`. The value is `true` for
all, or a list of directories, hosts or block names. `false` or `[]` allows nothing. A capability you
write replaces its default.

A call without its grant throws a `RuntimeError` that names the method, the capability and the
argument.

**Good to know:** paths compare whole folder names, so `data2` is not inside `data`. `fs.read` does
not allow running a script. No grant opens the folder of the compile cache, or the folders `cache` and
`run` in the data folder.
