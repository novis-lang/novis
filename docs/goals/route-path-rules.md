---
looper: 1
title: "a folder's rule writes every route path, and a moved path redirects"
summary: "Reached when an autoload line's routePath template shapes the path the E0747 fix and nvs code fill-paths write, a rename or move rewrites every path its folder's template derived and adds #[Core\\Route\\Moved] for the old one, and a request to a moved path gets a 308 to the route's current URL before any code runs."
context: [docs/rules/routing/a-quick-fix-writes-a-derived-path.md, docs/rules/programs/autoload.md, crates/nvs-types/src/routes.rs, crates/nvs-hir/src/autoload.rs]
stages:
  - id: 1
    title: "an autoload line's routePath template shapes the path the E0747 fix offers"
    status: done
    context: [crates/nvs-syntax/src/parser/decl.rs, crates/nvs-syntax/src/ast.rs, crates/nvs-hir/src/requires.rs, crates/nvs-lsp/src/autoload_bag.rs, docs/rules/core-api/identifier-casing.md]
  - id: 2
    title: "nvs code fill-paths and the editor's source action write every missing path at once"
    status: done
    context: [crates/nvs-cli/src/code.rs, crates/nvs-lsp/src/query.rs, crates/nvs-lsp/src/refactor.rs, crates/nvs-lsp/src/actions.rs, docs/rules/ide/a-refactoring-checks-its-edit-before-it-writes.md]
  - id: 3
    title: "#[Core\\Route\\Moved] compiles into moved rows, with every route-table check"
    status: done
    context: [crates/nvs-types/src/derive.rs, docs/rules/routing/route-attribute.md, docs/rules/routing/routes-are-compiled-not-registered.md, docs/rules/core-classes/derive-attribute.md]
  - id: 4
    title: "a request to a moved path gets a 308 to the current URL before any code runs"
    status: done
    context: [crates/nvs-runtime/src/routes.rs, crates/nvs-server/src/route.rs, crates/nvs-cli/src/serve.rs, crates/nvs-cli/src/runner.rs, crates/nvs-stdlib/src/router.rs, crates/nvs-cli/src/openapi.rs, docs/rules/routing/matching-is-not-dispatching.md, docs/rules/core-classes/router-signed-url.md]
  - id: 5
    title: "a rename or a move rewrites every derived path and adds #[Core\\Route\\Moved] for the old one"
    status: done
    context: [crates/nvs-lsp/src/rename.rs, crates/nvs-lsp/src/move_member.rs, crates/nvs-cli/src/code.rs, docs/rules/ide/no-refactoring-introduces-an-alias.md]
  - id: 6
    title: "the feature proofs and the website"
    status: open
  - id: 7
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: template
    stage: 1
    name: "a routePath template expands every placeholder and transform, the default template derives today's path, an empty placeholder takes its slash with it, and a template that is not whole segments is refused"
    run: [cargo, test, --lib, route_path]
    tests: [the_default_template_derives_todays_path, every_placeholder_and_transform_expands, an_empty_placeholder_takes_its_slash_with_it, params_are_appended_when_the_template_does_not_place_them, a_template_that_is_not_whole_segments_is_refused]
    timeout: 1800
  - id: offered
    stage: 1
    name: "the E0747 fix offers the path of the folder's routePath, the deepest folder's template wins, and every misplaced or conflicting routePath does not compile"
    run: [cargo, test, --test, routes]
    tests: [the_derived_path_follows_the_folders_route_path, the_deepest_folder_route_path_wins, two_route_paths_on_one_folder_do_not_compile, a_route_path_on_a_folder_without_routes_does_not_compile, a_package_line_may_not_write_a_route_path]
    timeout: 1800
  - id: fill
    stage: 2
    name: "nvs code fill-paths writes every missing path from its folder's template, leaves every written path alone, and --dry-run writes nothing"
    run: [cargo, test, --test, code]
    tests: [fill_paths_writes_every_missing_path, fill_paths_leaves_a_written_path_alone, fill_paths_dry_run_writes_nothing, fill_paths_json_lists_each_edit]
    timeout: 1800
  - id: moved-compile
    stage: 3
    name: "a moved path joins the duplicate-route check, and a moved path with other captures, equal to the route's own, or on a method with no route does not compile"
    run: [cargo, test, --test, routes]
    tests: [a_moved_path_joins_the_duplicate_check, a_moved_path_with_other_captures_does_not_compile, a_moved_path_equal_to_the_routes_own_does_not_compile, moved_without_a_route_does_not_compile, a_moved_row_has_every_verb_of_its_method]
    timeout: 1800
  - id: moved-door
    stage: 4
    name: "a moved row matches only after the table missed, and its Location is the mount prefix, the current pattern filled with the raw segments, and the raw query"
    run: [cargo, test, --lib, moved]
    tests: [a_moved_row_matches_only_after_a_miss, a_moved_location_copies_the_raw_segments_and_the_query, a_moved_location_keeps_the_mount_prefix, an_absent_optional_capture_stays_absent, a_moved_location_never_names_another_site]
    timeout: 1800
  - id: follow
    stage: 5
    name: "a class or method rename and a class move rewrite every path the old names derived, add #[Core\\Route\\Moved] for its old shape, and leave a hand-written path alone"
    run: [cargo, test, --test, refactor]
    tests: [a_class_rename_rewrites_a_derived_path_and_adds_moved, a_method_rename_rewrites_a_derived_path_and_adds_moved, a_hand_written_path_is_not_rewritten, a_method_renamed_to_index_drops_its_segment, a_class_move_takes_the_new_folders_template, a_capture_rename_adds_no_moved]
    timeout: 1800
  - id: proofs
    stage: 6
    name: "every feature this goal's work reached has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, route-path-rules]
    timeout: 1800
  - id: close
    stage: 7
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, route-path-rules]
    timeout: 900
