---
id: config
title: "Configuration: nvs.toml, limits and capabilities"
summary: the `nvs.toml` file — where it is read from, every block the binary accepts, resource limits and their ceilings, capability grants, per-application blocks, includes, secrets, and reading it from a program with `Core\Config`
keywords: nvs.toml, configuration, config, TOML, limits, memory limit, time limit, limits.hard, ceiling, capabilities, fs.read, fs.write, script.spawn, net.connect, net.listen, net.local, process.exec, cache.shared, capability, permission, sandbox, [[app]], entry, root, include, mode, development, production, read a setting, change a setting, .htaccess, secret, secrets, password_file, /run/secrets, SOPS, sops, age, encrypted secrets, sealed secrets, Vault, LoadCredential, mail, SMTP, DKIM, XOAUTH2, OAuth, capture, Core\Config
---

# The file and where it is read from

Configuration is one TOML file, `nvs.toml`. No `.htaccess` file, environment variable or
command-line switch sets a directive: what the file says is what is in force.

- `nvs` reads `./nvs.toml` from the **working directory**. It does not look in the program's
  directory.
- If there is no `./nvs.toml`, `nvs` reads `nvs.toml` in the data folder. The data folder is
  `.nvsdata` next to the `nvs` program, or the folder that `--data` names.
- If neither file exists, the configuration is empty. An empty configuration is complete and valid:
  nothing is limited, and nothing is granted. `nvs run`, `nvs serve`, `nvs test`, `nvs build` and
  `nvs check` then write `nvs.toml` into the data folder, with every key commented out. You can edit
  that file. `--no-init` stops them from writing it. Novis updates this file when you update Novis,
  unless you changed it. After you change it, Novis never touches it again.
- `--config <path>` (on any subcommand) names the file to read instead. Then `nvs` reads neither
  `nvs.toml`. Repeat it to read several files in order.
- A relative path inside a file starts at the folder of that file. This is true for an include, a
  capability folder, an `[[app]]` key and a secret file.
- An unknown key stops the run before the program starts, with the error `E0601`. The error names
  the block and the keys it expected. So a misspelled key always gives an error.

```toml file=nvs.toml
[limits]
memory = "256M"

[limits.hard]
memory = "512M"
```
```nvs
<?nvs
echo 'memory=', Core\Config::get('memory') ?? 'unset', "\n";
echo 'ceiling=', Core\Config::get('limits.hard.memory') ?? 'unset', "\n";
echo 'wall_time=', Core\Config::get('wall_time') ?? 'unset', "\n";
```
```output
memory=256M
ceiling=512M
wall_time=unset
```

# The blocks the binary accepts

Every setting is written in a block. A setting outside a block is the error `E0601`. The table below
lists every block that Novis accepts. Any other block with a setting in it stops the start with the
error `E0601`. An unknown block with no setting in it gives the warning `W1024`, and Novis ignores the
block.

