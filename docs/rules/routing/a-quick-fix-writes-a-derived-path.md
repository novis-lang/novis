Nothing derives a `path` from the declaring class. The compiler checks every *internal*
reference to a route and exactly zero *external* ones, so a derivation rule would turn a class
rename into a silent move of the URL that is
in a bookmark, an email, another service's configuration and a search index. A path is a public
interface; a class name is an implementation detail.

What survives of convention routing is the typing, and a quick fix buys it without the coupling: on
the `E0747` diagnostic for a `#[Route]` whose required `path` is missing, the editor offers the
derived path as replacement text the developer accepts, edits or ignores. The derivation is the
**`routePath` template of the file's folder** (`rule:programs/autoload`), the one a line with
`routePath` gives the deepest folder above the file, so the shape of a module's URLs is written once,
in source, and two machines produce one string. A folder with no template, and a file reached by
`require`, use `/{class}/{method}/{params}`:

- `{class}` is the declaring class's **short name**, a trailing `Controller` removed, `PascalCase` to
  kebab-case (`rule:core-api/identifier-casing`);
- `{method}` is the method's name, `camelCase` to kebab-case, **omitted entirely for `index`**;
- `{params}` is one `{name}` segment per parameter carrying no `#[Query]` whose declared type is a
  capture type, in declaration order. A `Request` or a service contributes nothing.

So `UserController::show(uint $id)` offers `/user/{id}`, `UserController::index()` offers `/user`,
and `AdminUserController::listPending(Request $r)` offers `/admin-user/list-pending`. Under
`routePath: '/admin/{namespace}/{class:snake}/{params}/{method}'` on the folder of the prefix
`App\Admin`, `App\Admin\Shop\OrderItemController::show(uint $id)` offers
`/admin/shop/order_item/{id}/show`. **Nothing is pluralized**: pluralization is English-only and
irregular, and editing the inserted text is the point of inserting text rather than deriving a path.

**No warning for a path that differs from its folder's template.** A check cannot tell a route the
developer overrode from one left behind by a rename, and writing a route's own path is allowed. The
written path is the route's path, and the template only shapes the text offered for a route with none.

This is a fix, not a generator. A generator's output has to be *right*
(`rule:ide/a-code-action-writes-only-what-is-already-determined`), and a URL is not
type-determined by anything; this output is a starting point, read as a diff before it is accepted.
The fix is backed by a diagnostic the checker already emits, since `path` is a required field of
`Core\Route` (`rule:ide/a-quick-fix-is-a-diagnostics-own-suggestion`).

**The bulk form is the same fix, applied to many routes at once.** `nvs code fill-paths [<paths>...]
[--dry-run] [--json]` writes every `E0747` path suggestion under the given files or folders, or over
every file of the project when none is given, and the editor's source action *Fill every missing
route path in this file* (`source.fillRoutePaths.nvs`) writes those of the open file. Neither derives
anything: each takes the suggestions the checker already attached, so the light bulb, the action and
the command write one string for one route, and a route whose `path` is written has no suggestion and
is never touched. The command picks its files by the `E0747` count the index recorded, so a file with
no missing path is one lookup, and its edit passes `rule:ide/a-refactoring-checks-its-edit-before-it-writes`
before anything is saved. The editor's action is the light bulb's fixes taken together, as a fix-all
takes them. It is offered only to a client that asks for a source action, and a filled path that adds
an error, such as `E0748` for two routes that derive one path, shows in the open file at once. No save
runs it.

**Built:** no path is derived, and `E0747` reports a `#[Route]` with no `path`
(`crates/nvs-types/src/routes.rs`, `crates/nvs-types/tests/routes.rs`). Its suggestion writes `path:
"…"` before the payload's first field, or as the whole payload where there is none (`derived_path` in
`crates/nvs-types/src/routes.rs`), which expands the file's template through
`nvs_hir::route_path::Template::expand`. `FileFeatures::route_path` gives a file its folder's
template. `tests/lsp/actions/a-route-with-no-path-is-offered-the-derived-one.lspt` freezes the default
edit, `a-route-with-no-path-is-offered-its-folders-path.lspt` a folder's template, and the tests of
`routePath` at the end of `crates/nvs-types/tests/routes.rs` the deepest folder's choice and the
errors. The fix is not safe, since the URL it writes is a starting point. The bulk form is
`nvs_lsp::fill_paths`: `filled` for the command (`nvs code fill-paths` in
`crates/nvs-cli/src/code.rs`) and `at` for the source action. The four `fill_paths_*` tests in
`crates/nvs-cli/tests/code.rs` pin the command, and
`tests/lsp/actions/the-source-action-fills-every-missing-route-path.lspt` the action.

**Declined:**
- **Convention routing**, a `path` the compiler derives from the class and method. It makes a
  route free to declare, and is pleasant where the URLs are nobody's API, but it welds a public interface
  to an implementation detail. A quick fix writes the derived path once instead, and that path is real
  text: searchable, and stable under every later rename.
- **A warning for a path that differs from its folder's template.** It cannot tell an override from a
  stale path, and an override is allowed.
