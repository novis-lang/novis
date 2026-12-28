---
id: server
title: The HTTP server
summary: `nvs serve`, the `[server]` block and its mounts, how a request finds the file that answers it, what a program reads about the door it came through, what reaches a running server, `nvs reload`, the drain, what happens when the client goes away and `nvs service`
keywords: nvs serve, nvs reload, reload now, program reloaded, program reload failed, server, HTTP, disconnect, client disconnect, client goes away, cancel_on_disconnect, disconnect_grace, restart, restart required, deploy, hot reload, zero downtime, symlink, settle, revalidate_freq, listen, port, --listen, --port, [server], [[server.mount]], mount, prefix, host, scan, entry, origin, root, dispatch, static, static files, trusted_proxies, development_hosts, Host header, 421, Misdirected Request, loopback, DNS rebinding, X-Forwarded-For, X-Forwarded-Proto, client IP, health_path, health check, max_in_flight, workers, timeout, drain, drain_timeout, graceful shutdown, reload, nvs service, service, systemd, Windows service, Core\Request::mount, Core\Request\Mount, Core\Router::url, multi-tenant, subdirectory, virtual host, front controller, try_files, development server, nginx, Apache, .htaccess, RewriteBase, SCRIPT_NAME, PATH_INFO, DocumentRoot
---

# nvs serve

    nvs serve [<file>] [--listen <host:port> | --port <n>] [--config <path>]...

`nvs serve` runs an application until the process is stopped. It answers HTTP requests on every
core. It also runs the jobs of each `[[schedule]]` block and the workers of the `[queue]` block,
when the configuration has them. Every file it serves is compiled before the server accepts a
connection. Every request runs in an isolate: its own memory, which it shares with no other request.

The compile cache is the folder where Novis keeps compiled code. The server saves two things there
for each file: what the type checker found, and the compiled code. In development mode
(`[mode] default = "development"`), a start with no changed file uses both. It type-checks and
compiles no file.

A mount whose file does not compile does not stop the start. The server writes its errors to the
log, and its requests answer `500` until the file is fixed. The other mounts are served as usual.
The start fails only when no mount compiles.

The development server and the production server are the same command. In production, a proxy
in front of the server connects to it on `127.0.0.1` or a Unix socket. The proxy does TLS,
compression and rate limiting. The server does none of these.

What is served depends on the file named and on whether the configuration writes a mount table:

| Start | What is served |
|---|---|
| `nvs serve app.nvs`, no `[[server.mount]]` written | `app.nvs` at `/`, its own directory as the mount root |
| `nvs serve`, mounts written | every mount in the table, under the global configuration |
| `nvs serve app.nvs`, mounts written | the table, and `app.nvs` must be one of its entries; the `[[app]]` blocks matching it apply to every mount |
| `nvs serve`, no mounts written | refused: nothing was named |

`--listen` replaces `[server] listen` for this run. `--port` replaces only the port, and keeps the
host that the file sets. You cannot use both flags together. `--config` reads a configuration file instead of
`./nvs.toml` and the `nvs.toml` in the data folder (the configuration chapter). With nothing written
anywhere the server listens on `127.0.0.1:8000`.

# The `[server]` block

```toml
[server]
root               = "/srv/app"           # the folder with every file that [[server.mount]] names; required with such a block
listen             = ["127.0.0.1:8000"]   # "host:port" entries, or an absolute path for a Unix socket
socket_mode        = "0660"               # Unix-socket entries only
dispatch           = "entry"              # "entry" or "path"; the default is "entry", or "path" in development
static             = false                # send static files, such as images; the default is false, or true in development
trusted_proxies    = []                   # empty: forwarding headers are never read
development_hosts  = []                   # in development, the extra hosts a request from this machine may use
health_path        = ""                   # "" is off
max_in_flight      = 10000                # requests in flight before a 503
workers            = 4                    # CPU cores that accept connections; the default is every core
header_timeout     = "10s"                # the total time to send the headers of a request
body_idle_timeout  = "30s"                # the longest pause while a client sends the body
write_idle_timeout = "30s"                # the longest pause while a client reads the response
keepalive_timeout  = "75s"                # the longest wait for the next request on an open connection
drain_timeout      = "30s"                # after a stop: the time a running request has to finish
```

A running server applies a change to any key here by itself, except `listen`, `socket_mode` and
`workers`. A change to one of those three takes effect at the next start. The same is true for
`watchdog_margin`, a key that sets when the server reports a worker that has stopped.

