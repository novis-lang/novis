`type Core\Route\Moved = {from: string};` names a path a route had before. It sits on a `#[Route]`
method, is repeatable, and is matched nominally through `rule:core-classes/derive-attribute`'s closed
list. The name sits below the alias `Core\Route`, as `Core\Router\Target` sits below the class
`Core\Router`:

```nvs
#[Core\Route\Moved(from: '/user/{id}')]
#[Route(path: '/users/{id}', method: Http\Method::Get)]
#[Access(allow: Audience::Public)]
public function show(uint $id): View { ... }
```

A URL is a public interface (`rule:routing/a-quick-fix-writes-a-derived-path`), so a route that
changes its path keeps the old one as a redirect, written in source beside the route. **One method
keeps one live path**: `rule:routing/routes-are-compiled-not-registered`'s one path per method
stands, `Core\Router::url` always writes the current path, and an old path only redirects.

**The compiler checks every old path against the route and the table**, each error naming both
sites:

- on a method with no `#[Route]`, it does not compile (`E1030`), and `from` is required (`E1031`);
- `from` is a route path by `rule:routing/path-grammar`;
- `from`'s captures are the current path's captures, by name and by form: a `{name?}` or a
  `{name...}` is written the same way in both (`E1032`). Each capture of the old path fills the
  capture of the same name;
- `from` with the shape of the current path would redirect to itself (`E1033`). The shape is
  checked before the captures, so `/users/{key}` above `/users/{id}` is `E1033`, not `E1032`;
- an old path is one **moved row per verb** of the method's routes, and joins the duplicate-route
  check (`E0748`) against every route row and every other moved row. The moved list is therefore
  disjoint from the table, and a request matches one row at most.

**Moved rows are a list of their own in the runtime table**, read only when no route matched. A
request that matches a route pays nothing, and a request that matches nothing pays one more lookup.
`Core\Router::match`, `Core\Request::route()` and `methodsFor` never see a moved row, so a
hand-written dispatcher cannot serve an old URL as a live page.

**The door answers a moved path itself, before any code runs**, as it answers a preflight
(`rule:routing/matching-is-not-dispatching`). The program wrote the attribute, so the server decides
nothing the program did not write:

- the status is `308` for every verb, which keeps the verb and the body;
- `Location` is the request's mount prefix, the current path pattern filled with the raw matched
  segments, and `?` with the raw query when there is one. Segments are copied as they arrived and
  never decoded, so `Location` is path-absolute, starts with one `/` and names no host. It cannot be
  an open redirect. A browser reads `\` as `/` and drops a tab or a line ending, so a captured raw
  segment with a `\` or a control byte, or a filled path that starts `//` or `/\`, is no match: the
  request gets the answer of a path nothing claims. A mount at the root written `/` adds nothing;
- an absent optional capture stays absent;
- the body is not read;
- the answer comes before the CSRF check, because a redirect changes nothing. The request to the new
  URL is checked for CSRF and access as any other;
- the `route` metrics label is the moved row's own pattern
  (`rule:observability/route-label-is-the-path-pattern`).

`Core\Test::request` does not pass through a door, so the in-process call gets the same answer
from its own seam: a `308` whose one header is `location`. `nvs run --request` runs one request file
with no door answers, and answers an old path as nothing claims it.

**What an old path does not carry.** A signed link to an old path does not verify after the
redirect, because the signature covers the path pattern (`rule:core-classes/router-signed-url`):
fail closed is the safe default. `nvs build --openapi` lists no old path. An old path stays until a
developer deletes its line.

**What it spends.** One moved row per `#[Core\Route\Moved]` and verb, per compiled unit, shared by
every request: a verb and three strings. Nothing per request, and one list lookup on a request the
table did not claim. The rows grow with renames, never with traffic.

**Declined:**
- **A second live path on one method.** `Core\Router::url` would need a rule to choose between two
  answers, and the old URL would stay a page that a search index keeps. A redirect moves every
  client to one URL.
- **An expiry date.** A date makes the build depend on the clock. A developer deletes the line when
  the old URL no longer matters.
- **A server-chosen status, or a `301`.** A `301` lets a client turn a `POST` into a `GET`, and a
  status the server picks is a second place that decides what a request gets. `308` keeps the verb
  and the body for every verb.
- **Verifying a signed link to an old path.** The signature covers the old pattern, and re-signing
  on redirect would make the server sign a URL the program never asked it to.
