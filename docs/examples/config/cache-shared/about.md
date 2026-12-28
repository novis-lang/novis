Sets the network store that `Core\Cache::shared` uses. All your servers see the same values in it.

`url` is the address of the store. Without it, the server has no shared cache. `password` is the
password, or `password_file` names a file that contains it. `timeout` limits the time to connect and
the time of each command.

A `rediss://` address uses TLS, and the server checks the store's certificate. `tls_pin`,
`tls_verify_host` and `tls_verify` change that check. For each of them, `[capabilities.tls]` must also
list the store's host, or the server does not start.
[TLS connections](/guides/how-to-use/tls-connections/) explains the errors.

The server trusts the values in the store. Someone who can write to the store can change your cached
values, and also your sessions if you keep them there. Allow only your own servers to connect to it. If
the store is on another machine, set a password and use a `rediss://` address. Otherwise, the server
prints the warning `W1041` at each start.

A program also needs the capability `cache.shared` to use the store. A capability is a permission in
`nvs.toml`.

You can change this block while the server runs.