`listen` is a list. An entry that starts with `/` is the path of a Unix socket. Use a Unix socket when
a proxy on the same machine sends the requests. `socket_mode` sets the file permissions of the socket,
so it says who may connect. On Windows the server listens on TCP only.

With `dispatch = "entry"`, every request of an application runs its one entry file. With
`dispatch = "path"`, the path of the URL can also name the `.nvs` file that runs. With `static = true`,
the server also sends files such as images. When you do not set these two keys, `[mode] default` in
`nvs.toml` decides. In development, the defaults are `"path"` and `true`. In production, they are
`"entry"` and `false`. No request can change them.

`workers` is the number of CPU cores that accept connections. A request over `max_in_flight` gets the
status `503` with a `Retry-After` header, and no program runs for it.

The server also checks its memory before it starts a request. It takes the memory of the machine,
or of the container, and keeps `128M` for itself. A new request starts only when the memory that
the running requests use now, plus the memory limit of one request, fits in the rest. That limit is
`[limits.hard] memory`, else `[limits] memory`, else `128M`. For a request that already runs, the
server counts only the memory it uses now, and not its limit. With `memory = false`, a request
starts while the running requests use less than the rest. When no request is running, a request
always starts. A request that cannot start gets the status `503`. If the running requests together
grow past the rest, the server stops the request that grew, with an error that says the server's
memory is full.

`header_timeout` is the total time a client has to send the request line and the headers. The time starts
at the first byte of the request. Before that byte, the connection waits up to `keepalive_timeout`.
This is the same for the first request on a new connection and for every later request.
`keepalive_timeout` must be longer than the idle timeout your proxy uses for its connections to
the server. Otherwise the proxy can send a request on a connection that the server is closing, and
the client gets a `502` error.
`body_idle_timeout`, `write_idle_timeout` and `keepalive_timeout` limit a pause: the time starts again
each time data is sent or received. None of the four timeouts can be turned off.

A WebSocket or an event stream stays open after its request. The block `[server.connection]` sets the
limits of such a connection: `max_open`, `max_frame`, `max_message`, `idle_timeout`, `max_lifetime`
and `send_timeout`. Each one has a default.

# Mounts: which file answers a request

A mount maps a URL onto one entry file under `[server] root`. It matches on `prefix`, on `host`,
or on both, and names either `entry` (one file) or `scan` (a glob):

```toml
[server]
root = "/srv/www"

[[server.mount]]
scan   = "*/public/index.nvs"             # one mount per match; * captures one path segment
prefix = "/{1:lower}"                     # {1} is the first capture; :lower is the only transform
origin = "https://{1:lower}.example.com"  # what Core\Router::urlAbsolute prepends here

[[server.mount]]
prefix = "/admin"
entry  = "Backoffice/public/index.nvs"    # replaces a scanned mount with the same prefix and host

[[server.mount]]
host   = "shop.example.com"               # compared without regard to case
entry  = "Shop/public/index.nvs"
```

- When the server starts, it looks for the files that match each `scan`. Each match becomes one
  mount. The server looks again when a scanned directory changes, and when a reload changes `root`
  or a mount.
- In a `scan`, `*` matches exactly one path segment: one name between two `/`. The name may have
  letters, digits, `.`, `_` and `-`, and it must not start with a dot.
- `{n}` is the text that the nth `*` matched, written as the directory name is. `{n:lower}` is the
  same text in lower case. So a directory named `Blog` is served at `/blog`.
  `Core\Request::mount()` still returns `Blog`. Any other text in braces is an error at start and
  under `nvs config check`.
- `root` is required when the file has a mount. Every path that a mount finds must be inside it. A
  relative `root` is read from the folder of the file it is written in.
- Two explicit mounts with the same `prefix` and `host` are an error. When a `scan` matches no
  file, the server does not start.
- A mount whose entry file does not compile at start is still served. Its requests get `500` until
  an edit compiles, and `nvs service status` lists it. The `origin` check runs on it when it first
  compiles.
- A mount only chooses the entry file. It has no `mode`, no limits and no capabilities. Those
  settings are in the `[[app]]` block for the entry file's path, which the configuration chapter
  describes. Most often the mount and the `[[app]]` block name the same directory.

<!-- src: `rule:http-server/a-mount-table-expands-at-boot`, `rule:http-server/a-mount-carries-no-policy` -->

## How a request resolves

```
1. longest match:  host mounts by prefix  ->  host-less mounts by prefix  ->  404
2. strip the prefix
3. static = true   and the rest names an existing non-.nvs file under the mount root  -> serve it
4. dispatch = "path" and the rest names an existing .nvs file under the mount root    -> run it
5. otherwise                                                                          -> run the mount's entry
```