---

# a folder's rule writes every route path, and a moved path redirects

## Why

A developer writes every `#[Core\Route(path: '/kundin/bearbeiten', ...)]` by hand. The user asked for
rules a developer writes once, so that route paths follow them without typing.

Convention routing, a `path` the compiler derives on its own, stays declined
(`rule:routing/a-quick-fix-writes-a-derived-path`'s Declined list). The compiler checks every link
inside the program and none outside it, so a derived path would move a public URL silently on a class
rename. This goal keeps that decision and removes the typing around it:

- **A folder states its rule.** An `autoload` line takes a `routePath` template. The `E0747` quick fix
  (`crates/nvs-types/src/routes.rs:2315`, `derived_path` at `routes.rs:3049`) offers the path of that
  template, where today it offers one fixed derivation.
- **Nobody fills paths one by one.** `nvs code fill-paths` and an editor source action write every
  missing `path` at once.
- **A rename keeps derived paths in step.** The refactoring engine (`crates/nvs-lsp/src/rename.rs:198`)
  rewrites a path that its folder's template derived from the old names, and leaves every other path
  alone. A hand-written path is an override, with no marker.
- **An old URL keeps working.** The same rename adds `#[Core\Route\Moved(from: '<old path>')]`, and
  the server answers a request to that old path with a `308` to the route's current URL. No code runs
  for it.

Every path is still text in the source: searchable, reviewed as a diff, and stable unless a tool
rewrote it in a visible edit.

## Standing decisions

**The user's calls (2026-12-16):** option A, a rule that writes the path as text, over convention
routing. One route may be overridden by writing its own path. A renamed derived route gets an
automatic redirect from its old URL. Every other decision below is the session's, made by the
priority ordering, and a session may change one only by recording why here.

**One method keeps one live path.** `rule:routing/routes-are-compiled-not-registered` stands: a
second live URL on a method stays declined, so `Core\Router::url` keeps one answer. An extra URL is a
`#[Core\Route\Moved]`, which redirects. Two live URLs need a second method.

**The template is a key of the autoload bag**, written `routePath: '/admin/{class}/{method}'`. It is
not a feature: the table of six features stays as it is, and `routePath` is a second value key beside
`prefix`. The parser takes a quoted string for it as it does for `prefix`
(`crates/nvs-syntax/src/parser/decl.rs:802`), and `AutoloadDecl` (`crates/nvs-syntax/src/ast.rs:2634`)
gets a `route_path: Option<Span>`. Not `nvs.toml`: the map is source, not deployment
(`rule:config/nvs-toml-is-not-a-project-manifest`). Not an editor setting: two machines would offer
two different paths. Not a class attribute: a class-level prefix is declined in
`rule:routing/route-attribute`.

**The template's grammar.** It starts with `/`. Every segment is a literal route segment or exactly one
placeholder, never a placeholder inside a literal. The placeholders:

| Placeholder | Expands to |
|---|---|
| `{class}` | the declaring class's short name, a trailing `Controller` removed |
| `{namespace}` | the class's namespace segments below the line's prefix, each its own path segment |
| `{method}` | the method's name, nothing for `index` |
| `{params}` | one `{name}` per capture parameter, in declaration order, by today's rule in `derived_path` |

Each name placeholder takes an optional transform: `{class:kebab}` (the default), `{class:snake}` and
`{class:lower}` (lowercase, no separator). `{params}` takes none. A placeholder that expands to nothing
removes the `/` before it. A template that does not place `{params}` gets the captures appended at its
end. The default, for a folder whose lines write no `routePath` and for a file reached by `require`,
is `/{class}/{method}/{params}`, which is exactly today's derivation, so the existing `.lspt` case stays
green unchanged. Literal segments are checked with the route path parser (`parse_path`,
`routes.rs:2795`). An unknown placeholder or transform, a placeholder inside a literal, a second
`{params}`, and a template not starting with `/` are each a compile error at the key, naming the
closest valid form. No pluralization and no other suffix than `Controller`: both stay declined.

**Where the expansion lives.** One module, `nvs_hir::route_path`, with the parsed template type, the
expansion and the `kebab` helper moved from `routes.rs:3088`. `nvs-types` (the quick fix) and `nvs-lsp`
(the fill command and the rename) both call it, so two tools never derive two strings.

**Which template a file has.** A template is a value, and values do not add up like features. A file
takes the template of the **deepest** folder that a line with `routePath` reaches. Two lines that reach
the same folder with two different templates are a compile error naming both lines, as
`E_DUPLICATE_AUTOLOAD_PREFIX` names two homes. The same template written twice is allowed. This is the
one place a deeper line wins over a shallower one, and it is safe because a template never changes
what the program serves: it changes only text a tool offers. `routePath` needs `routes` on the folder's
added features, checked as `needs_code` is (`crates/nvs-hir/src/autoload.rs:169`). A package's line
may not write it, as with `routes` (`crates/nvs-types/src/package.rs:168`). `AutoloadMap` gets
`route_path_at(path)` beside `features_at` (`autoload.rs:1062`), and `FileFeatures` (`autoload.rs:288`)
carries the template only for files whose folder has one. `nvs check --autoload-map` prints it.

**Cost of the template.** Nothing at run time and nothing in the compiled unit. A template never joins
the cache key, because it changes no compiled output. A changed template is a changed entry file,
which already invalidates what reads it. While compiling: one parsed template per line that writes one.

**No warning for a path that differs from its template.** It cannot tell an override from a stale
path, and an override is allowed. A rename keeps derived paths in step instead (stage 5).

**`nvs code fill-paths [<paths>...] [--dry-run] [--json]`.** It writes `path: '…'` into every
`#[Route]` that has none, under the given files or folders, and over the program's `routes` folders
when no path is given. It goes through `nvs_lsp::refactor::checked` (`crates/nvs-lsp/src/refactor.rs:166`),
like every `nvs code` command. It never touches a written path. The editor gets the same edit as a
`source` code action, "Fill every missing route path in this file". The insertion text is
`path_insertion`'s (`routes.rs:2324`).

**The rename's rule.** When a class rename, a method rename or a class move changes what the template
would derive, the engine compares each `#[Route]` path of the affected methods with the expansion under
the **old** names and the **old** folder's template. Only an exact match is rewritten, to the expansion
under the new names and the new folder's template. A path that does not match is an override and is
never touched. A parameter rename that renames a capture rewrites `{old}` to `{new}` in every path,
derived or not, because the route no longer compiles otherwise. If the engine already does that, the
item is the test alone.

**The redirect the rename adds.** When the rewritten path's shape differs from the old one (literal
segments or capture positions, not capture names), the same edit adds
`#[Core\Route\Moved(from: '<old path>')]` above the method's first `#[Route]`. The name is written
fully qualified unless the file already imports it (`rule:ide/no-refactoring-introduces-an-alias`). The
editor rename and `nvs code rename` have no option to skip it: the developer deletes the line from the
diff if the old URL was never public.