| Block | Contains |
|---|---|
| `[limits]`, `[limits.hard]` | the resource limits of a request, and the highest value a request may raise each one to |
| `[mode]` | `default`, the mode a program starts in, and `ceiling`, the least strict mode it may change to. A mode is `"production"` or `"development"` |
| `[capabilities]` | what a program may do outside its own memory, such as `fs.read` |
| `[[app]]` | the settings of one application: `root` or `entry`, `mode`, `origin`, `[app.limits]`, `[app.limits.hard]`, `[app.capabilities]` |
| `[[include]]` | reads other configuration files: `path`, `dir`, `optional` |
| `[cache.memory]`, `[cache.shared]` | the two caches of `Core\Cache`. `[cache.memory]` has `max_size` and `fill_wait`. `[cache.shared]` has `url`, `password`, `password_file`, `database` and `timeout`. The folder for compiled code is another cache, and `[opcache] file_cache_dir` sets it |
| `[db.<name>]` | `driver`, `path`, `host`, `port`, `user`, `password`, `password_file`, `database`, `tls_ca_file`, `statement_cache`, `time_zone`, `slow_query`, `journal_mode`, `pool` |
| `[db.<name>.pool]` | `max`, `idle`, `lifetime`, `acquire`: the connection pool's bounds, written as a table. `pool = false` turns the pool off |
| `[db] pool` | `pool = false` in `[db]` turns the pool off for every database connection, also for `Core\Db::open`. The pool's bounds go in `[db.<name>.pool]` |
| `[mail.<name>]` | an SMTP server a program sends mail through. Its keys are listed below this table |
| `[mail.<name>.pool]` | `max`, `idle`, `lifetime`, `acquire`: the bounds of the block's kept connections, as `[db.<name>.pool]` has them. `pool = false` opens a new connection for every message |
| `[imap.<name>]` | a mailbox that `Core\Imap::open` reads over IMAP, or a folder of `.eml` files. Its keys are listed below this table |
| `[file_transfer.<name>]` | a file server that `Core\FileTransfer::open` connects to over SFTP, FTPS or FTP, or a folder on disk. Its keys are listed below this table |
| `[file_transfer.<name>.pool]` | `max`, `idle`, `lifetime`, `acquire`: the limits for the connections that Novis keeps open between requests, as in `[mail.<name>.pool]`. `pool = false` opens a new connection for every `open` |
| `[ldap.<name>]` | a directory that `Core\Ldap::connect` opens: `url` (one URL or a list), `base`, `user`, `password`, `password_file`, `tls` (`"required"`, the default, or `"none"`), `timeout` and `pool` |
| `[log]` | `handler`, `handler_reserve_memory`, `handler_reserve_time`, `target`, `max_size`, `keep`, `format`, `level`, `access`, `client_ip` |
| `[regex]` | `backtracking`: `"allow"` (the default), `"warn"` or `"deny"`. It sets what happens to a pattern with lookaround, a backreference or a possessive quantifier. With `"warn"`, such a pattern written directly in `Core\Regex::compile` gives a warning. With `"deny"`, it does not compile, and a pattern built while the program runs throws a `RuntimeError`. A program cannot change this setting |
| `[http]` | `[http.errors] detail`; `[http.headers]`; `[http.cors]`; `[http.cookies]`; `[http.client]` |
| `[tls.client]` | `roots`, `min_version`: the certificates every TLS client trusts, and the lowest TLS version. [TLS connection errors](/guides/how-to-use/tls-connections/) says what each failed connection means, and which setting fixes it |
| `[server]`, `[[server.mount]]` | the web server's listen addresses, timeouts and mounts |
| `[debug]`, `[metrics]`, `[trace]`, `[opcache]`, `[deferred]` | the settings of each, on their own pages. [`[debug] mode`](/reference/config/debug/#debug-mode) lists the probes that are on. A probe records what a program does while it runs. Examples are `"profile"` and `"coverage"`. `[debug] tls_cert_file` and `tls_key_file` name the certificate of the debug viewer. [TLS connection errors](/guides/how-to-use/tls-connections/) says what the viewer prints when a browser does not trust it. [`[debug.remote]`](/reference/config/debug/#debug-remote) lists the developers who may read a server's debug records, and [`[[debug.server]]`](/reference/config/debug/#debug-server) lists the servers a developer's viewer connects to. [The debug viewer](/tools/debug-viewer/#debug-a-server) shows both |
| `[[extension]]`, `[[schedule]]` | extension paths; scheduled scripts |
| `[ext.<name>]` | the settings of one extension. The extension's manifest lists the keys and their types. The server does not start when the block has a key that the manifest does not list. It also does not start when no loaded extension uses the block |

A `[mail.<name>]` block has these keys:

- The server and the sender: `host`, `port`, `from`, `from_name` (the name the receiver sees), `return_path` (the address that bounced mail goes to) and `timeout`.
- The sign-in: `user`, `password`, `password_file` and `auth`. `auth` is `plain`, `login` or `xoauth2`.
- `tls` is `implicit`, `starttls` or `none`. On port 465 the default is `implicit`. On another port the default is `starttls` when the block has sign-in keys, and `none` when it does not. When `tls` is not set, the default is `none` and `host` is another machine, each start gives the warning `W1042`. To send without encryption and without the warning, write `tls = "none"`.
- For `xoauth2`: `oauth_token_url`, `oauth_client_id`, `oauth_client_secret`, `oauth_client_secret_file`, `oauth_scope`, `oauth_refresh_token` and `oauth_refresh_token_file`.
- To sign each message with DKIM: `dkim_selector`, `dkim_key_file` and `dkim_domain`.
- `capture = true` keeps each message and sends nothing. `pool` sets the bounds of the kept connections, as `[mail.<name>.pool]` in the table above.

An `[imap.<name>]` block has these keys:

- The server: `host`, `port` and `timeout`. The default port is 993, and the default timeout is `30s`.
- The sign-in and the `xoauth2` keys are the same as in `[mail.<name>]`.
- `tls` is `implicit`, the default, or `starttls`. A connection without TLS is not allowed.
- `directory` reads `.eml` files from a folder on disk, and no server is used. Each subfolder is a mail folder, and each `<uid>.eml` file is a message. A block with `directory` has no other key.

A `[file_transfer.<name>]` block has these keys:

- `protocol` is `sftp`, `ftps` or `ftp`. `ftp` is not encrypted, so it is allowed only for an `anonymous` sign-in, with no password.
- The server: `host`, `port` and `timeout`. The default timeout is `30s`.
- The default port is 22 for `sftp`. It is 21 for `ftp`, and for `ftps` with `tls = "explicit"`. It is 990 for `ftps` with `tls = "implicit"`.
- `root` is the folder on the server that every path starts from. Without it, paths start in the folder of the sign-in.
- The sign-in: `user`, `password` and `password_file`. Without `user`, an `ftp` or `ftps` block signs in as `anonymous`. An `sftp` block needs `user`.
- `tls` is for `ftps` only. It is `explicit`, the default, or `implicit`. With `explicit`, the connection starts without encryption and is encrypted before the sign-in.
- An `ftps` block also takes the TLS keys below this list: `tls_ca_file`, `tls_pin`, `tls_verify_host`, `tls_verify` and `tls_min_version`. An `sftp` or `ftp` block takes no TLS key.
- For `sftp` only: `key_file` is a private key in the OpenSSH or PKCS#8 format. `key_passphrase` or `key_passphrase_file` unlocks an encrypted key.
- For `sftp` only: `host_key` is the `SHA256:` fingerprint of the server's host key, or a list of them. `known_hosts_file` is the path of an OpenSSH `known_hosts` file. An `sftp` block must have one of the two. `nvs config host-key <host>` prints the fingerprints of a server.
- `directory` reads and writes a folder on disk, and no server is used. A block with `directory` has only this key. Any other key, also `pool`, is not valid.
- `pool` sets the limits for the connections that Novis keeps open between requests, as `[file_transfer.<name>.pool]` in the table above. It is for `sftp`, `ftps` and `ftp` blocks.

Every `[db.<name>]`, `[ldap.<name>]`, `[mail.<name>]`, `[imap.<name>]` and `[cache.shared]` block,
and a `[file_transfer.<name>]` block with `protocol = "ftps"`,
also takes these TLS keys. `[cache.shared]` takes all of them except `tls_ca_file`. The table
above lists only some of them in each block's row. Each key changes how the server's certificate is
checked:

| Key | Does | Needs this grant for the host |
|---|---|---|
| `tls_ca_file` | trusts the certificates in this PEM file, in place of `[tls.client] roots` | none |
| `tls_pin` | accepts a server whose public key has this `sha256//` hash. It is a string or a list | `tls.pin` |
| `tls_verify_host = false` | checks the certificate chain, but not the host name | `tls.any_name` |
| `tls_verify = false` | checks neither the chain nor the host name. The connection is still encrypted | `tls.insecure` |
| `tls_min_version` | the lowest TLS version, `"1.2"` or `"1.3"`. It cannot be lower than `[tls.client] min_version` | none |

If the grant does not list the block's host, the server does not start. The error `E0601` names
the key and the grant. With `tls_verify = false`, another machine on the network can answer in place of
the server. It can then read the queries and the results. SQL Server sends the password in a form
that is easy to decode, so that machine can also read the password.

`nvs config dump` prints every setting, and a program reads one with `Core\Config::get`. This is also
true for a setting that the current command does not use, such as `[server] listen` under `nvs run`.

# Values and units

A value is written the way the key's unit reads it, and the *key* decides the unit — `m` is
mebibytes under `memory` and minutes under `wall_time`:

| Unit | Spelling | Bare number means |
|---|---|---|
| size | a whole number with `K`, `M`, `G` or `T` (also `KB`/`KiB`, …); case does not matter | bytes |
| duration | a whole number with `ns`, `us`, `ms`, `s`, `m`, `h` or `d` | seconds |
| count | a whole number, no suffix | — |
| ratio | a number from `0` to `1` | — |

One number, one suffix: `90` and `2m` are durations, `1m30s` and `1.5m` are not. `false` under a
ceiling key means *no ceiling*. A value that does not parse in its key's unit is **not** refused
by `nvs run` or `nvs config check` in this build; it is simply not a quantity anything enforces.

```toml file=nvs.toml
[limits]
wall_time = "30s"

[limits.hard]
wall_time = "5m"
```
```nvs
<?nvs
echo '2m: ', Core\Config::set('wall_time', '2m') ? 'ok' : 'refused', "\n";
echo '90: ', Core\Config::set('wall_time', '90') ? 'ok' : 'refused', "\n";
echo '1m30s: ', Core\Config::set('wall_time', '1m30s') ? 'ok' : 'refused', "\n";
echo '8x tasks: ', Core\Config::set('max_tasks', '8x') ? 'ok' : 'refused', "\n";
echo 'now ', Core\Config::get('wall_time'), "\n";
```
```output
2m: ok
90: ok
1m30s: refused
8x tasks: refused
now 90
```

# `[limits]` and `[limits.hard]`

`[limits]` sets the limits a request **starts with**. `[limits.hard]` sets the **highest value** a
request may raise a limit to with `Core\Config::set`. When `[limits.hard]` does not set a key, the
highest value is the value the request started with. So a program can lower that limit, but it
cannot raise it. There is one exception. A command-line run, such as `nvs run` or `nvs test`, with
no `[limits.hard] memory` may raise its own `memory` to any value. On a server, a request, a
connection, a scheduled script and a queued job cannot raise a limit above its highest value.

When `[limits] memory` is not set, every program may hold 128M. When `[limits] cpu_time` is not
set, a request, a connection, a scheduled script and a queued job may use 30s of processor time.
`nvs run` and `nvs test` have no `cpu_time` limit unless you set one. `false` removes a limit, except
where the table says that it does not.

The value `0` is an error for `memory`, `max_output`, `cpu_time`, `wall_time`, `request_body` and
`upload_total`. `Core\Config::set` with `0` for one of them returns `false`.

| Key | Unit | Meaning |
|---|---|---|
| `memory` | size | the memory a request may use |
| `cpu_time` | duration | the processor time the request spends computing. The time of every script and task that the request starts is added to it. Time spent waiting on a database, a socket or a sleep does not count |
| `wall_time` | duration | the time from start to finish, waiting included |
| `max_tasks` | count | how many tasks may run at the same time |
| `max_output` | size | the bytes written to the response |
| `max_regex_steps` | count | how many steps a regular expression with lookaround, a backreference or a possessive quantifier may take on one string before it throws an error. Any other regular expression has no step limit |
| `max_multipart_parts` | count | how many parts a multipart form body may have, text fields included (default 1000, ceiling 10000). A body with more parts makes the call that reads the form throw an error |
| `fatal_reserve_memory` | size | the part of `memory` kept for the limit handler (`Core\Fatal::onLimit`). A request cannot raise it, and `[limits.hard]` does not take it |
| `fatal_reserve_time` | duration | the part of `cpu_time` kept for the same handler |
| `max_script_depth` | count | how deep `spawn script` may nest (default 64). A request cannot raise it |
| `max_decompressed` | size | the most bytes one `Core\Compress` or `Core\Zip` decompression may produce when it keeps its output in memory (default 64M). A request cannot raise it, and `false` does not remove it |
| `max_decompressed_streamed` | size | the most bytes one streamed decompression may produce (default 1G). A streamed decompression writes its output in blocks and does not keep it in memory. `Core\Zip::stream`, `Core\Zip::extract` and the spreadsheet reader for a large sheet use it. It is never below `max_decompressed`. A request cannot raise it, and `false` does not remove it |
| `max_decompression_ratio` | count | the most bytes of output for each byte of compressed input (default 1000). A call can pass a lower value in its own arguments, but not a higher one |
| `memory_high_water` | ratio | a part of `memory`, between `0` and `1`. When the memory peak of a request reaches it, one `Warn` record is written to the log when the request ends. The record gives the peak, the limit and the route. When it is not set, nothing is written. A request cannot raise it |

`[limits.hard]` takes only the keys a request may raise: `memory`, `cpu_time`, `wall_time`,
`max_tasks`, `max_output`, `max_regex_steps` and `max_multipart_parts`.

A request that goes over `memory`, `cpu_time`, `wall_time`, `max_tasks` or `max_output` does **not throw
an exception**, so the program cannot `catch` it. The request stops. The handler registered with
`Core\Fatal::onLimit` runs. It may use the memory and the time that `fatal_reserve_memory` and
`fatal_reserve_time` keep for it. `FATAL: …` is written to standard error, and `nvs run` exits with `1`. Output
already written to standard output stays.

```toml file=nvs.toml
[limits]
memory = "16M"
```
```nvs exit=1
<?nvs
echo 'before the cap', "\n";
array<string> $ballast = [];
int $slabs = 0;
while ($slabs < 64) {
    $ballast[] = Core\Str::repeat('x', 1048576);
    $slabs++;
}
echo 'never printed', "\n";
```
```output
before the cap
```

**`cpu_time` and `wall_time` limit different things.** `wall_time` limits how long a client waits.
`cpu_time` limits how much processor time one request uses. So `cpu_time` stops a loop that never
ends. Only `wall_time` stops a request that waits a long time for a slow query.

Set `cpu_time` lower than `wall_time`. Otherwise a loop that never ends reaches `wall_time` first.
One kind of request is different. It starts scripts with `spawn script` and the option
`on: "worker"`, and these scripts run on other processor cores at the same time. Novis adds up the
processor time of all of them. So such a request can reach `cpu_time` before `wall_time`, also when
`cpu_time` is the higher value.

A request that needs more time, such as a large report, raises its own limit with
`Core\Config::set("cpu_time", "40s")`, up to `[limits.hard]`. The starting value stays the same for
every other request. Novis reads the processor clock about twice a second. So a request may run up
to half a second past `cpu_time`. Linux, macOS and Windows have a processor clock for each thread.
On a platform without one, `cpu_time` is not checked at all, and the server says so when it starts.

`memory = false` is no limit. A program with no limit can grow until the machine runs out of
memory. A program can also lower its own limit with `Core\Config::set("memory", "64M")`.

**`nvs run` checks these limits too.** A program that passes `memory`, `cpu_time`, `wall_time`,
`max_tasks` or `max_output` under `nvs run` is stopped, as a request is.

# `[mode]`

```toml
[mode]
default = "production"     # what an application starts in: "production" or "development"
ceiling = "development"    # the most permissive mode any code may select; unset = the default
```

Both keys are stored and readable: `Core\Config::get("mode.default")` answers what the file set,
and `Core\Config::set("mode.default", "development")` is accepted for the request when `ceiling`
allows `development`, and returns `false` otherwise. `set("mode.ceiling", …)` always returns
`false`: only the file sets it. `Core\Env::mode()` returns `Development` when the file sets
`development`, and `Production` otherwise. `Core\Config::get("mode")`
(without `.default`) answers `null`, and `set("mode", …)` returns `false`.

In `development` mode, a server checks the `Host` header of each request from this machine. A host
it does not know gets `421`. The server chapter's section *Development: the `Host` check* lists the
allowed hosts, and `[server] development_hosts` adds more.

<!-- primer -->
# `[capabilities]`

A capability is a named permission. A program needs one for every effect outside its own memory,
such as reading a file, writing a file or starting another script. A grant is a line under
`[capabilities]` in `nvs.toml` that gives a capability to the program.

Some capabilities have a default, so they need no grant. The default can depend on how the program
runs: on the command line, or as server work. Server work is what `nvs serve` starts, such as a
request or a scheduled script. The app folder is the folder of the program's entry file. When
an `[[app]]` block with a `root` applies to that file, the app folder is that `root`.

**Files.** A command-line run (`nvs run`, `nvs test`) may read and write every file.
Server work may read the files in its app folder, except `nvs.toml` and files whose name
starts with `.` (such as `.env`).
It may write only in the directories `Core\IO::createTemporaryDirectory` made for it.

**Outbound connections.** Every run may connect to any public host. A loopback address (`127.0.0.1`,
`::1`) is allowed on a command-line run. It is allowed in server work when the configuration sets
`[mode] default = "development"`. Every other private address needs a grant: its address or range in
`[capabilities.net] internal`.

**Programs.** A command-line run may start any program. A bare name such as `git` is looked up on
`PATH`. Novis skips a relative folder in `PATH`. Server work starts a program only when
`[capabilities.process] exec` lists it. In `exec = ["git"]`, the name is looked up on `PATH` when the
configuration loads. If the name is not found, the configuration does not load. To list a folder, end
it with a slash, such as `"bin/"`. Without the slash, Novis reads it as a program name.

**Scripts.** Every run may start a script of its app folder with `spawn script`. This does not include
a script in a folder whose name starts with `.`. It also does not include a script in a directory that
`Core\IO::createTemporaryDirectory` made. Any other script needs a `script.spawn` grant.

**Environment variables.** Every run may read them. Write `env = false` under `[capabilities]` to
forbid it. A package is a folder of code with its own `package.toml`. It may read them only when its
line in the `[grants]` table of your application's `package.toml` contains `"env"`.

Every other capability is **denied** until you write a grant for it. A key you write
replaces its default, so `false` and an empty list both deny. This table is the complete list of
capabilities:

| Capability | Guards | Scope of a grant |
|---|---|---|
| `fs.read` | `Core\IO::read` and every other read | the directories readable |
| `fs.write` | `Core\IO::write` and every other write | the directories writable |
| `script.spawn` | starting another script with `spawn script` | the directories a target script may live under |
| `net.connect` | outbound connections | the hosts reachable |
| `net.listen` | listening on an address and a port | the `address:port` pairs the program may listen on. Each one must match exactly. A `net.connect` grant does not allow listening |
| `net.local` | connecting to a Unix socket, or listening on one | the paths or directories reachable. `net.connect` and `net.local` are separate grants |
| `net.internal` | connecting to a private or loopback address | the addresses or address ranges reachable, such as `"172.18.0.0/16"`. It is written as `internal` under `[capabilities.net]` |
| `net.connect_to` | a call that names the host's address itself with `connectTo` | the hosts |
| `net.downgrade` | following a redirect from `https` to `http` | the hosts |
| `process.exec` | starting a subprocess | the programs runnable |
| `debug.trace`, `debug.profile` | writing a trace or a profile | where it may be written |
| `db.connect`, `db.open` | opening a `[db.<name>]` block; a program-supplied database address | the block names; the hosts |
| `db.schema` | changing tables with `Core\Db\Schema::applySafe` and `applyIncludingRisky` | the block names |
| `ldap.connect`, `ldap.open` | opening an `[ldap.<name>]` block; a program-supplied directory URL | the block names; the hosts |
| `ldap.cleartext` | an LDAP login without TLS, with `tls = "none"` | the hosts |
| `mail.send` | sending through a `[mail.<name>]` block | the block names |
| `imap.connect` | opening an `[imap.<name>]` block with `Core\Imap::open` | the block names |
| `file_transfer.connect` | opening a `[file_transfer.<name>]` block with `Core\FileTransfer::open` | the block names |
| `cache.shared` | the store that `[cache.shared] url` names, used by `Core\Cache::shared()` and `Core\RateLimit::consume` | `true` or `false`: a deployment has one shared store |
| `tls.anchors`, `tls.pin`, `tls.any_name`, `tls.insecure` | a TLS check that is less strict. `tls.anchors` lets a call trust its own certificates. `tls.pin` lets it accept a server by the hash of its public key. `tls.any_name` turns off the check of the host name. `tls.insecure` turns off the whole certificate check. The same grants apply to the TLS keys of a client block | the hosts |
| `queue.purge` | removing a queue's rows with `Core\Queue::delete` and `purge` | the queue names |
| `env` | reading environment variables with `Core\Env::get`, `secret` and `all`, and `Core\Config::secret` | `true` or `false`, as `env = false` under `[capabilities]`. The default is `true` |

`nvs.toml` accepts every capability in this table.

A grant is a list or `true` or `false`. A dotted key is the same as a nested block:

```toml
[capabilities.fs]
read = ["data", "/var/app/uploads"]   # these roots, resolved against this file's directory
write = false                         # denied (the same as an empty list)

[capabilities]
script.spawn = true                   # unrestricted
```

Novis first turns a path into its full form, without `..` or links. It then compares whole folder
names. So `data/../etc` is not under `data`, and `data2` is not under `data`. A grant to read a file
does not allow running it as a script.

Some folders are closed to every program and every extension, and no grant opens them. These are
`cache` and `run` in the data folder, and the folder that `[opcache] file_cache_dir` names.

**A denied call throws an ordinary `RuntimeError`.** Its message names the method, the capability
and the argument. A program can catch it and continue. In this example, the program catches two
denied calls:

```toml file=nvs.toml
[capabilities.fs]
read = ["data"]
write = []
```
```txt file=data/greeting.txt
hello from data
```
```nvs
<?nvs
echo Core\Str::trim(Core\IO::read('data/greeting.txt')), "\n";

try {
    Core\IO::write('data/out.txt', 'x');
} catch (RuntimeError $denied) {
    // The message ends with the full path of the file. This prints the part before the path.
    echo Core\Str::before($denied->message, ' for '), "\n";
}

try {
    echo Core\IO::read('main.nvs');
} catch (RuntimeError $denied) {
    echo Core\Str::before($denied->message, ' for '), "\n";
}
```
```output
hello from data
Core\IO::write needs the capability `fs.write`
Core\IO::read needs the capability `fs.read`
```

# Network grants: the addresses and endpoints they reach

`net.connect` carries a second key, because a granted host is not automatically a reachable address:
an outbound connection to a loopback, private, link-local or unspecified address is refused whatever
the grant says, since a hostname an attacker influenced can resolve into one. A deployment that must
reach an internal service names the addresses or ranges it means:

```toml
[capabilities.net]
connect = ["metrics.internal"]          # the names reachable
internal = ["10.4.0.9", "172.18.0.0/16"] # the denied addresses this deployment reaches anyway
```

An `internal` entry is an IP address or a CIDR range. A hostname is not allowed, `true` is not
allowed, and neither is a range with bits set after its prefix, such as `10.0.0.5/8`. It grants
nothing on its own: an address named there is still only reached under a host `connect` grants.

With no `internal` written, loopback is allowed on a command-line run and in a `development`
configuration. A program that changes its own mode to `development` does not get loopback. A
written `internal` list replaces this default, so it must name loopback too if the program needs it.

`net.listen` has no such key, because the policy's terms invert under a bind: binding loopback is
the contained case and binding the unspecified address is the exposed one, so `connect`'s denied
ranges would refuse the safe spelling and admit the dangerous one. An entry is an `address:port`
written out in full instead, matched as the endpoint it names rather than as the string it was written as, and
one that does not parse as an endpoint matches nothing. `true` is every endpoint this process may
bind.

```toml
[capabilities.net]
listen = ["0.0.0.0:8080", "[::1]:9000"]   # the endpoints bindable
```

Both questions are about an endpoint a *program* names. A store an operator wrote into
`[cache.shared] url` is authorized by that writing, so `cache.shared` grants it and neither the host
nor the address is asked about — which is why a shared store on the loopback needs no `internal`
exception and no `connect` entry.

# Extension grants: what a component may reach

An extension can read files, write files and send HTTP requests only when it is granted that. The
extension gets only what all of these allow:

1. The `grants` key of the extension's `[[extension]]` entry in `nvs.toml`.
2. The extension's manifest: a description inside the `.nvsx` file. It lists the files and hosts that
   the extension asks for.
3. The program that calls the extension. Novis checks the capabilities that the program has when it
   makes the call, such as `fs.read` in the `[capabilities]` block.
4. The line for the calling package in `[grants]`, in your application's `package.toml`. This is only
   for a call from a package or another namespace with such a line. The line must list `fs.read` for an
   extension that asks to read files. It must list `fs.read` and `fs.write` for one that asks to write,
   and `net.connect` for one that asks for hosts. Otherwise the call does not compile. An extension can
   also contain Novis code. That code is a package too, so it needs its own line.

```toml
[[extension]]
path   = "geo.nvsx"
sha256 = "…"
grants = { read = ["data/geo/"], write = ["data/out/"], connect = ["tiles.example.com"] }
```

`read` and `write` are lists of folders. A relative path starts in the folder of the configuration file
that contains it. The code of the extension opens a file by its full path, such as
`/srv/app/data/geo/roads.csv`. It may read files in a `read`
folder, and read and write files in a `write` folder. `connect` is a list of hosts that the
extension may send HTTP requests to. `grants` has no other keys.

An entry without `grants` gives the extension no files and no hosts. `nvs ext inspect` prints what a
manifest asks for, so you can read it before you write `grants`.

The program's own grants apply too. If the program may read only `data/geo/roads/`, the extension
reads only there, even when `grants` names `data/geo/`. A `write` folder needs both `fs.read` and
`fs.write` in the program's capabilities. A request from the extension is sent like a request from
`Core\Http\Client`, so the address rules of `net.connect`, TLS checks and the proxy apply to it.

A file outside the granted folders, or a host that is not granted, is an error in the extension.
How the extension reports it is up to the extension. An extension cannot use `..` or a symbolic link
to open a file outside a granted folder. No grant opens the folders `cache` and `run` in the data
folder, or the folder that `[opcache] file_cache_dir` names. On a server, its open files count toward
the files that one request may have open, at most 4,096.

# `[[app]]` — per-application blocks

An application is an entry file path. A `[[app]]` block names either a directory (`root`: every
entry file beneath it) or one file (`entry`), never both and never neither (`E0609`), and carries
the directives for programs it covers:

```toml
[[app]]
root = "."                       # every .nvs under this file's directory
origin = "https://example.test"  # what Core\Router::urlAbsolute prepends

[app.capabilities.script]
spawn = true

[[app]]
entry = "jobs/nightly.nvs"       # one file exactly
mode = "production"

[app.limits]
memory = "128M"

[app.limits.hard]
memory = "256M"

[app.capabilities.script]
spawn = false                    # a block may take a grant away as well as give one
```

When `nvs run <file>` starts, every block whose key covers the file applies, **least specific
first** — the global blocks, then `root` blocks from the widest down, then the `entry` block — and
a later block's value replaces an earlier one's. So a block may narrow a limit, lower a ceiling, or
withdraw a capability the global tree granted. A `root` or `entry` that does not exist refuses the
run rather than silently matching nothing. `[app.limits]` and `[app.limits.hard]` take the same
keys as their global namesakes.

```toml file=nvs.toml
[limits]
memory = "256M"

[limits.hard]
memory = "512M"

[[app]]
entry = "main.nvs"

[app.limits]
memory = "128M"

[app.limits.hard]
memory = "256M"
```
```nvs
<?nvs
echo Core\Config::get('memory'), "\n";
echo '300M: ', Core\Config::set('memory', '300M') ? 'ok' : 'refused', "\n";
echo '200M: ', Core\Config::set('memory', '200M') ? 'ok' : 'refused', "\n";
```
```output
128M
300M: refused
200M: ok
```

# `[[include]]` — a tree of files

A file may pull in others, and the result is one flat stream of assignments in which **the later
assignment wins** — an included file may override the file that included it, and every override is
recorded (`nvs config dump --origin` prints both sides).

```toml
[[include]]
path = "conf.d/local.toml"   # one file, relative to this file's directory

[[include]]
dir = "conf.d"               # every *.toml directly inside, in filename order; not recursive

[[include]]
path = "secrets.toml"
optional = true              # absent is fine; unreadable or unparseable is not
```

An include that names a missing file without `optional = true` is `E0605`; a cycle is `E0606`.
Array-of-tables blocks (`[[app]]`, `[[include]]`, `[[schedule]]`, `[[extension]]`) accumulate
across the tree; a plain value is replaced.

```toml file=nvs.toml
[limits]
memory = "128M"

[[include]]
path = "conf.d/local.toml"
```
```toml file=conf.d/local.toml
[limits]
memory = "256M"
```
```nvs
<?nvs
echo Core\Config::get('memory'), "\n";
```
```output
256M
```

# Trust

A configuration file says what a program may do, such as read files or connect to a host. A person who
can change the file can give the program more rights. So `nvs serve` checks who can change its
configuration. It makes this check when it starts, and each time it applies a changed file.

The server checks these files, and the folder of each one:

- every configuration file, with the files that an `[[include]]` block reads
- each secret file that the configuration names, such as `password_file`
- each certificate file that the configuration names, such as `tls_ca_file`

When a path goes through a symbolic link, the server also checks the folder of the link.

A file or folder passes when both of these are true:

- Its owner is the account that runs the server, or an administrator. On Linux and macOS that is
  `root`. On Windows it is `Administrators`, a member of `Administrators`, or `SYSTEM`.
- No other account can write to it. On Linux and macOS, neither the group nor other accounts may have
  the right to write.

When the check fails at the start, the server does not start. The error is `E0607`. When it fails for a
changed file, the server keeps the configuration it has and writes `E0607` to the log. Other accounts
may read a configuration file. When others can read a secret file, the server prints a warning and
starts.

These files pass on Linux when the server runs as an account in the group `novis`. Only `root` can
write to them, and the group can read them:

```text
drwxr-x---  root  novis  /opt/novis/config/
-rw-r-----  root  novis  /opt/novis/config/nvs.toml
drwxr-x---  root  novis  /opt/novis/config/conf.d/
-rw-r-----  root  novis  /opt/novis/config/conf.d/10-limits.toml
```

`chmod 0664 /opt/novis/config/nvs.toml` gives the group the right to write, and the next start
fails with `E0607`.

`nvs run`, `nvs test` and `nvs check` do not check who can change the configuration. `nvs config check`
does it only with `--as <account>`. Give it the account that runs the server:

```text
nvs config check --as novis /opt/novis/config/nvs.toml
```

The server also checks the file in which it keeps the sessions. That is `sessions/session.sqlite` in
the data folder, which is `.nvsdata` next to the `nvs` program by default. If another account can
write to it, `Core\Session` throws an `IOError`.

[Installing on a host](#tools-install) lists the permissions that pass, the commands that set them
on Windows and on Linux, and what each error message means.

# Secrets from files

A directive that contains a secret has a `_file` sibling. The file's **whole content** is the
value. Exactly one trailing newline (and a `\r` before it) is removed, and nothing else is trimmed.
Only one of the pair may be set. Setting both is `E0608`. These directives have such a pair:
`[db.<name>] password`, `[mail.<name>] password`, `[mail.<name>] oauth_client_secret`,
`[mail.<name>] oauth_refresh_token`, `[imap.<name>] password`, `[imap.<name>] oauth_client_secret`,
`[imap.<name>] oauth_refresh_token`, `[file_transfer.<name>] password`,
`[file_transfer.<name>] key_passphrase`, `[ldap.<name>] password`, `[http.client.proxy] password`,
`[http] csrf_key` and `[cache.shared] password`:

```toml
[db.main]
driver = "postgres"
host = "db.internal"
password_file = "/run/secrets/db-password"

[mail.relay]
host = "smtp.internal"
from = "app@example.test"
user = "app"
password_file = "/run/secrets/mail-password"
```

The value is read at boot, and again each time the configuration is applied, never per request. It
never appears in a diagnostic or a dump. `nvs config dump` prints `<secret>` and names the file the
value came from. So an audit can check the file without seeing the credential.
`Core\Config::get("db.main.password")` returns the value. `Core\Config::get("db.main.password_file")`
returns the path as it was written, so a program can say where a credential came from without
printing it.

The server checks a secret file in the same way as a configuration file (the section *Trust*). An
account that can change the file chooses the
credential the server connects with. So the boot stops with an error when another account can
**write** a secret file. When another account can only **read** it, the boot gives a warning and
continues. A Docker Compose secret is mounted `0444`, and a Kubernetes secret volume defaults to
`0644`. Inside a container, a file that others can read is normal.

A credential is used exactly as it was written, and no part of the runtime trims one. A password may
begin or end with a space. Such a space is hard to see. Novis never prints the content of a secret file.
In a TOML line, a space at the end of the value is only one character before the closing quote. So
the boot warns `W1007`, names the directive, and continues with the value.

A URL in `nvs.toml` must not contain a user name or a password, such as
`redis://:secret@cache.example.com`. The server does not start, and the error is `E0669`. Write the
password in `password` or `password_file`.

There is no `${ENV_VAR}` interpolation and no `--set`. A directive's value is written in the file,
or it is the content of a file the directive names.

## Encrypted secrets: SOPS, `age`, sealed secrets

Novis decrypts nothing itself, and does not need to. Every common secret-management tool can write
the secret to a plaintext file. A `_file` directive reads that file.

| How the deployment manages secrets | What it produces | What `nvs.toml` names |
|---|---|---|
| [SOPS](https://getsops.io/) with `age` or a KMS, in a task runner or a `make` target | `sops -d --extract '["db"]["password"]' secrets.enc.yaml > /run/novis/db-password` | `password_file = "/run/novis/db-password"` |
| SOPS under systemd | a `sops -d` in `ExecStartPre`, or `LoadCredential=` | `password_file = "/run/credentials/novis.service/db-password"` |
| Docker Compose | a `secrets:` entry, mounted `0444` | `password_file = "/run/secrets/db-password"` |
| Kubernetes: Flux's kustomize-sops, the SOPS operator, Sealed Secrets, an external-secrets sync | a `Secret`, mounted as a volume | `password_file = "/etc/secrets/db-password"` |
| Vault or a cloud secret manager | an agent or sidecar templating a file | `password_file = "/run/novis/db-password"` |

Two things make this setup safe and reliable. First, write the decrypted file where only the serving
account can read it. A `tmpfs` mount works, and so does the directory that systemd's
`LoadCredential=` gives the unit. The boot warns about a file the rest of the host can read. Second,
decrypt **before** the server starts. When a `password_file` does not exist yet, the boot stops with
an error that names the path. So the operator sees the problem at boot, not at the first request.

This keeps the decryption key out of the serving process. The process with the master key and the
process serving requests are different processes. A file path is the only thing they share.

# Reading and changing it from a program: `Core\Config`

`Core\Config::get`, `set`, `restore` and `all` are the program's view of the configuration.

- A name is the dotted path the file writes: `limits.hard.memory`, `log.level`, `mode.default`.
  A limit's name alone, such as `memory`, `cpu_time` or `wall_time`, is the setting in `[limits]`.
- `get` returns the current value of a setting as text. A value from the file is written exactly
  as the file writes it. A setting the file does not write gives its built-in default, such as
  `128M` or `30s`.
- `get` returns `null` in three cases. The first is a setting with no default, such as `wall_time`.
  The second is a setting that is not written, such as `[log] target`. The third is a name whose
  value is a table or a list.
- `set` changes a setting **for this request only**. The change ends with the request. No other
  request sees it, and a script this request starts does not see it either.
- `set` returns `false` and changes nothing when the change is not allowed. That is a setting a
  request may not change, or an unknown name. It is also a value that is not valid for the setting,
  or a value above its ceiling in `[limits.hard]`. `set` never throws an error.
- `restore` deletes this request's change to one setting. The setting has the file's value or its
  default again.
- `all` returns every current value as an array, with the dotted names as keys, in name order. The
  example below prints three of them.

```toml file=nvs.toml
[limits]
memory = "128M"

[limits.hard]
memory = "256M"

[log]
level = "info"
```
```nvs
<?nvs
use Core\Config;

echo '256M: ', Config::set('memory', '256M') ? 'ok' : 'not allowed', "\n";
echo '1G: ', Config::set('memory', '1G') ? 'ok' : 'not allowed', "\n";
// The compiler checks a setting name written as text in `set`. These two names would not
// compile there. Here they are in variables, so each call runs and returns `false`.
string $cache = 'opcache.file_cache_dir';
string $unknown = 'no.such.key';
echo 'file_cache_dir: ', Config::set($cache, '/tmp/nvs') ? 'ok' : 'not allowed', "\n";
echo 'unknown: ', Config::set($unknown, '1') ? 'ok' : 'not allowed', "\n";
Config::set('log.level', 'debug');

foreach (Config::all() as string $name => string $value) {
    if ($name == 'limits.memory' || $name == 'log.level' || $name == 'session.short_lived') {
        echo $name, ' = ', $value, "\n";
    }
}

Config::restore('memory');
echo 'restored: ', Config::get('memory'), "\n";
```
```output
256M: ok
1G: not allowed
file_cache_dir: not allowed
unknown: not allowed
limits.memory = 256M
log.level = debug
session.short_lived = 2h
restored: 128M
```

The file gives the value each request starts with. A request may change only the keys in the
second table below, and each row says how. `Core\Config::set` returns `false` for every other key.
The compiler checks a name written as text in the call. If the name is not in the table, the
program does not compile.

The `apply` column says whether a running server applies a change to the file by itself, or only
at its next start. Only `[server] listen`, `socket_mode`, `workers` and `watchdog_margin` wait for
the next start (the server chapter, § *What reaches a running server*).

<!-- generated: directives -->

<!-- generated: settable -->

# Auditing a tree

`nvs config check` reads the configuration and reports what it contains. Its exit status is not `0`
when the configuration has an error. `nvs config dump` prints every key in force. That is each key a
file sets, and the default value of every other key. `--origin` adds the file that set each key and
the file it replaced. A default value shows `default`, or `default (production)` when the mode chose
it. `--toml` prints the keys the files set as one TOML document. The `nvs` command chapter describes
both commands with the other subcommands.

```text
$ nvs config check nvs.toml
ok: 1 file, 4 directives set, 0 overrides, 0 warnings
$ nvs config dump nvs.toml
app.0.limits.wall_time = "120s"
app.0.root             = "."
limits.memory          = "256M"
limits.wall_time       = "30s"
log.target             = "stderr"
```

The example shows the four keys that the file sets and one default. The real list has every
default.
