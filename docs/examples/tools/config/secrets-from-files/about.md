A key that ends in `_file` reads a secret, such as a password, from a separate file, so the secret
is not written in `nvs.toml`.

Several settings have this form, such as `password_file` in `[db.<name>]`. The whole content of the file is the value. Novis removes one line break at the end and
changes nothing else. Setting both `password` and `password_file` is the error `E0608`.

Novis reads the file when the server starts and each time the configuration is applied.
`nvs config dump` prints `<secret>` and the name of the file, and never the value.

Novis decrypts nothing. Tools such as SOPS, Docker Compose, Kubernetes and Vault can write a plain
file before the server starts, and `password_file` names that file.

A URL in `nvs.toml` must not contain a user name or a password. The server does not start, and the
error is `E0669`.

**Good to know:** the server does not start when another account can write to the secret file. It
prints a warning when another account can read it. A space at the start or end of a password is kept,
and Novis prints the warning `W1007`.