**`#[Core\Route\Moved]`.** `type Core\Route\Moved = {from: string};`, on a method, repeatable, recognized
by name through the closed list (`crates/nvs-types/src/derive.rs:134`, a row in `ATTRIBUTE_DOCS` at
`derive.rs:282`), argued in its own rule fragment. If `Core\Route\Moved` cannot sit beside the type
alias `Core\Route`, the name is `Core\Router\Moved` beside `Core\Router\Target`, and the rule records
why. The compile checks, each naming both sites where two are involved:

- on a method with no `#[Route]`, it does not compile;
- `from` parses as a route path (`parse_path`);
- `from`'s capture names are exactly the method's current capture names, and each is optional in both
  or in neither;
- `from` with the same shape as the method's current path does not compile (a redirect to itself);
- a moved row has every verb of its method's routes, and joins `check_table`'s duplicate check
  (`routes.rs:3628`, `E0748`) against every route row and every other moved row.

**Moved rows sit in their own list in the runtime table**, beside the rows of
`crates/nvs-runtime/src/routes.rs:459`. They are matched only when `match_request` (`routes.rs:1040`)
found nothing. A request that matches a route pays nothing. A request that matches nothing pays one
more lookup in a list the duplicate check keeps disjoint from the table. `Core\Router::match`,
`Core\Request::route()` and `methodsFor` never see a moved row, so a hand-written dispatcher cannot
serve an old URL as a live page.