In production, `dispatch = "entry"` and `static = false`. So steps 3 and 4 do not run, and every
request runs the mount's entry. In development, when neither key is written, the server uses
`dispatch = "path"` and `static = true`. That works like `try_files $uri /index.nvs` in nginx.

A prefix is matched exactly. In steps 3 and 4, the URL must write the file name exactly as it is on
the disk. On every platform, these names find no file:

- a name in another case;
- a name with a dot or a space added at its end;
- a Windows short name, such as `REPORT~1.NVS`.

A slash at the end of a URL is never added or removed, so `/users` and `/users/` are two URLs.
`HEAD` runs as `GET`, and the server does not send the body.

`health_path` is off by default. When you set it, the server checks it before every mount. It
returns `200` with an empty body while the server accepts requests. It returns `503` while the
server finishes its last requests before it stops. It checks no database or other service, and it
writes nothing to the log.

<!-- src: `rule:http-server/a-request-resolves-in-five-steps`, `rule:http-server/health-path-is-off-and-checks-nothing` -->

## Development: the `Host` check

In `development` mode, the server checks the `Host` header of every connection that comes from this
machine. A local proxy is checked too, whatever it writes in `X-Forwarded-For`. The host must be
one of these:

- `localhost`, or a name that ends in `.localhost`, such as `blog.localhost`
- a loopback address, such as `127.0.0.1` or `[::1]`
- the `host` of a `[[server.mount]]`
- an entry in `[server] development_hosts`

Any other host gets `421 Misdirected Request`. The body is one line of text with the host and the
setting to change:

```text
421 Misdirected Request: this development server does not answer for the host "app.test".
Add "app.test" to development_hosts in the [server] block of nvs.toml to allow it.
```

The log has a `Warn` line with the same host and setting. It is written once per host per minute.
This check stops a web page on another site from using your development server. Such a page can
make its own name point at `127.0.0.1`.

A local proxy that sends its own host name needs that name in `development_hosts`:

```toml
[server]
development_hosts = ["app.test"]   # the host name alone, without a port
```

Each entry is one host name or one IP address. Write an IPv6 address in brackets. A port, `*`
and `/` are not allowed. A request from another machine is not checked. In `production` mode,
no request is checked.

<!-- src: `rule:http-server/a-development-server-answers-the-hosts-it-knows` -->

## Static files

With `static = true`, step 3 serves the exact file and nothing else:

- There is no directory listing. `index.html` is the only file served for a directory.
- The `Content-Type` comes from a fixed table of file extensions. An unknown extension gets
  `application/octet-stream`.
- Each response has `Cache-Control: no-cache` and one strong `ETag`.
- A request with one valid `Range` gets that part of the file. Any other `Range` gets `416`.

A `.nvs` file is never served as text, under any setting, from any mount. Static serving is meant
for development and for a few files. It sends no `max-age`, and it does not look for a compressed
copy of a file.

<!-- src: `rule:http-server/static-serving-is-one-policy` -->

# Links between modules

A module is one program on the server, with its own entry file. A module can link to a route of
another module. It writes an `autoload` line with `links: true` for the folder of the other module.
Novis reads those classes for their routes only. It does not compile them, and your program cannot
call them.

```nvs
autoload('../src', { prefix: 'Framework\{..}', code: true, routes: true, links: true }); // this module's own classes
autoload('../../*/src', { prefix: 'Framework', links: true }); // every module, for links only

use Framework\Shop\View\Index;

echo Core\Router::url(Index::show, ['id' => 3]); // /shop/item/3
```

The compiler checks the link the same way it checks a link inside one program. The method must
exist and have a `#[Route]`, and every capture needs a value. The server then picks the mount the
link goes through. It takes the first of these that serves the route:

1. A mount from the same `[[server.mount]]` block. All modules of one `scan` are one block.
2. A mount on the same host. The link is a path.
3. A mount on another host that has an `origin`. The link starts with that origin.

When two mounts match at the same step, the one whose block has `canonical = true` is used:

```toml
[[server.mount]]
prefix    = "/shop"
entry     = "Shop/public/index.nvs"
canonical = true                    # the main mount of this entry
```

- With no `canonical` mount, or with two, the server does not start. The message names both blocks
  and the route. Two mounts of one entry that no link needs are allowed.
- Two `canonical = true` blocks for one entry are an error, also when no link needs them.
- A link to a module that does not compile throws an error when it runs. The other modules still
  start.
- `nvs config check --mounts` prints every mount and the mount each link goes through.
- `Core\Router::urlSigned` cannot link to another module. The module that checks a signature must
  also create it.

