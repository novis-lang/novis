Sets the network store that `Core\Cache::shared` uses, where every server process and every machine sees
the same values.

`url` is the address of the store. It has no default. A server that sets no `url` has no shared cache. The
other keys say how the server connects. `password` is the password, or `password_file` names a file that
contains it. `database` is the database in the store
that the values use. `timeout` limits the connect and each command, so a store that stops responding
cannot block a request.

A `rediss://` address uses TLS, and the store's certificate is checked. `tls_pin`, `tls_verify_host`
and `tls_verify` make that check less strict. Each one needs the host in a list under
`[capabilities.tls]`: `pin`, `any_name` or `insecure`. Without it, the server does not start. If a
TLS connection fails, the error names the cause and the fix
([TLS connections](/guides/how-to-use/tls-connections/)).

A program also needs the capability `cache.shared` before it can use the store.

**Good to know:** you can change this block while the server runs. The next request uses the new store,
and so does the next scheduled job with `scope = "fleet"`. You do not need to restart the server.