**The door answers a moved path itself**, in one function `nvs_server::route::moved`, called from each
door right after `take`: `crates/nvs-cli/src/serve.rs:1517`, `crates/nvs-cli/src/runner.rs:5119` and
`crates/nvs-server/src/serve.rs:11267`. This is the place the server already answers a preflight and
`HEAD` above the table, and the program wrote the attribute itself, so the server decides nothing the
program did not write (`rule:routing/matching-is-not-dispatching` gets a paragraph). The answer:

- status `308` for every verb, which keeps the verb and the body;
- `Location` is the request's mount prefix, the method's current path pattern filled with the raw
  matched segments, and `?` plus the raw query when there is one. The segments are copied as they
  arrived, never decoded, so `Location` is always path-absolute and starts with one `/`. It names no
  host, so it cannot be an open redirect;
- an absent optional capture stays absent;
- the body is not read, and the door handles the unread body as it does for its other early answers;
- the answer comes before the CSRF check, because a redirect changes nothing. The new URL's request is
  checked for CSRF and access as any other;
- the `route` metrics label is the moved row's own pattern (`rule:observability/route-label-is-the-path-pattern`).

**What a moved path does not carry.** A signed link to an old path does not verify after the redirect,
because the signature covers the path pattern (`rule:core-classes/router-signed-url`). Fail closed is
the safe default, and the rule fragment says so. `nvs build --openapi` does not list moved paths
(`crates/nvs-cli/src/openapi.rs`). `Core\Router::url` always writes the current path.

**A moved path stays until a developer deletes the line.** No expiry date: a date would make the build
depend on the clock.

**What it spends.** One moved row per `#[Core\Route\Moved]`, per compiled unit, shared by every request.
Nothing per request, and one list lookup on a request the table did not claim. The rows grow with
renames, never with traffic.

**Lanes.** Stages 1 and 2 share the template module, and stage 2 needs stage 1. Stages 3 and 4 touch
the route table and the doors, disjoint from stages 1 and 2, and could run beside them as a side goal.
Stage 5 needs stages 1 and 3. Stage 6 needs all. The chain goals before this one rework `nvs-lsp`, so
this goal runs in chain order and does not run as a side goal.

**What stops it.** An item that cannot land in one attempt is written to `### Backlog` with what
blocked it, and the session goes on.

**Made while building stage 1 (2026-12-18).**

- `AutoloadDecl::route_path` is an `Option<AutoloadText>` (key, name and value spans), not a bare
  `Option<Span>`. A package's refusal and its fix need the key's span and its removal span.
- A literal segment is checked in `nvs_hir::route_path` as `parse_path` checks fixed text: not empty
  and no brace. `nvs_hir` cannot call `nvs_types`' parser, and that check is all `capture_of` asks of
  a fixed segment. An empty segment (`//` or a trailing `/`) is refused too.