<!-- src: `rule:routing/a-link-reaches-another-module`, `rule:http-server/a-canonical-mount-breaks-a-tie` -->

# What a program reads about its door

The matched prefix is stripped before the program runs, so `Core\Request::path()` is the
remainder and one compiled program serves at `/`, at `/shop` or at `{1}` with no change.
`Core\Request::mount()` returns the rest: `prefix()` is what was stripped, `captures()` the glob
captures of the mount that matched, in order, `tainted` because which mount answers is the
client's choice. It is never `null` — a program served without a mount table reads `""` and an
empty array — and outside a request it throws.

```nvs skip
<?nvs
// Mounted by `scan = "*/public/index.nvs"` at `prefix = "/{1:lower}"`, so
// `/acme/orders` arrives here with `path()` equal to `/orders`.
Core\Request\Mount $mount = Core\Request::mount();
tainted string $tenant = $mount->captures()[0];
echo 'serving ', $tenant, ' under ', $mount->prefix(), "\n";
```

`Core\Router::url` puts the same prefix in front of every link it builds, so a link is never
assembled from a route's declared path by hand, and `Core\Router::urlAbsolute` prepends the
mount's `origin`, falling back to the `[[app]]` block's. A program run from the command line is
mounted nowhere: the prefix is empty and nothing else changes.

<!-- src: `rule:routing/a-request-reads-its-mount`, `rule:routing/link-carries-the-mount-prefix` -->

# Behind a proxy: `trusted_proxies`

```toml
[server]
listen          = ["127.0.0.1:8000"]
trusted_proxies = ["10.0.0.5", "10.1.0.0/16"]   # one address, and one block of addresses
```

`trusted_proxies` lists the proxies whose forwarding headers the server reads. An entry is one
address or one block of addresses, IPv4 or IPv6. The server prints a note at start for an entry
that is neither, and does not use that entry. A change to the list applies to the next request,
without a restart.

**The list is empty.** This is the default, and the server reads no forwarding header.
`Core\Request::clientIp()` returns the address that connected, and `Core\Request::scheme()` returns
`http`. A program can still read `X-Forwarded-For` with `Core\Request::header`. The result is a
`tainted` string: a value that came from the client and is not checked yet.

**The list has the address that connected.** `clientIp()` returns the last address in
`X-Forwarded-For` that is not in the list. A client can send its own `X-Forwarded-For`. The proxy
adds the real address after it. So the server does not use the addresses that the client wrote.

`scheme()` returns `https` when the last value in `X-Forwarded-Proto` is `https`. Only the response
to such a request has the HSTS header. That header tells the browser to use HTTPS for this site.
`X-Forwarded-For` is the only address header that the server reads.

```nvs skip
<?nvs
// The proxy at 10.0.0.5 sent `X-Forwarded-For: 192.0.2.99, 203.0.113.7`
// and `X-Forwarded-Proto: https`.
?tainted string $client = Core\Request::clientIp(); // "203.0.113.7"
tainted string $scheme = Core\Request::scheme(); // "https"
```

`clientIp()` returns `null` when the proxy wrote `unknown` in place of the address. A port after
the address is not part of the result. When the address the server would use is not an IP address,
the server answers `400` and runs no program.

**The address that connected is not in the list.** The server reads no forwarding header of that
request, the same as with an empty list.

**A Unix socket.** When the list is not empty, the server also reads the forwarding headers of a
request that arrives over a Unix socket. The operating system decides who may connect to the
socket, so it needs no entry of its own. With an empty list, `clientIp()` returns `null` for such a
request.

A production server can print one warning at start. It does this when its configuration has a
`[server]` block, `trusted_proxies` is empty, and it listens only on loopback addresses or Unix
sockets. A server like this is usually behind a proxy. Without the list, every request has the
address of the proxy, or no address.

**In `development` mode,** the server checks the `Host` header of each request from a proxy on this
machine. For this check, the server uses the address that connected. It does not read
`X-Forwarded-For`. A proxy that sends its own host name needs that name in
`[server] development_hosts`. The section *Development: the `Host` check*, under *Mounts*, has the
details.

<!-- src: `rule:http-server/trusted-proxies-is-empty-and-empty-reads-nothing` -->

# What reaches a running server

A running server takes a change without a restart, except a change to four keys.

