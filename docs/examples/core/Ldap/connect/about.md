Connects to an LDAP directory that is set up in `nvs.toml`. An LDAP directory is a server that has
the users and groups of an organization, such as Active Directory.

An `[ldap.<name>]` block in `nvs.toml` has the server's URL, the account to log in with and its
password. Your program passes only the name, so the password is never in your source code.

The block can list more than one URL. The servers are tried in that order, and the first one that
responds is used. If none responds, the call throws a `Core\Ldap\LdapError`, and its `kind` is
`Unavailable`.

Every call with the same name returns the same connection while the request runs.

**Good to know:** the person who runs the server decides which blocks a program may open.
`[capabilities.ldap] connect` in `nvs.toml` lists the names. A name that is not in the list throws a
`RuntimeError`.

A block with `tls = "none"` and an `ldap://` URL sends everything as plain text, also the password.
The host of the URL must then be in `[capabilities.ldap] cleartext`. If it is not, the call throws a
`Core\Ldap\LdapError`, and its `kind` is `EncryptionRequired`.
