Sets the network store that `Core\Cache::shared` uses, where every server process and every machine sees
the same values.

`url` is the address of the store. It has no default. A server that sets no `url` has no shared cache. The
other keys say how the server connects. `password` is the password, or `password_file` names a file that
contains it. `database` is the database in the store that the values use. `timeout` limits the time to
connect and the time of each command, so a store that stops responding cannot block a request.

A `rediss://` address uses TLS, and the store's certificate is checked. Three keys of
`[cache.shared]` change that check. `tls_pin` replaces it with a check of the server's public key.
The other two make it less strict. For each of the three keys, you must also write the store's host
in a list in the block `[capabilities.tls]`. Without that entry, the server does not start.

| Key in `[cache.shared]` | What it does | List in `[capabilities.tls]` |
|---|---|---|
| `tls_pin` | accepts only a server with this public key | `pin` |
| `tls_verify_host = false` | does not check the host name in the certificate | `any_name` |
| `tls_verify = false` | does not check the certificate | `insecure` |

If a TLS connection fails, the error names the cause and the fix
([TLS connections](/guides/how-to-use/tls-connections/)).

The server trusts the values in the store. Someone who can write to the store can change your cached
values, and also your sessions if you keep them there. Allow only your own servers to connect to it. If
the store is on another machine, set a password and use a `rediss://` address. If the password or TLS is
missing for such a store, the server prints the warning `W1041` at each start.

A program also needs the capability `cache.shared` before it can use the store. A capability is a
permission in `nvs.toml`.

**Good to know:** you can change this block while the server runs. The next request uses the new store.
So does the next scheduled job with `scope = "fleet"`, which runs once for all servers together.