**A code change.** The server checks every file a program has loaded once per `[opcache]
revalidate_freq`, off the request path. A server started in development mode also gets an event
from the operating system when you save a file, and checks at once. When a file changed, the server
waits until no file of the program has changed for `[opcache] settle`: `1s` in production, `25ms`
in development. Then it compiles the program again, and the next request runs the new code. Only
the functions that changed are compiled. With `[opcache] incremental`, which is `true` in
development, only the files that changed are checked. If you save again while the server compiles
in development mode, the server stops that compile and starts a new one. The new compile uses the
work that the stopped compile finished. A request that is already running finishes on the code it
started with. A file added where the program looks for one, or a
file removed, is a change too. This works in every mode, so a deploy needs no step after it.
`nvs reload` makes the change take effect at once.

A change that does not compile fails the requests that reach it, with its error message. These
requests do not get the last version that compiled. When the file is fixed, the next check
finds the fix.

**A configuration change.** The server checks its own configuration files every two seconds. When
you save a file, the server reads all of its configuration files again and checks them. Then the next
request uses the new configuration. Every reload writes one `configuration reloaded` line to the log.
Its `applied` field lists the keys that changed. Its `ignored` field lists the changed keys that need
a restart. `invalidated` is the number of compiled program files that the server compiles again.

A file with an error changes nothing. The server writes `configuration reload refused` to the log
once, with the error and its line, and keeps the configuration it has. A reload starts only in two
ways: when you save a file, and when you run `nvs reload`.

**Four keys need a restart**: `[server] listen`, `[server] socket_mode`, `[server] workers` and
`[server] watchdog_margin`. A port below 1024 needs a privilege the server gave up after it opened
the socket. `socket_mode` is applied only when a socket is opened, and `workers` sets how many cores
accept requests. `watchdog_margin` is how long a worker may stay past the deadline of its oldest
request before the server reports that the worker has stopped. A changed one takes effect at the
next start. Until then, the server writes `configuration restart pending` to the log once, with the
key, the running value and the new one. The shipped `nvs.toml` ends each of these four lines with
`restart required`:

```toml
[server]
#listen = ["127.0.0.1:8000"]          # default; restart required
#socket_mode = "0660"                 # default; restart required
#workers = 4                          # default: one per core; restart required
#watchdog_margin = "5s"               # default; restart required

[opcache]
#revalidate_freq = "2s"               # how often the server checks the files a program loaded
#settle = "1s"                        # how long they must stay unchanged before a compile
#incremental = false                  # keep checked files and compiled functions between compiles
```

## Deploying

Copying files into place is safe, even when the copy takes a few seconds. The server compiles only
after the program's files have stopped changing for `settle`. If a file changes while it compiles,
the server does not use that compile. It compiles again once the files stop changing.

An upload that can pause for longer than `settle`, over a slow link or with a large archive, goes
into a new directory. When the upload is complete, switch a link such as `current` to it. The server
resolves the link at the start of each compile and again at the end, so it never builds one program
from two releases. Under `nvs serve <file>` the next compile after the switch reads the new release,
and static files still come from the release the server started with. A `[[server.mount]]` table
resolves its links when the server starts, so a switch reaches it at the next start.

## What no compiler can check

The compiler checks that the new code agrees with itself. It cannot check data that the old code
wrote and the new code reads: cache entries, sessions, queued jobs and database rows. Requests that
started before a change finish on the old code, so for a short time both versions write. Write the
new code so that it reads what the old code wrote. For example, a job that gains a field needs a
default for the jobs queued without it.

<!-- src: `rule:config/an-edit-reaches-the-next-request-without-a-restart`, `rule:config/a-broken-edit-fails-the-requests-that-resolve-it`, `rule:config/the-config-is-an-immutable-snapshot`, `rule:config/reloadability-is-its-own-field`, `rule:config/a-reload-names-what-it-could-not-apply` -->

<!-- primer -->
# nvs reload

    nvs reload [--config <path>]... [--data <dir>] [--json]

`nvs reload` makes a running `nvs serve` use what is on disk now. Run it after you edit code or
configuration. The server checks its configuration files and every program it has loaded
immediately. It does not wait for `[opcache] settle`, the time the files must stay unchanged before
an automatic compile. The command returns when every compile has ended:

| Exit code | Meaning |
|---|---|
| `0` | every server replied, and every server uses the files on disk |
| `1` | there is an error, or one of the servers did not reply |
| `2` | no server is running for this data folder, or every server is shutting down |

```text
$ nvs reload
server 4120: configuration unchanged, 1 program reloaded, 0 programs with errors
```

Exit code `1` has two causes, and the output names each one:

- There is an error. The command prints each error of a configuration file or a program with its
  file and line, such as `  error: shop/index.nvs:12: ...`. An error inside the server's own check
  is printed as `  error: server: ...`, and its details are in the server's log.
