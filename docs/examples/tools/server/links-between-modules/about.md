A link from one module to a page of another module on the same server.

A module is one program on the server, with its own entry file. A link needs `links: true` on the
`autoload` line of its route's folder, also for a route of your own program. If that folder also
has `routes: true`, your program serves the route and the link stays in it. Otherwise the link goes
to the module that serves the route. Your program cannot call the code of a folder with only
`links: true`. A link to a route that does not exist does not compile.

The server picks the mount that the link uses. It takes the first match of this list:

1. A mount from the same `[[server.mount]]` block. Every module of one `scan` is in one block.
2. A mount on the same host. The link is a path.
3. A mount on another host with an `origin`. The link starts with that origin.

**Good to know:** if two mounts match at the same step, the server uses the block with
`canonical = true`. With no such block, or with two, the server does not start.
