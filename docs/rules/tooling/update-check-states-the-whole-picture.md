`nvs update-check` reads the latest released version and compares it with the local one. It runs only
when the user runs it, interactively or from their own cron: no other command and no serving process
starts it, and nothing runs it in the background. The one request it makes is the release read, and
nothing about the machine or its use goes with it.

`--json` emits one JSON document with stable, schema-versioned field names for the user's own automation.
The default human output **streams** as it works, one line per step, so the user sees exactly where it is
when something is slow, and follows the terminal's conventions. The exit status is 0 whether or not an
update exists and whether or not the release could be read; automation reads the JSON.

**The human output** is these lines, in this order, each written and flushed as it happens:
`this version: <v>`, `reading the latest release from <url>`, then either `latest version: <v>` and one
of `an update is available: <local> to <latest>` or `you have the latest version`, or `could not read
the latest release: <why>`. The latest version is the Releases API document's `tag_name` with a leading
`v` removed. A tag that is not 1 to 64 ASCII letters, digits, `.`, `-` and `+` fails the read, and
the line's reason says the reply's `tag_name` is not a version, so a reply never writes another byte
to the terminal. Versions compare number by number, and a release follows its own pre-release.

**`--json`** prints `{"schema":2,"local":…,"latest":…,"update_available":…,"error":…}` in that key
order. `latest` and `update_available` are `null` when the request failed, and `error` is `null` when
it did not. The request is one `GET` with a ten-second bound over the transport `Core\Http\Client`
uses, and its reply is capped at 1 MiB. The endpoint is the tool's configuration
(`rule:config/the-update-endpoint-is-configuration`).

**It deletes the usage folder of version 0.0.6.** That version counted command use in
`<data folder>/telemetry`, and no later version reads it. Each run deletes that folder when it is a
folder, before the first step, and prints `deleted the usage folder of version 0.0.6: <path>` when
the output is not `--json`. A symlink or a file with that name is left alone. A request path never
deletes files, so the command a user runs is where it happens, at the cost of one `lstat` per run.
Somebody who never runs the command deletes the folder by hand, and the changelog names it.

The verb is `update-check`, not `update`, on purpose: updating a dependency is `nvs pkg update`
(`rule:packaging/package-toml-is-a-tool-input`), and a bare `nvs update` would read as either.

- **Memory:** none on the request path. One run reads one small JSON document.