- A server did not reply. Its line is `server 4120: could not be reached: ...` or
  `server 4120: closed the connection without a reply`. The command cannot say which files that
  server uses. Look in that server's log.

On Windows, the command also checks that the server it reached is the process the data folder
names. Any other process is reported as `could not be reached`.

A server that is shutting down does not reload. Its line is `server 4120: is stopping, so it did
not reload`. This line does not make the exit code `1`. When every server is shutting down, the
exit code is `2`.

The command finds the data folder the same way `nvs serve` does, and reloads every server that uses
it. Only the account that runs the server, or an administrator, can reload it. A request cannot.
`--json` prints one JSON document with a `servers` array.

A program with an error is not replaced. Its requests fail with the error until it is fixed. A
program that no request has loaded yet is compiled by its first request.

A reload can arrive while the server compiles a program. If no file changed after that compile
started, the reload waits for it. If a file changed, the server stops that compile and starts a new
one. The command returns when the program uses the new code. In development
mode, a saved file reaches the server without `nvs reload`.

The server still checks the files by itself every `revalidate_freq`. When you or a coding agent run
`nvs reload` after each batch of edits, set a long interval. A forgotten reload then still takes
effect within that time:

```toml
[opcache]
revalidate_freq = "1h"
```

Each program a reload replaces writes one `program reloaded` line to the log. Each program that does
not compile writes one `program reload failed` line, with the first error. A `program reloaded`
line has four counts:

| Field | What it counts |
|---|---|
| `checked` | the source files whose code was checked |
| `compiled` | the functions compiled to machine code |
| `reused` | the functions whose saved machine code was used again |
| `written` | the files written to the compile cache |

A reload compiles only the functions that changed. With `[opcache] incremental`, the server also
checks only the files that changed. Its default is `true` in development and `false` in
production. After an edit inside one function, `checked`, `compiled` and `written` are each `1`,
at any program size. After a change to a comment, `compiled` is `1` too: only the function that
contains the comment is compiled again. A `[[schedule]]` entry
with `on = "reload"` runs after a reload, and its arguments include `programs` and `failed`.

<!-- src: `rule:config/a-reload-command-checks-now-and-waits` -->

# Stopping and reloading: the drain

A stop makes the server drain. A stop is `Ctrl-C`, `nvs service stop` or a stop from the service
manager. The server accepts no new connection, finishes the work it has, and then exits:

- A request that is running may take up to `drain_timeout` to finish. Its connection closes when the
  request ends.
- A connection with no work closes at once. Examples are an open connection between two requests, a
  WebSocket whose program waits for a message, and an event stream with nothing to write.
- A WebSocket or an event stream whose program keeps writing is closed a short time after the stop.

A WebSocket is closed with the code `1001` (`going away`), so its client can connect again.

`drain_timeout` is the time that a running request has to finish after a stop. A request that needs
longer is stopped. You cannot set it to `false` or `0`. The default is 30 seconds:

```toml
[server]
drain_timeout = "30s"                 # default
```

`[server] health_path` sets a URL path that a load balancer can request to test the server. While the
server drains, that path returns the status `503`. A program reads the same state with
`Core\Server::isDraining()`. Under `nvs run` there is no server, so it returns `false`. A long request
can test it between two steps and end early:

```nvs skip
<?nvs
array<string> $orders = ['A-1001', 'A-1002', 'A-1003'];
foreach ($orders as string $order) {
    // `true` after the server was told to stop. The loop ends, and the answer is still sent.
    if (Core\Server::isDraining()) {
        break;
    }
    echo 'invoice sent for ', $order, "\n";
}
```

**A reload drains the connections that are open.** When the server applies a saved configuration
file, it closes each connection that was opened before the reload, the same way a stop does. A
request that is running finishes with the configuration it started with, and then its connection
closes. The server still accepts new connections, and they use the new configuration. The
`health_path` still returns `200`, and `Core\Server::isDraining()` still returns `false`.

<!-- src: `rule:concurrency/a-drain-closes-a-connection-cleanly`, `rule:config/the-config-is-an-immutable-snapshot`, `rule:http-server/health-path-is-off-and-checks-nothing` -->

# When the client goes away

A client can close its connection before the answer is sent. For example, the user closes the
browser tab. The request still runs to its end, and the server throws its answer away:

- A write to the answer returns at once and does not throw an error. This is true for `echo`,
  for `Core\Response` and for `Core\Response\Stream::write`. The bytes are thrown away.
- Work that the request gave to `Core\Task::runAfterResponse` still runs.
- The request keeps its place in `[server] max_in_flight` until it ends.
- When the server drains, it waits for this request as for any other, up to `drain_timeout`.

