Every setting in `nvs.toml` is written inside a block, and Novis accepts only the blocks that it
knows.

A block is a TOML table such as `[limits]`, or a list of tables such as `[[app]]`. `[limits]` and
`[limits.hard]` contain the resource limits. `[capabilities]` says what a program may do, such as
read files. `[[app]]` contains the settings of one application, and `[[include]]` reads other files.

Some blocks configure a named service: a database (`[db.<name>]`), an LDAP directory
(`[ldap.<name>]`) or a mail server (`[mail.<name>]`). `[imap.<name>]` is for a mailbox, and
`[file_transfer.<name>]` is for a file server. Other blocks configure the caches, the log, HTTP, the
web server and scheduled scripts.

A setting outside a block, an unknown key and an unknown block with a setting in it all give the
error `E0601`. Novis ignores an empty unknown block and gives the warning `W1024`.

**Good to know:** one `nvs.toml` can have the settings of every command. For example, `nvs run`
accepts `[server] listen`, but it does not start a web server. `nvs config dump` prints every setting,
and a program reads one with `Core\Config::get`.
