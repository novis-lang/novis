The project lists the servers a developer's viewer reaches under `[[debug.server]]` in its
`nvs.toml`, and a developer adds their own entries in the viewer. The viewer switches between them,
and servers of one group are armed together and their lists merge.

**Everything in the list is public, so a team commits it.** `[[debug.server]]` has `name`, `address`,
an optional `group` and an optional `fingerprint`
(`rule:testing/a-server-is-reached-by-listed-keys-only`). `[debug.remote] keys` lists each
developer's public key under a name. Git history is then the record of who could reach which server
and when. Only the local service reads `[[debug.server]]`, and a server ignores it, so one file serves
both.

**A developer's own entries live in the viewer's settings file**, beside the index, with the same
fields, shown as their own. The project's entries are shown as *from the project*, and the viewer
cannot change them. Adding a server in the viewer writes the developer's own entry and shows the
`[[debug.server]]` lines to copy into `nvs.toml`. A request names a server by its `name`, so a
developer's entry with a name the project lists is hidden by the project's: `GET /api/servers`
names it under `hidden`, and the developer renames it to reach it.

**A developer picks one server, or one group.** The viewer's rail lists *This machine* first, then
the project's entries, each group once, and the developer's own. A pick is kept for the tab, and every
view loads again from that server. A group opens its own page: the merged newest requests and its
captures. A click on one of its requests picks that request's server. Every view reads the selected server through the local service, under the
same API shapes: `remote=<name>` in a route's query sends it to that server. The key is not
`server`, because the stream's `server=` already filters the server's own log lines. The local token is
checked first, as for every route, and the server is checked before a byte of the request is sent.
A server's event stream is not passed on, and a view of a server reads its list again with
`since=`.

**A group merges.** Servers that share a `group` sit behind one load balancer, so a request may reach
any of them. A list on a group (`group=<name>`, the requests and the captures) reads one page from
each server at once and merges the pages by time, each row naming its server. No row is dropped, so
the next page continues from each server's own cursor, `before.<name>=<id>`. A server that does not
answer is shown as missing, and the rest are still shown. Arming a group arms each of its servers
(`rule:testing/a-capture-is-armed-for-a-window`).

- **Memory:** the local service holds the parsed list for its life and the developer's client
  certificate once it is first used. Each request sent holds one TLS connection and its answer
  while it is passed on, and a group's list one page of rows per server and the merged page.

**Declined:**
- **The viewer writing new servers into `nvs.toml`.** It would change project files on its own, and a
  change to who reaches a server belongs in a reviewed commit. It shows the lines to copy instead.
- **A server list for a whole company, outside the project.** A developer's own entries cover a
  server no project lists.
- **One merged list across servers of different groups.** Their requests are not one stream, and
  each server's own page already shows it.
