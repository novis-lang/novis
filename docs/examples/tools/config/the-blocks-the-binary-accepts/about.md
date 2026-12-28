Every setting in `nvs.toml` is written inside a block, and Novis accepts only the blocks that it
knows.

A block is a TOML table such as `[limits]`, or a list of tables such as `[[app]]`. `[limits]` and
`[limits.hard]` contain the resource limits. `[capabilities]` contains the grants. `[[app]]`
contains the settings of one application, and `[[include]]` reads other files.

Some blocks configure a named service: a database (`[db.<name>]`), an LDAP directory
(`[ldap.<name>]`) or a mail server (`[mail.<name>]`). `[imap.<name>]` is for a mailbox, and
`[file_transfer.<name>]` is for a file server. Other blocks configure the caches, the log, HTTP, the
web server and scheduled scripts.

A setting outside a block, an unknown key and an unknown block with a setting in it all give the
error `E0601`. Novis ignores an empty unknown block and gives the warning `W1024`. Novis
keeps every key that it accepts. `nvs config dump` prints each one, and a program reads one with
`Core\Config::get`.

**Good to know:** Novis keeps an accepted key even when the command you run does not use it. For
example, `nvs run` keeps `[server] listen`, but it does not start a web server.
