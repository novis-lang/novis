Lists the servers that the debug viewer on a developer's machine can connect to.

Each entry has a `name` and an `address`. The address is the host and the port of that server's
`[debug.remote] listen`. Servers with the same `group` are behind one load balancer, which shares requests among them. The viewer
shows their requests together, and turns on recording on all of them at once.

`fingerprint` identifies the server's debug certificate. Run `nvs debug fingerprint` on the server,
and copy the line it prints into the entry. The server also writes its fingerprint to its log when
it starts. The viewer then connects only to a server with that certificate. Without a fingerprint,
the server needs a certificate for its host name.

**Good to know:** only `nvs debug` on a developer's machine reads this list. A server ignores it,
so one `nvs.toml` works for both. A change needs a restart of `nvs debug`. The list has no secrets,
so you can commit it with the project.