- The codes are `E0345` (`E_AUTOLOAD_ROUTE_PATH_SHAPE`, with a fix that writes the closest
  template), `E0346` (`E_AUTOLOAD_ROUTE_PATH_CONFLICT`) and `E0347`
  (`E_AUTOLOAD_ROUTE_PATH_NEEDS_ROUTES`, with a fix that adds `routes: true`). A package line's
  `routePath` reuses `E0668` (`E_PACKAGE_AUTOLOAD_FEATURE`), because the rule and the fix are the
  same: delete the key.
- `{namespace}` expands below the prefix of the entry whose folder gave the template
  (`FolderTemplate::namespace_of`). A class outside that prefix gets no namespace segments.
- An entry analysed with another program's lines (the editor's lent file) takes its folder's
  template from those lines (`FileFeatures::lent_entry`), so the editor offers what the compiler
  would. Its features stay every feature, as before.
- `Template`'s `Display` writes the canonical form, so `{class:kebab}` prints as `{class}`, and two
  lines that differ only in that are one template, not a conflict.
- The editor's disk index stores each line's `routePath`. Its format is 18.

**Made while building stage 2 (2026-12-18).**

- The bulk form derives nothing. `nvs_lsp::fill_paths` takes the path suggestion of every `E0747`,
  so the light bulb, the source action and `nvs code fill-paths` write one string for one route.
- With no path given, `fill-paths` covers every file the index holds, not only `routes` folders,
  because `E0747` is reported for every `#[Route]`. It analyses only a file whose recorded `E0747`
  count is above zero, so a file with no missing path costs one lookup.
- The editor's action is its own kind, `source.fillRoutePaths.nvs`, the ninth in
  `CODE_ACTION_KINDS`, and is also answered under `source`. It is not run through
  `refactor::checked`: it is the light bulb's fixes taken together, as a fix-all is, offered only to
  a client that asks for a source action, and an error it adds shows in the open file at once.
  `nvs code` writes unseen files, so it checks.

**Made while building stage 3 (2026-12-18).**

- The name is `Core\Route\Moved`. It sits below the alias `Core\Route` with no conflict, because the
  closed list holds whole names, as `Core\Router\Target` sits below the class `Core\Router`.
- The codes are `E1030` (`E_MOVED_WITHOUT_ROUTE`, from the per-method walk beside
  `check_stray_access`), `E1031` (`E_MOVED_ROUTE_INCOMPLETE`, no `from`), `E1032`
  (`E_MOVED_ROUTE_CAPTURES`) and `E1033` (`E_MOVED_ROUTE_IS_CURRENT`). A `from` that is not a path
  reuses `E0750` (`E_ROUTE_PATH_GRAMMAR`), and a clash reuses `E0748`, now with both sites. A
  missing `from` does not reuse `E0747`: `fill-paths` takes every `E0747` suggestion.
- Captures compare by name **and form**: `{id}`, `{id?}` and `{id...}` are three forms, so a moved
  path may not turn a one-segment capture into a rest capture. The stricter reading is the simpler
  one, and a developer who needs it writes a second method.
- The shape check comes before the captures check, so `/users/{key}` above `/users/{id}` is
  `E1033`, not `E1032`.
- A moved row carries `verb`, `from`, the current `path`, `handler` and the span. It crosses as
  `nvs_runtime::routes::Moved { verb, from, to, handler }` through `Routes::with_moved`. The
  record format is 22. `keep_rows_of_features` drops moved rows with route rows
  (`RouteTable::counts`).

**Made while building stage 4 (2026-12-18).**

- `match_moved` matches by shape and converts no capture. The request to the new URL converts it,
  and a segment its type refuses is that request's answer. Precedence among old paths is the rows'
  rank, then load order. `HEAD` matches the old path of a `Get` route.
- The `Location` is written from the parsed `to` segments by `write_raw`, not through
  `link_pieces`, because `Moved` is not a `Route` and a link's pieces carry no raw text.
- `Reply::moved` carries the old pattern on the response as `MovedLabel`, and the loop's arm for
  a door-written answer reads it into the `route` label. A `Location` that is not a header value
  answers `404`; no compiled table reaches it.
- `Core\Test::request` goes through `UnderTest::answer`, not `route::take`, so the in-process
  seam gets its own answer, `nvs_runtime::inproc::Answered::Moved(location)`, which `Core\Test`
  turns into a `308` whose one header is `location`.
- `nvs_server::serve`'s `echo_under_a_named_route` (`serve.rs:11283`) is a test fixture with no
  moved rows, and `nvs run --request` (`main.rs:3329`) runs one request file with no door
  answers. Neither calls `moved`.

