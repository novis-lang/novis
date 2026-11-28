Every setting in `nvs.toml` is written inside a block, and Novis accepts only the blocks that it
knows.

A block is a TOML table such as `[limits]`, or a list of tables such as `[[app]]`. `[limits]` and
`[limits.hard]` contain the resource limits. `[capabilities]` contains the grants. `[[app]]`
contains the settings of one application, and `[[include]]` reads other files. Other blocks
configure a named database (`[db.<name>]`), an LDAP directory (`[ldap.<name>]`), a mail server
(`[mail.<name>]`), a mailbox (`[imap.<name>]`), a file server (`[file_transfer.<name>]`), the
caches, the log,
HTTP, the web server and scheduled scripts.

A setting outside a block, an unknown key and an unknown block with a setting in it all give the
error `E0601`. Novis ignores an empty unknown block and gives the warning `W1024`. Novis
keeps every key that it accepts. `nvs config dump` prints each one, and a program reads one with
`Core\Config::get`.

**Good to know:** Novis keeps an accepted key even when the command you run does not use it. For
example, `nvs run` keeps `wall_time`, but it does not stop a program that runs longer than that.
