`nvs reload` makes a running server use the files on disk now. The server checks its configuration
and every program it has loaded. The command waits until every changed program is compiled.

It prints one line for each server, and the file and line of each error after `error:`. The exit
code is:

- `0` when every server replied and uses the new files.
- `1` when a file has an error, or a server did not reply or was busy.

A server lets at most 8 reloads wait at the same time. Another reload gets the reply that the server
is busy. Run the command again later.
- `2` when no server runs for this data folder, or every server is shutting down.

Only the account that runs the server, or an administrator, can run `nvs reload`. A request cannot
start a reload.

The server compiles only the functions that changed. In development (`[opcache] incremental`),
it checks only the changed files and the files that use them. The other files keep their compiled
code. A small change is a small reload, also in a large program.

Memory does not grow with the number of reloads.

**Good to know:** when a changed file has an error, the server runs neither the program nor its older
version. Requests to it fail until you fix the file.
