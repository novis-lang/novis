Finding routes is the question the program enumeration was built for — *what exists that nothing
names* — and the route table is that enumeration filtered by `#[Route]`, reused wholesale with its
consequences (`rule:programs/implementing`):

- **A program containing no call to a member whose answer comes from the table performs no scan of
  the autoload roots**, the identical opt-in rule a discovery query has, and any one of them alone
  opts it in. Those members are `Core\Request::route()` and `Core\Router`'s `dispatch`, `match`,
  `methodsFor`, `url`, `urlAbsolute`, `urlSigned` and `signedRoute`. `route()`, `signedRoute` and
  `dispatch` read the match the door took, and that match is taken against the table, so without the
  scan a front controller reading `route()` over autoloaded routes would get `null` on every request,
  and an entry whose only call is `dispatch` would compile none of the classes it dispatches to. `Core\Request::mount()`
  reads the mount table and does not opt in. A program with no `#[Route]` anywhere pays nothing,
  including no pass. A running program with no table matches nothing and serves the request however
  it likes. The table still holds every `#[Route]` of every class the program compiles, each one
  linkable by its method, so the door's CSRF check covers every handler that can run, scan or no scan.
- **The scan makes the compiled unit depend on directory contents**, so every listed directory joins
  the revalidation set: no new dependency kind and no new directive. Zero under `validate = never`,
  which is what production runs.
- Routes in files reached by an ordinary `require` are included too; they are already in the graph.
  Rows accumulate across every file into one program-wide table, which is where a duplicate between
  two files is caught (`rule:routing/routes-are-compiled-not-registered`).

The table is a compile product carried by the unit and installed before the program runs, beside the
command table and the configuration snapshot; the match against it is taken once at the door, and
the door dispatches nothing (`rule:routing/matching-is-not-dispatching`).

**Only the routes of folders with `routes` join the table** (`rule:programs/autoload`). A folder
whose lines add `links` and no `routes` is never scanned for routes. A link to a route there reads
only the file that declares the target class, for that class's routes, and compiles nothing in it
unless the folder also has `code`. That file joins the revalidation set, so a changed or removed route
recompiles the linking program. The other module's handlers stay that module's: this program's door
never matches them, and its CSRF check never needs to cover them. A class of another module that this
program names in code needs `code` on that module's folder, the consequence
`rule:programs/no-runtime-autoload` records for a hard cross-module reference.

- **Memory:** the table costs O(routes in compiled code) in the artifact, not per request and not
  per object. A program with no `#[Route]` holds none.
