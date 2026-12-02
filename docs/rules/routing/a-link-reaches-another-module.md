A link names a route by its method: `Core\Router::url(Shop\View\Index::render)`. **A link needs
`links`, and `routes` decides where it goes** (`rule:programs/autoload`). `Core\Router::url` and
`urlAbsolute` may name a route only when the folder of its class has the `links` feature; a link to
a route in any other folder does not compile, and the message suggests `links: true` on that folder's
line. A link to a route whose folder also has `routes` stays in this program, through the local path
of `rule:routing/link-carries-the-mount-prefix`. A link to a route whose folder has `links` and no
`routes` goes to the mount that serves it, another program on the same server, through the steps
below. That includes a folder with `code` and `links`: its classes run here, and its routes are served
elsewhere. Linking to a program's own routes needs `links` too, so one rule says where every link may
point.

`{links: true}` alone is the folder of a module that only links: none of its code runs in this
program, and the compiler reads its files only for their routes.

**The compiler checks which method, and the server picks which mount.** The call is checked exactly
as a local link is (`rule:routing/link-target-and-params-are-checked`): the method, its `#[Route]`,
the captures and the keys. The compiler reads only the file that declares the target class, and only
its attributes and capture types. A capture whose type is a class or enum of a folder without `code` is
not value-checked, like a computed value. The site lowers to the mount-relative path and the target's
handler name, never to a finished URL, so compiling never reads `nvs.toml`. A path belongs to the
source and a mount belongs to the deployment, the same split as
`rule:routing/link-carries-the-mount-prefix`.

At boot, after every row of the mount table has compiled, each row whose unit links to another
module gets a table from handler to prefix, with an origin where the target is on another host. The
three steps and the tie are `rule:http-server/a-canonical-mount-breaks-a-tie`'s. Every request of
that row reads the table through one shared reference, so a link costs one hash lookup.
`urlAbsolute` uses the same order and always writes an origin: the target row's on another host,
and the linking row's own otherwise.

**A missing or broken target is a compile error in the linking program.** That is the dead link,
found before it ships. The target file joins the linking unit's revalidation set, so a changed or
removed route recompiles the linker on its next validation, and a deploy recompiles it under
`validate = never`. A module that only some deployments ship is not linked to from code every
deployment compiles. **A target row that did not compile does not stop the server:** the link is
logged at boot and throws when it runs, naming the handler and the mount, until a pass compiles the
target (`rule:http-server/a-mount-table-expands-at-boot`).

A name under a folder with `links` and no `code` may be written in two places: the route argument of
`url` and `urlAbsolute`, and a `use` import of a class the program links to, so a namespaced file
links by the short name. An import calls nothing. Anywhere else the name is `E0897`. A name under a
folder with `code` is an ordinary name everywhere. `urlSigned` and `signedRoute` never take a route
served on another mount (`rule:core-classes/router-signed-url`).

**What it spends:** O(rows × handlers linked to another mount) per expansion of the mount table,
shared by every request of a row. Nothing is held per request. Whether a folder has `links` and
`routes` is read once per link site while compiling.

**Declined:**
- **A link that lowers to a finished URL.** The compiler would read the deployment's mount table,
  and one compiled unit could no longer serve under two mounts.
- **Serving the routes of a linked module whose code this program runs.** `code` and `links` together
  compile the module's classes into this program, and its routes still stay out of the route table
  unless the folder also has `routes`. Serving them here would make one program answer another's
  URLs, and the link could no longer tell which mount owns a route.
- **Linking to the program's own routes without `links`.** Two rules for where a link may point, one
  for here and one for elsewhere, would make the same `url` call compile or fail depending on which
  program serves the route.
