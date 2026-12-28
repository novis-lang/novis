Connects to an LDAP directory, such as Active Directory, that is set up in `nvs.toml`.

An `[ldap.<name>]` block in `nvs.toml` has the server's URL, the account to log in with and its
password. `Core\Ldap::connect` opens the block with that name and logs in as that account. Your
program passes only the name, so the password is never in your source code.

The block can list more than one URL. The servers are tried in that order, and the first one that
answers is used. If none answers, the call throws a `Core\Ldap\LdapError`, and its `kind` is
`Unavailable`.

Every call with the same name returns the same connection while the request runs. After the request,
the server can keep the connection open and use it again for a later request. With `pool = false` in
the block, the connection is closed when the request ends.

**Good to know:** the operator decides which blocks a program may open. `[capabilities.ldap] connect`
in `nvs.toml` lists the names. A name that is not in the list throws a `RuntimeError`.

A block with `tls = "none"` and an `ldap://` URL sends everything as plain text, also the password.
The host of the URL must then be in `[capabilities.ldap] cleartext`. If it is not, the call throws a
`Core\Ldap\LdapError`, and its `kind` is `EncryptionRequired`.
