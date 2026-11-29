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
`[[debug.server]]` lines to copy into `nvs.toml`. A developer's entry and a project's with one `name`
are two rows: the project's keeps its name, and the developer's is shown with its source.

**A developer picks one server, or one group.** The viewer's server selector lists the local service
first, then each entry. Every view reads the selected server through the local service, under the
same API shapes.

**A group merges.** Servers that share a `group` sit behind one load balancer, so a request may reach
any of them. A list on a group reads one page from each server and merges the pages by time. The
next page continues from each server's own cursor. A server that does not answer is shown as
missing, and the rest are still shown. Arming a group arms each of its servers
(`rule:testing/a-capture-is-armed-for-a-window`).

- **Memory:** the local service holds the parsed list for its life, one TLS connection per open
  server, and one page of rows per server of a group while a list merges.

**Declined:**
- **The viewer writing new servers into `nvs.toml`.** It would change project files on its own, and a
  change to who reaches a server belongs in a reviewed commit. It shows the lines to copy instead.
- **A server list for a whole company, outside the project.** A developer's own entries cover a
  server no project lists.
- **One merged list across servers of different groups.** Their requests are not one stream, and
  each server's own page already shows it.