A request with a `wall_time` stops at its `wall_time`, as it does with a client. A request with no
`wall_time` stops when `disconnect_grace` has passed since the client went away. `false` and `0`
are not allowed:

```toml
[limits]
disconnect_grace = "30s"              # default
```

`cancel_on_disconnect` lists request methods. A request with a listed method stops as soon as its
client goes away. The names are compared exactly, so `GET` and `get` are two different methods:

```toml
[limits]
cancel_on_disconnect = ["GET", "HEAD"]   # default: []
```

A request that stops runs no more code of your program. No `catch` block runs. Both keys can also
be written in `[app.limits]` for one application. A request cannot change them while it runs, and
a program cannot test whether its client has gone. These keys do not apply to an event stream
(`Core\Sse`) or a WebSocket.

<!-- src: `rule:http-server/a-request-outlives-a-client-that-goes-away`, `rule:concurrency/cancellation-runs-no-user-code` -->

# nvs service

    nvs service install <name> [options] -- <nvs arguments>
    nvs service unit <name> [options] -- <nvs arguments>
    nvs service start | stop | status | run | uninstall <name>

`nvs service` installs a server as a service of the operating system. The service manager starts a
service at every boot, and starts it again after a failure. The service manager is systemd on Linux
and the Service Control Manager on Windows.

**`install`** stores one `nvs` command under a name that you choose. Everything before `--` is an
option of the installer. Everything after `--` is the command that the service runs. Run `install`
as root on Linux, and in a terminal started as administrator on Windows:

```text
$ nvs service install shop -- serve /srv/shop/public/index.nvs --config /srv/shop/nvs.toml
installed service `shop`; `nvs service start shop` starts it
```

The installer checks the command first. When a check fails, it prints an error and changes nothing:

| The check | Error |
|---|---|
| The command is `serve` or `run`. No other command keeps running. | `E0630` |
| `serve` with no file needs a configuration with a `[[server.mount]]` block. At least one file that these blocks name must exist. | `E0630` |
| Every path is a full path. This includes `--config`, `--data`, and `[log] target`, `[opcache] file_cache_dir` and `[io] temp_root` in the configuration. | `E0631` |
| The installer can create and use the data folder. This check is only for a service without `--config`, which reads the `nvs.toml` in that folder. | `E0653` |
| No ordinary account except the service's own can change the configuration files. `status` makes this check too. | `E0607` |
| On Linux, the account that `--account` names exists. | `E0654` |
| The command line has no `--password`. Other users of the machine can read a command line. | `E0633` |
| The program is the `nvs` binary. A program that `nvs build --compile` made cannot install itself. | `E0634` |

Without `--config`, the service reads the `nvs.toml` in its data folder. The data folder is
`.nvsdata` next to the `nvs` program, or the folder that `--data` names after `--`. The installer
adds `--config` and the full path of that file to the command that it stores. It creates the folder
and the file when they do not exist. A file that already exists is not changed.

The error names what failed the check:

```text
$ nvs service install shop -- serve index.nvs --config /srv/shop/nvs.toml
error[E0631]: `the entry file` is relative: `index.nvs`
  = note: a service does not start in the directory of this terminal, so a relative path names another file there and the service fails at its first start
  = help: write the path absolutely

error: aborting due to 1 error
To read what a code means and how to fix it, run `nvs agent show <code>`.
```

The options of the installer:

| Option | What it sets |
|---|---|
| `--account <account>` | The account that the service runs as. The default is `root` on Linux. On Windows it is `LocalSystem`, the local system account. |
| `--start automatic`, `delayed` or `manual` | When the service starts after a boot. The default is `automatic`. |
| `--restart on-failure` or `never` | What happens after a failure. The default is `on-failure`. |
| `--depends-on <service>` | A service that must start first, such as a database. You can repeat it. |
| `--description <text>` | The text that an administrator sees beside the name. |
| `--dry-run` | Prints every step and changes nothing. |

With `--account`, the service account can read the data folder and every configuration file. It can
write only to the `cache`, `tmp`, `lsp` and `logs` folders in the data folder, and to a log, cache or
temporary folder that the configuration names. The service cannot change its own configuration.

On Linux, the installer sets owners and modes. The data folder belongs to `root` with mode `0750`,
and its `nvs.toml` with mode `0640`. Both are in the group of the account, so the account can read
them. Each folder that the service writes to belongs to the account, with mode `0700`. The
installer creates such a folder when it does not exist. A `--config` file in another folder is not
changed, and the installer prints a warning when the account cannot read it. `uninstall` does not
delete these files and folders. It makes `root` their owner again, and only `root` can read them.

