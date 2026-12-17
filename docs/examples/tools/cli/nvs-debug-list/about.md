`nvs debug list` prints one line for each `nvs debug` that runs for your user account. Each line has
the link to the debug viewer and the project folder. The link contains the token, so do not share
it.

The command tests each service before it prints it. A service that does not answer within 2
seconds is not listed. A stopped service is not listed either.

`--json` prints one JSON array, with `url`, `embed`, `project`, `data`, `source` and `checked` in
each object. The Novis extension for VS Code reads this list.

**Good to know:** a service in a container is not on the list by itself. Set `[debug] url` in your
project's `nvs.toml`, and the command tests that address too. It sends the token to that address
only in two cases: the address is on this computer, or it uses `https` with a valid certificate.

**The example below** shows the options of the command.