**Made while building stage 5 (2026-12-18).**

- The follow lives in its own module, `nvs_lsp::route_follow`, called from `rename.rs`'s `planned`
  after `types`, `namespaced` and `members`. `planned_all` and `relocated` reach it through
  `planned`, so a class move (`nvs code move`, the editor's file move) takes the new folder's
  template with no code of its own: the new file is `Freed::placed`'s, or the plan's own move.
- It reads the routes off the table of the first program in `index.readers(file)` whose table
  has a row for one of the methods, and skips the analysis where the index's `Declared::routes`
  is empty for every affected method.
- The captures a path expands with are the method's parameters its path captures, in
  declaration order. A derived path captures exactly the parameters the fix places, so this is
  exact without the checker's type question, and a path whose captures are in another order is
  an override.
- The shape compares literal segments and each capture's form (`{}`, `{?}`, `{...}`), as
  `E1033` does.
- The moved line takes the path literal's own quote, the file's line ending and the first
  `#[Route]` line's indent. It is written `Moved` only where the file has `use Core\Route\Moved;`.
- A parameter rename rewrites the capture in route paths and in `#[Core\Route\Moved]` `from`s,
  since `E1032` holds the two to the same names.
- `move_member` (a static route method moved to another class) does not follow yet: Backlog.
  `relocated` renames only a class some program's map claims, so a controller that no program
  names by its class is filed under itself and moves with no namespace edit. That is how
  `relocated` already worked, and it is not this goal's.

## Stages

### 1. an autoload line's routePath template shapes the path the E0747 fix offers

- [x] `crates/nvs-syntax/src/ast.rs:2634` and `crates/nvs-syntax/src/parser/decl.rs:802`: `routePath`
  takes a quoted string, kept as `AutoloadDecl::route_path`. A second `routePath` is a key written
  twice, as a second `prefix` is. `rule:programs/autoload`.
- [x] `crates/nvs-hir/src/route_path.rs:1`: the module of § *Where the expansion lives*: parse,
  validate, expand, with the five unit tests the check `template` names. `kebab` moves here from
  `crates/nvs-types/src/routes.rs:3088`.
- [x] `crates/nvs-hir/src/autoload.rs:745` (`add_line`), `:288` (`FileFeatures`) and `:1062`: the
  template per folder, the deepest-folder choice, the conflict error, the `routes` requirement and
  `route_path_at`. New error codes in `crates/nvs-diagnostics/src/code/names.rs`.
  `crates/nvs-types/src/package.rs:168`: a package line may not write it. `--autoload-map` prints it.
- [x] `crates/nvs-types/src/routes.rs:3049`: `derived_path` expands the file's template through
  `nvs_hir::route_path`. The five tests of the check `offered` in `crates/nvs-types/tests/routes.rs`,
  or in the suite that already tests autoload errors, with the check's names reconciled in the same
  slice. Then `cargo test --test routes` once.
- [x] `tests/lsp/actions/a-route-with-no-path-is-offered-its-folders-path.lspt:1`: a folder with
  `routePath: '/admin/{namespace}/{class:snake}/{params}/{method}'` gets that path offered. The existing
  `a-route-with-no-path-is-offered-the-derived-one.lspt` stays unchanged.
- [x] `crates/nvs-lsp/src/autoload_bag.rs:1`: completion offers `routePath` in the bag, and the
  placeholders inside its string.
- [x] `docs/rules/programs/autoload.md:15` and `docs/rules/routing/a-quick-fix-writes-a-derived-path.md:7`:
  the template, its grammar and its folder choice are written into the rules. The quick-fix rule keeps
  its Declined list and adds the warning of § *No warning for a path that differs from its template*.

### 2. nvs code fill-paths and the editor's source action write every missing path at once

- [x] `crates/nvs-lsp/src/query.rs:422`: a `fill_paths` entry beside `rename`, through
  `refactor::checked` (`crates/nvs-lsp/src/refactor.rs:166`).
- [x] `crates/nvs-cli/src/code.rs:109` and `:554`: the `FillPaths` subcommand and its dispatch arm,
  with `--dry-run` and `--json` as `rename` has them (`code.rs:2034`). Its help text follows AGENTS.md
  § *Text an end user reads*.
- [x] `crates/nvs-lsp/src/actions.rs:143`: the `source` action for the open file.
- [x] `crates/nvs-cli/tests/code.rs:891`: the four tests of the check `fill`, beside the rename cases.
  `tests/lsp/actions/the-source-action-fills-every-missing-route-path.lspt:1`. Then
  `cargo test --test code` once.
- [x] `docs/rules/routing/a-quick-fix-writes-a-derived-path.md:23`: the command and the action join the
  rule as the bulk form of the fix.

### 3. #[Core\Route\Moved] compiles into moved rows, with every route-table check

- [x] `crates/nvs-types/src/derive.rs:134` and `:282`: `Core\Route\Moved` on the closed list, with its
  sites and `repeatable`.
- [x] `crates/nvs-types/src/routes.rs:415` and `:2284` (`collect_route`): moved rows are collected per
  method with the method's verbs. The checks of § *`#[Core\Route\Moved]`*, the captures one beside
  `check_captures` (`routes.rs:2913`) and the duplicate one in `check_table` (`routes.rs:3628`).
- [x] The compiled unit carries the moved rows to the runtime table, next to where the route rows
  cross today. The session finds that site from `Route` at `routes.rs:415`.
- [x] `crates/nvs-types/tests/routes.rs:1`: the five tests of the check `moved-compile`.
  `tests/conformance/reject/a-route-table-refuses-its-seven-contradictions.nvst:1` gets the moved
  contradictions, or a sibling case does. Then `cargo test --test routes` once.
- [x] `docs/rules/routing/a-moved-route-redirects.md:1`: the new rule fragment, with what it spends and
  its Declined list: a second live path, an expiry date, a server-chosen status, verifying a signed old
  link. `docs/rules/routing/route-attribute.md:22` and `docs/rules/core-classes/derive-attribute.md`
  name it. `bun nv rules --check` green.

### 4. a request to a moved path gets a 308 to the current URL before any code runs

- [x] `crates/nvs-runtime/src/routes.rs:1040`: the moved list and `match_moved`, matched only after a
  miss, and the Location builder over `link_pieces` (`routes.rs:669`). The four unit tests of the check
  `moved-door`.
- [x] `crates/nvs-server/src/route.rs:110`: `moved`, the door's answer of § *The door answers a moved
  path itself*. `crates/nvs-cli/src/serve.rs:1517`, `crates/nvs-cli/src/runner.rs:5119` and
  `crates/nvs-server/src/serve.rs:11267` call it right after `take`.
- [x] `crates/nvs-stdlib/src/router.rs:2434` (`match_value`) and `methodsFor`: never return a moved row.
  `crates/nvs-cli/src/openapi.rs:522`: moved paths are not listed.
- [x] `tests/conformance/core/a-moved-path-redirects-to-the-current-url.nvst:1`, through
  `Core\Test::request`: a `GET` and a `POST` each get a `308` whose `Location` keeps the mount prefix,
  the captures and the query. A second case: a signed link to an old path does not verify after the
  redirect.
- [x] `docs/rules/routing/matching-is-not-dispatching.md:54` and
  `docs/rules/core-classes/router-signed-url.md`: the moved answer and the signed-link limit.
  A change to sockets or paths, so `bun nv linux-test` runs the new conformance case once.

### 5. a rename or a move rewrites every derived path and adds #[Core\Route\Moved] for the old one

- [x] `crates/nvs-lsp/src/rename.rs:631` (`planned`) and `:324` (`planned_all`): the rule of § *The
  rename's rule* for a class rename and a method rename, with the redirect of § *The redirect the
  rename adds*.
- [x] `crates/nvs-lsp/src/move_member.rs:119` and `crates/nvs-cli/src/code.rs:2209` (`move_path`): a
  class move takes the new folder's template.
- [x] `crates/nvs-lsp/tests/refactor.rs:1`: the six tests of the check `follow`. Two `.lspt` cases under
  `tests/lsp/rename/`: a class rename rewrites the derived path and adds the redirect, and a
  hand-written path is left alone. Then `cargo test --test refactor` once.
- [x] `docs/rules/ide/a-refactoring-checks-its-edit-before-it-writes.md` or the rename rule that
  `docs/rules/ide.md:1644` names: the rename follows a derived path.

### 6. the feature proofs and the website

- [x] The feature proofs for `Core\Route\Moved`, `nvs code fill-paths` and the `routePath` key:
  `about.md`, tests, three examples, a bench (a request to an unclaimed path with and without moved
  rows, counted), and an attack under `tests/hostile/`: a request tries to make a moved path redirect
  to another host with encoded slashes and an empty segment, and every `Location` stays on the same
  origin. Help text for `nvs code fill-paths`. `bun nv proofs --id '<feature>'` prints what each owes.
- [x] **Split:** an `Explore` subagent lists the website pages and `about.md` files that show writing a
  route path or the autoload bag. Writing subagents take the examples and the attack, disjoint files,
  side by side. The session builds once they end.
- [x] Each listed page reread and stamped (`bun nv site --stamp`). `website/src/data/changes.json:1`:
  `new` for `Core\Route\Moved`, `new` for `nvs code fill-paths`, `changed` for the autoload line's
  `routePath`, `changed` for rename. All of it follows AGENTS.md § *Text an end user reads*.
- [ ] `bun nv proofs --owed --goal route-path-rules` names nothing.
  - [x] `reviewed` paid: every changed text reviewed by `reader`s and stamped.
  - [ ] `perf` paid: 18 figures of the two re-rendered chapters re-recorded.

### 7. the goal is verified once, and every failure is fixed

- [ ] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stages 1 to 5 are done; stage 6 is done but for perf. Run 50017196693's nightly failure is fixed
by `4e44743ab8`, an ancestor of HEAD. Stage 6 fixed an open redirect (`ab6d8aab92`): a raw `\` or
control byte in a capture, or a path starting `//` or `/\`, is no moved match. Pinned by
`a_moved_location_never_names_another_site` (in `moved-door`) and the new attack, which exits `1`
on an unsafe `Location`. `Core\Route\Moved` is the feature
`lang:attributes/core-route-moved-an-old-path-that-redirects`. `site --check stale review changes`
are green.

May go red at the gate: a snapshot of `E0341`'s card, whose text now names `routePath`, an
`--autoload-map` or disk-index test that froze the format number 17, any hover or signature
snapshot of the autoload bag outside `tests/lsp/` that listed its keys, a frozen `nvs code --help`
or help-text snapshot that lists the verbs (now with `fill-paths`), and any frozen `initialize`
answer outside `handshake.rs` that lists the code action kinds. From stage 3: a test that froze
the record `FORMAT` 21 (now 22), a frozen list or count of the `Core` attributes (stub tree,
completion, `every_core_attribute_is_one_declaration` in `crates/nvs-types/tests/derive.rs`), and a
snapshot of an `E0748` with one label. From stage 4: an exhaustive `match` on
`nvs_runtime::inproc::Answered` outside the tree's crates, and a metrics test that expected an empty
`route` label on every door-written answer. From stage 5: a rename `.lspt` or `nvs code rename`
test whose class or method has a `#[Route]` with a derived path now also expects the path edit and
the `Moved` line. From stage 6: a test that froze the `E0747` message "gives no a `path`" (now
"needs a `path`"; none found in the tree).

### Next

Stage 6's last item: perf. Re-rendering `docs/reference/lang/10-programs.md` and
`90-attributes.md` staled the perf figure of every feature in those two chapters (18), because a
lang feature's figure is keyed on its whole chapter page. Do not run `bun nv render` again first.

- `bun nv proofs --owed --goal route-path-rules`: it should name only `perf` rows.
- Re-record them in the background, one call:
  `bun nv proofs --record-perf --only <the 18 ids from --owed>`. It builds the release binary
  first. Commit the ledger alone. The new bench's "without moved rows" figure is
  `benches/members/core/Test/request.nvs`'s.
- Then `--owed` names nothing: tick the item, set stage 6 `done`, and go on to stage 7.

### Backlog

- A command that rewrites every path derived from an old template to a new one, with a
  `#[Core\Route\Moved]` each, for a developer who changes a folder's `routePath`.
- `crates/nvs-lsp/src/move_member.rs:119` (`moved_member`): a static `#[Route]` method moved to
  another class keeps no derived path in step. `route_follow::followed` takes a `Follow` with the
  old and new class, and the move would call it with the method's file and the new class's file.
  Not built: it is a member move, not the class move stage 5 names.
- `E0401`'s help for `foreach ([...] as string $path)` says a literal array's items are `mixed`,
  then suggests `as var $path`, which compiles to `string`. The help contradicts itself. Not this
  goal's.
