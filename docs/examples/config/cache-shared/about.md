Sets the network store that `Core\Cache::shared` uses, where every server process and every machine sees
the same values.

`url` is the address of the store. It has no default. A server that sets no `url` has no shared cache. The
other keys say how the server connects. `password` is the password, or `password_file` names a file that
contains it. `database` is the database in the store that the values use. `timeout` limits the connect
and each command, so a store that stops responding cannot block a request.

A `rediss://` address uses TLS, and the store's certificate is checked. Three keys make that check less
strict, and each needs the host in a list under `[capabilities.tls]`. `tls_pin` needs `pin`.
`tls_verify_host` needs `any_name`. `tls_verify` needs `insecure`. Without that entry, the server does
not start.

If a TLS connection fails, the error names the cause and the fix
([TLS connections](/guides/how-to-use/tls-connections/)).

The server trusts the values in the store. Someone who can write to the store can change your cached
values, and also your sessions if you keep them there. Allow only your own servers to connect to it. Set a
password, and use a `rediss://` address if the store is on another machine. If one of the two is missing
there, the server prints the warning `W1041` at each start.

A program also needs the capability `cache.shared` before it can use the store.

**Good to know:** you can change this block while the server runs. The next request uses the new store,
and so does the next scheduled job with `scope = "fleet"`.