A service has no terminal. When the configuration does not set `[log] target`, a service writes its
log to `logs/nvs.log` in the data folder. When that file reaches `[log] max_size`, Novis renames it
to `nvs.log.1` and starts a new file, and it keeps `[log] keep` old files. If the data folder cannot
be used, the log goes to the standard error stream. `nvs service install --help` prints one whole
command line for each platform.

**`unit`** prints what `install` would store, and changes nothing. It makes the same checks, and it
needs no administrator. On Linux it prints a systemd unit. On Windows it prints a `New-Service`
command:

```text
$ nvs service unit shop -- serve /srv/shop/public/index.nvs --config /srv/shop/nvs.toml
[Unit]
Description=Novis service shop
After=network.target

[Service]
Type=notify
ExecStart=/usr/local/bin/nvs serve /srv/shop/public/index.nvs --config /srv/shop/nvs.toml
WatchdogSec=30
NoNewPrivileges=true
ProtectSystem=strict
ProtectHome=true
ReadWritePaths=-/usr/local/bin/.nvsdata/cache -/usr/local/bin/.nvsdata/tmp -/usr/local/bin/.nvsdata/lsp -/usr/local/bin/.nvsdata/logs
PrivateTmp=true
CapabilityBoundingSet=
RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX
SystemCallFilter=@system-service

[Install]
WantedBy=multi-user.target
```

On Linux, `install` writes this unit to `/etc/systemd/system/shop.service` and enables it. The unit
has no reload command. The server applies a saved configuration file by itself.

`ProtectSystem=strict` makes every file read-only for the service. `ReadWritePaths` lists the folders
that the service can write: the `cache`, `tmp`, `lsp` and `logs` folders in the data folder, and a
log, cache or temporary folder that the configuration names. The `-` before
each path tells systemd to skip a folder that does not exist. If the `nvs` binary, the program or one
of these folders is in `/home`, `/root` or `/run/user`, the unit has `ProtectHome=read-only`. With
`ProtectHome=true` the service could not read or write there.

The unit sets no memory limit for the service. To set one, run `systemctl edit shop` and add
`MemoryMax=` under `[Service]`. The server uses that limit after a restart.

A port below 1024 is a privileged port. A program needs a special right to listen on one. The unit
gives the service no such right, also when it runs as `root`. When `[server] listen` or the command has
a privileged port, `install` also writes a socket
unit, `/etc/systemd/system/shop.socket`. systemd listens on every TCP address of the server, and
passes those sockets to the server when it starts. The service then needs no extra permission. A
connection that arrives while the server restarts waits for it. A Unix socket is still created by the
server. `unit` prints the socket unit after the service unit:

```text
$ nvs service unit shop -- serve /srv/shop/public/index.nvs --listen 0.0.0.0:443 --config /srv/shop/nvs.toml
[Unit]
Description=Novis service shop
Requires=shop.socket
After=network.target shop.socket
...

# shop.socket
[Unit]
Description=Novis service shop sockets
PartOf=shop.service

[Socket]
ListenStream=0.0.0.0:443

[Install]
WantedBy=sockets.target
```

The socket unit lists the addresses that the server had when you installed it. If you change
`[server] listen`, run `uninstall` and then `install` again. The server stops at start when systemd passes a socket for an
address that `[server] listen` does not list.

**`start`** and **`stop`** send the request to the service manager. After a stop, the server accepts no
new connection. A request that is running may take up to `[server] drain_timeout` to finish.

**`status`** prints the state that the service manager reports. On Linux it is a word such as `active`
or `inactive`. On Windows it is a word such as `running` or `stopped`:

```text
$ nvs service status shop
active
```

While the service runs, `status` also lists each `[[server.mount]]` file that did not compile when the
server started. It does this on Linux and on Windows:

```text
$ nvs service status shop
active
Mounts that did not compile at start:
  the mount at `/blog` serves `/srv/www/Blog/public/index.nvs`, which did not compile at start, ...
```

The list comes from the last lines that the server wrote to its log. A server that has written many
lines since it started may list none.

**`run`** runs the stored command in your terminal, so you can read what the server prints when it
does not start as a service.

**`uninstall`** removes the service from the service manager. It also takes back the rights that
`install` gave to the account.

[Installing on a host](#tools-install) says where the binary, the configuration and the logs go, and
which folder permissions Novis checks.

<!-- src: `rule:packaging/a-service-is-one-stored-argv`, `rule:packaging/the-installer-is-a-sink` -->
