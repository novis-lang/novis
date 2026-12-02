---
looper: 1
title: "an autoload line adds the features it names, and a module uses another's code without its routes"
summary: "Reached when autoload is written autoload('path', {prefix: 'App', code: true, ...}), each of code, routes, commands, tests, discoverable and links adds one thing to the folders the line reaches, the lines that reach a folder add up, a class gets route, command and test rows and a place in implementing<T>() only from the features of its folder, a link to a route served elsewhere goes to that mount, the old syntax no longer parses, every file of the tree is rewritten, and the editor shows what every feature does and what every folder ends up with."
context: [crates/nvs-hir/src/autoload.rs, docs/rules/programs/autoload.md]
stages:
  - id: 1
    title: "the rules say what each autoload feature adds"
    status: done
    context: [docs/rules/routing/a-link-reaches-another-module.md, docs/rules/routing/routes-are-compiled-not-registered.md, docs/rules/programs/implementing.md, docs/rules/testing/test-attribute.md, docs/rules/packaging/a-fetched-package-is-an-autoload-line.md, docs/rules/packaging/autoload-probes-fold-into-the-cache-key.md, docs/rules/ide/the-request-set-is-closed.md, docs/ground-rules.md, docs/agent/doc-style.md]
  - id: 2
    title: "the call form parses, and the map adds up the features of every line per folder"
    status: done
    context: [crates/nvs-syntax/src/parser/decl.rs, crates/nvs-syntax/src/ast.rs, crates/nvs-hir/src/requires.rs, crates/nvs-diagnostics/src/code/names.rs]
  - id: 3
    title: "a class gets rows and a place in implementing only from the features of its folder"
    status: done
    context: [crates/nvs-types/src/check.rs, crates/nvs-types/src/routes.rs, crates/nvs-types/src/commands.rs, crates/nvs-types/src/testing.rs, crates/nvs-types/src/test_inherit.rs, crates/nvs-types/src/test_code.rs, crates/nvs-hir/src/requires.rs, crates/nvs-cli/src/bundle.rs, crates/nvs-cli/src/package/fetch.rs]
  - id: 4
    title: "a link reaches a route through the links feature, here or on another mount"
    status: done
    context: [crates/nvs-hir/src/link_targets.rs, crates/nvs-types/src/links.rs, crates/nvs-cli/src/serve.rs, crates/nvs-config/src/mount.rs, crates/nvs-cli/tests/links_between_modules.rs]
  - id: 5
    title: "every file of the tree is rewritten, and the old syntax is gone"
    status: done
    context: [editors/vscode/syntaxes/nvs.tmLanguage.json, crates/nvs-fmt/src/chain.rs, crates/nvs-lsp/src/completion.rs, docs/agent/prose.md]
  - id: 6
    title: "the editor says what every feature does"
    status: done
    context: [crates/nvs-lsp/src/hover.rs, crates/nvs-lsp/src/completion.rs, crates/nvs-lsp/src/arguments.rs, crates/nvs-lsp/src/attribute_decls.rs, crates/nvs-types/src/derive.rs, crates/nvs-lsp/src/actions.rs, crates/nvs-diagnostics/src/diagnostic.rs]
  - id: 7
    title: "the editor shows what each folder ends up with, and which programs serve a route"
    status: done
    context: [crates/nvs-lsp/src/hints.rs, crates/nvs-lsp/src/server.rs, crates/nvs-lsp/src/index.rs, crates/nvs-lsp/src/disk_index.rs, docs/rules/ide/the-request-set-is-closed.md]
  - id: 8
    title: "the feature proofs, the help and the website"
    status: open
    context: [docs/agent/testing.md, docs/agent/prose.md, docs/examples/lang/programs/autoload-find-a-class-by-its-namespace/, docs/examples/tools/server/links-between-modules/, website/src/content/docs/guides/how-to-use/modules.mdx, website/src/data/changes.json]
  - id: 9
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: rules
    stage: 1
    name: "every rule fragment and ground-rules line is well formed after the autoload rules are rewritten"
    run: [bun, nv, rules, --check]
    timeout: 600
  - id: map
    stage: 2
    name: "the call form parses, features add up per folder, and each wrong line is a compile error naming every line involved"
    run: [cargo, test, --lib, autoload_features]
    tests: [a_line_with_no_feature_does_not_compile, a_false_feature_does_not_compile, an_unknown_feature_does_not_compile, a_feature_value_not_written_directly_does_not_compile, a_feature_that_needs_code_is_checked_on_the_added_features, two_lines_that_reach_one_folder_add_their_features, one_prefix_on_two_folders_does_not_compile, a_path_without_a_star_needs_a_prefix, a_star_in_the_path_names_each_folder, a_list_of_paths_probes_in_order, the_autoload_map_prints_each_folders_features]
    timeout: 1800
  - id: rows
    stage: 3
    name: "a route, command, test or listed class exists only where its folder has that feature, and a code-only folder is never listed"
    run: [bun, nv, suite, tests/conformance/, --case, tests/conformance/lang/a-route-in-a-folder-without-routes-is-not-served.nvst, --case, tests/conformance/lang/a-command-in-a-folder-without-commands-is-not-a-command.nvst, --case, tests/conformance/lang/a-test-in-a-folder-without-tests-does-not-run.nvst, --case, tests/conformance/lang/a-class-in-a-folder-without-discoverable-is-not-listed.nvst, --case, tests/conformance/lang/a-class-of-a-code-only-folder-runs-where-it-is-named.nvst]
    timeout: 1800
  - id: scan
    stage: 3
    name: "a scan lists only the folders with routes, commands, tests or discoverable, and a bundle carries a code-only file only when it is loaded"
    run: [cargo, test, --lib, autoload_scan]
    tests: [a_code_only_folder_is_never_listed, a_links_only_folder_is_never_listed, a_folder_with_routes_is_listed_by_a_router_call, a_fetched_package_line_adds_code_only]
    timeout: 1800
  - id: links
    stage: 4
    name: "a link to a folder with links and no routes goes to the mount that serves it, and a link to an own route needs links"
    run: [cargo, test, --test, links_between_modules]
    tests: [a_link_to_a_folder_with_links_and_no_routes_goes_to_another_mount, a_link_to_an_own_route_without_links_does_not_compile, a_link_to_an_own_route_with_links_stays_in_the_program, a_folder_with_code_and_links_runs_its_code_and_links_elsewhere]
    timeout: 1800
  - id: old-syntax
    stage: 5
    name: "the old autoload syntax does not parse, and its error shows the call form"
    run: [cargo, test, --lib, old_autoload]
    tests: [the_old_autoload_syntax_does_not_parse_and_shows_the_call_form]
    timeout: 1800
  - id: editor-docs
    stage: 6
    name: "hover, completion, signature help and quick fixes explain every autoload feature"
    run: [bun, nv, suite, lsp-test, tests/lsp/, --case, tests/lsp/hover/an-autoload-feature-says-what-it-adds.lspt, --case, tests/lsp/completion/an-autoload-bag-offers-the-features-not-yet-written.lspt, --case, tests/lsp/signature/an-autoload-call-shows-every-feature.lspt, --case, tests/lsp/actions/a-feature-without-code-offers-to-add-code.lspt, --case, tests/lsp/actions/a-false-feature-offers-to-delete-it.lspt]
    timeout: 1800
  - id: editor-view
    stage: 7
    name: "each autoload line shows the added features of its folders, and a route, command or test lists every program that reaches its file"
    run: [bun, nv, suite, lsp-test, tests/lsp/, --case, tests/lsp/hints/an-autoload-line-shows-the-features-of-each-folder.lspt, --case, tests/lsp/lens/a-route-lists-every-program-that-reaches-its-file.lspt, --case, tests/lsp/lens/a-test-in-a-folder-without-tests-says-no-program-runs-it.lspt]
    timeout: 1800
  - id: index-features
    stage: 7
    name: "the index keeps each entry's folder features and they survive a restart"
    run: [cargo, test, --test, index]
    tests: [an_entrys_folder_features_survive_a_restart, an_edited_autoload_line_updates_every_lens_that_reads_it]
    timeout: 1800
  - id: proofs
    stage: 8
    name: "every feature the goal's work reaches has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, autoload-features]
    timeout: 600
  - id: close
    stage: 9
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, autoload-features]
    timeout: 900
---

# an autoload line adds the features it names, and a module uses another's code without its routes

## Why

A common way to build an application is many modules on one server. Each module has its logic and its
pages. Other modules call that logic, but only the program that serves a module should serve its pages.
Novis cannot express this today.

- An ordinary root adds everything (`rule:programs/autoload`). A class loaded from it gets its
  `#[Route]`, `#[Command]` and `#[Test]` rows, because `crates/nvs-types/src/check.rs:987` builds them
  for every class it checks, however the class was loaded. A router call also scans the root, so every
  class under it joins the route table and `implementing<T>()`. Two modules that both declare `/` then
  do not compile together.
- `autoload links` is the opposite: it reads the routes for links and compiles nothing.

The user also found the declaration hard to read. A plain line means "everything", `links` means
"only links", and a third form would have meant "everything but discovery". The user's decision is
that each feature is opted into, one key each, in an options bag like the one Core members take:

```nvs
autoload('../../*/src', {prefix: 'App', code: true, links: true});  // every module: its code, and links to its pages
autoload('../src', {prefix: 'App\{..}', routes: true, tests: true});  // this module: also its routes and its tests
```

## Standing decisions

The user decided these on 2026-12-01. They are not reopened.

**The syntax is a call with an options bag, and the path comes first.**
`autoload(<path or list of paths>, {<keys>})`. `prefix` is a key of the bag. A path without a `*`
needs a `prefix`. A path with one `*` names each folder it matches, as `discover` did, and `prefix`
goes in front of those names. The `discover` keyword, the `from` keyword and the `links` modifier are
removed. Every value is written directly: strings, a list of strings, and `true`. The bag is not an
expression and is never evaluated at run time. It stays a declaration the compiler reads, honoured
only in the `require` chain, as today (`rule:programs/autoload`). The braced `{..}` segment works
inside `prefix` as today.

**The features, and what each adds.** Nothing else is a feature.

| Key | Adds | Needs |
|---|---|---|
| `code` | Classes under the folder load by name and compile where they are used | nothing |
| `routes` | Its `#[Route]` methods are served by this program | `code` |
| `commands` | Its `#[Command]` methods are commands of this program | `code` |
| `tests` | Its `#[Test]` methods run in this program's `nvs test` | `code` |
| `discoverable` | Its classes are listed by `implementing<T>()`, `implementingWith` and `constructors` | `code` |
| `links` | `Core\Router::url` and `urlAbsolute` may name its routes | nothing |

**Lines add up, and nothing removes.** A folder has the features of every line that reaches it. Line
order never matters. A line with no feature does not compile. `false` does not compile, and the
message says to delete the key, because a line can only add. A key the table does not name does not
compile. "Needs `code`" is checked on the added features of the folder, so a line with only
`routes: true` is fine when another line adds `code`. Two lines that map one prefix to two different
folders do not compile, naming both lines (E0315's case, widened). The rule that an explicit prefix
beats a glob, and the links half's shadowing, are removed.

**A class's rows come from its folder.** A class declared in a file under a folder gets route,
command and test rows only if that folder has `routes`, `commands` or `tests`. It is listed by the
`Core\Program` functions only if the folder has `discoverable`. This holds however the class was
loaded: by a scan, by name, or as a parent class. A file reached by `require`, and the entry itself,
have every feature, because `require` names the file directly. The safe default when a site cannot
tell which folder a class came from is "no rows", never "every row".

**A scan lists only the folders with `routes`, `commands`, `tests` or `discoverable`.** A folder with
only `code` or `links` is never listed, so it adds nothing to the cache key's listed directories
(`rule:packaging/autoload-probes-fold-into-the-cache-key`). `nvs build --compile` bundles the files
the compile loaded plus the files of the listed folders (`crates/nvs-cli/src/bundle.rs:397`).

**The four lookups of every implementing class stay sound.** `revocable.rs:44`, `routes.rs:2550`,
`quals.rs:2162` and `calls.rs:1575` read the loaded classes. Nothing loads a class at run time
(`rule:programs/no-runtime-autoload`), so a class that was never loaded can never be a value, and
the loaded set is complete for them. Stage 3 pins this with a conformance case: a subclass in a
code-only folder that nothing names cannot be created. If a session finds a way to create one, that
is a bug of `no-runtime-autoload` and is fixed there, never by scanning code-only folders.

**`tests` replaces the package test rule.** `crates/nvs-types/src/test_inherit.rs:296` drops a
package's test rows by `packages.of(...)`. That filter is removed. The line `nvs package fetch` writes
into `vendor/packages.nvs` (`crates/nvs-cli/src/package/fetch.rs:589`) adds `code` only. An
application that wants a package's routes or listed classes writes a second line for that folder,
and the lines add up. A package's own tests run when the package's folder is the entry, through its
own line with `tests: true`. Stage 3 checks how a package entry declares its folder today. If it has
no line of its own, the package's entry gets one, in the package template and in the example packages.

**`links` means its routes can be linked to, and `routes` says where.** A link to a route in a folder
with `routes` stays in this program. A link to a route in a folder with `links` and no `routes` goes
to the mount that serves it, as an `autoload links` root does today
(`rule:routing/a-link-reaches-another-module`). That includes a folder with `code` and `links`: its
code runs here, and its routes are served elsewhere. Linking to your own routes also needs `links`.
That is stricter than today and is the user's call: one rule everywhere. `{links: true}` alone is
today's links root. It is kept, because it promises that no code of that module runs in this program.

**The editor explains every feature from one table.** The keys, their types, what each adds and what
each needs are one table in `crates/nvs-types`, like `#[Test]`'s roster (`testing.rs:243`) and
`ATTRIBUTE_DOCS` (`derive.rs:223`). The checker reads it to judge the bag. Hover, completion,
signature help and `nvs help` read it for their text. No second copy of the text exists. Quick fixes
are `Suggestion`s on the diagnostics (`crates/nvs-diagnostics/src/diagnostic.rs:115`), because
`actions.rs:296` takes a diagnostic's fixes from there. The safe default if a session finds the
attribute path a poor fit: the same table read through the shape-key path (`completion.rs:1783`,
`hover.rs:1057`).

**The editor shows the result, not only the parts.**
- An inlay hint after each `autoload` line lists the folders the line reaches and the added features
  of each, for example `App\Blog: code, links, routes`. It is a third hint shape, so
  `rule:ide/the-request-set-is-closed` and the module doc of `hints.rs:1` change with it.
- A lens on each `#[Route]`, `#[Command]` and `#[Test]` method lists every entry point of the
  workspace that reaches its file, with what that entry does with it: "served by
  `Shop/public/index.nvs` · code only in `Blog/public/index.nvs`". This is the user's call.
  `SymbolIndex::readers` (`index.rs:2104`) gives the entries. Each entry's folder features are new
  index data, stored per entry and kept in `disk_index.rs`.

**Old syntax.** Novis is pre-alpha, so there is no help for the old syntax beyond one parse error. The
error names the call form and shows the line rewritten. The rewrite of the tree is a script, run
once and deleted. It writes the full set that the old form meant:
- `autoload 'P' from ...` becomes every feature.
- `autoload discover` becomes every feature over the glob.
- `autoload links` becomes `{links: true}`.

Writing subagents then cut the teaching files down to the features each one uses: `docs/examples/`,
`website/snippets/`, `benches/`, `apps/`, `examples/`, `viewer/`, `packages/`, the rules' code
samples and the website pages. Test fixtures keep the full set.

**Diagnostics.** New codes are taken from `crates/nvs-diagnostics/src/code/names.rs` at the next free
number when the session writes them. The loop runs alongside other sessions, so the session runs
`git pull` and checks the number again before it commits. The new codes are: a line with no feature,
a `false` feature, an unknown key, a feature that needs `code`, a path without `*` and without
`prefix`, and a link to an own route without `links`. Every message follows AGENTS.md
§ *Text an end user reads*.

**Cost.** Nothing at run time. One table lookup per class with an attribute row, while compiling. The
map gains a small set per folder, O(prefixes) as before. Programs whose other modules are code-only
scan fewer folders, so they compile faster and their cache keys depend on fewer directories. The
editor index stores one feature set per folder per entry.

**Decided in stage 1, by the priority ordering.**
- The fifteen rules stage 1 changed are `"status": "designed"` with `"goal": "autoload-features"` in
  their record under `data/rules/`, because they state behaviour the compiler does not have yet. Stage
  9 sets each back to `shipped`. `grep -l '"goal": "autoload-features"' data/rules -r` lists them.
- A file has the features of every folder it lies in, so nested folders of two lines add up too.
- A glob is written alone, never inside a list of paths: `E_AUTOLOAD_GLOB_SHAPE`. The probe order
  between two globs would need a rule of its own (Declined in `rule:programs/autoload`).
- A key written twice in one bag does not compile, with the unknown-key error's family.
- Only a folder with `code` is probed for a name. A `{links: true}` folder is read only for a link's
  target file.
- `discover` and `links` leave the contextual keywords of
  `rule:classes/reserved-spellings-are-lower-case` once stage 5 removes the old form.

**Decided in stages 2 and 3.**
- The bag checks live in `nvs-hir` (`check_line`), because `AutoloadMap::build` needs the features.
  Stage 6's doc table in `nvs-types` keys on `nvs_hir::autoload::Feature`.
- A class's checks all run, and its route and command rows are dropped afterwards when its folder
  lacks the feature, so a mistake in a class is reported however its folder is used.
- A class whose symbol cannot be found loses its tests, the safe default.
- A package entry already declares its own folder with a line of its own
  (`packages/rest/tests/bootstrap.nvs`), and its test files are `require`d, so they have every
  feature. Stage 5 rewrites that line, and nothing more is needed for a package's own tests.

**Decided in stage 5.**
- The old form is `E_EXPECTED_TOKEN`, not a new code: one error per line, its help and a safe fix
  writing the same line as a call with the full set the old line meant. Pre-alpha needs no more, and a
  code only for a removed syntax would be a card nobody reads.
- The bag's layout is the list rule, chosen by the author's line break, never by width:
  `rule:tooling/fmt-never-reflows` forbids a width, so "on one line when it fits" was dropped. On one
  line it is spaced as an anonymous object and a shape type are, `{ prefix: 'App', code: true }`, so
  every one-line brace list of the language reads one way. The path list `[...]` keeps its author's
  breaks.
- `from` stays a keyword colour in the VS Code grammar only before a `$`, for `yield from`.

**Decided in stage 6.**
- The table is `crates/nvs-types/src/autoload_features.rs`: `FEATURE_DOCS`, one row per `Feature`
  with what it adds, and `PATH_DOC` and `PREFIX_DOC`. What a feature needs is not a column: a row's
  `needs()` reads `Feature::needs_code`, the function the bag check in `nvs-hir` reads. `nvs-hir`
  cannot depend on `nvs-types`, so this is how "the check reads the table" holds without a second
  copy of the fact.
- The editor reads the `autoload` call off the statement's text (`crates/nvs-lsp/src/autoload_bag.rs`),
  because the bag's keys are no nodes and a half-typed key makes the statement an `Error` node. The
  attribute path and the shape-key path both need nodes, so neither fits.
- The `links` row says "`Core\Router` can link to the routes", naming no method, so it stays true
  whichever of `url`, `urlAbsolute` and `urlSigned` the backlog item finds.
- A `false` key's fix deletes the key with its separating comma (`autoload::Key::removal`), so the
  line still parses after the fix.

**Decided in stage 7.**
- What a method does for a program is `Declaration::serves`, a `Features` set read off the attribute
  names the checker resolved (`Core\Route`, `Core\Command`, `Core\Test`), not off the route and test
  tables. Those tables drop a row whose folder lacks the feature, so the lens could not say "no
  program runs this test" from them. It is the command flag the stage asked for, and one byte.
- The per-entry data is `SymbolIndex::programs`: each program's folders with their features, kept and
  dropped with `reads`, and written in the index file (format 10). An entry analysed with another
  program's map is no program and has none. `SymbolIndex::programs_reaching` joins it with the
  readers through `nvs_hir::autoload::features_in`, which gives every feature to a file outside all
  folders, since a program reaches that through `require`.
- The lens lists only programs that read the file. A program with only `links` on the folder reads
  none of its files, so it is not listed and the lens has no "links only" part. A method in an
  entry that no other program reaches gets no lens, because the file is the program.
- A `codeLens` case takes `in=<path>` to ask for another file's lenses
  (`rule:ide/a-request-line-is-closed`): an autoloaded class lives in a file named after it, which
  `case.nvs` never is.
- The hint has no `InlayHintKind`, since it is neither a type nor a parameter, so
  `nvs.inlayHints.parameterNames` does not turn it off.

**What stops it.** One attempt per item, and two sessions per stage. An item that cannot land in one
attempt goes to `### Backlog` with what blocked it.

**Lanes.** Stages run in order. Stages 2 to 5 share `crates/nvs-hir/src/autoload.rs` and
`requires.rs`. Stages 6 and 7 share `crates/nvs-lsp/src/server.rs`. Stage 8 depends on all of them.
Nothing runs as a side goal.

## Stages

### 1. the rules say what each autoload feature adds

- [x] `docs/rules/programs/autoload.md:1` is rewritten whole: the call form, the six features and the
  table, the adding up, `false`, the glob in the path, `prefix`, the errors, and what it spends. The
  Declined list adds:
  - a row of keywords after `autoload`
  - named arguments
  - `false` as a no-op
  - an `all` shortcut
  - a `library` modifier
  - an explicit line that overrides a glob
  - the `discover` keyword
  - `searchable` and `listed` as names for `discoverable`

  The old Declined items about `for links` and a separate `link` declaration stay, reworded.
- [x] `docs/rules/routing/a-link-reaches-another-module.md:1` and
  `docs/rules/routing/routes-are-compiled-not-registered.md:3`: the route table holds the routes of
  folders with `routes`. A link needs `links`, and `routes` decides where it goes. The Declined item
  "compiling the linked module into the linking program" is rewritten: `code` and `links` together now
  allow it, and routes still stay out.
- [x] `docs/rules/programs/implementing.md:26`: a scan lists only folders with a listing feature, and
  only `discoverable` puts a class in the list. `docs/rules/testing/test-attribute.md:14`: the package
  paragraph is replaced by `tests`. `docs/rules/packaging/a-fetched-package-is-an-autoload-line.md:1`:
  the generated line adds `code`. `docs/rules/packaging/autoload-probes-fold-into-the-cache-key.md:1`:
  only listed folders are listed directories.
- [x] `docs/rules/ide/the-request-set-is-closed.md:9`: the hover, completion and signature help of the
  autoload bag, the third inlay hint shape, and the lens of every entry that reaches a route's file.
- [x] An `Explore` subagent lists every fragment under `docs/rules/` that shows the old syntax in a
  code sample or prose (21 fragments mention `discover` or `autoload links`, among 85 that mention
  `autoload`). Each is rewritten to the call form. The `docs/ground-rules.md` lines of every changed
  title agree. Then `bun nv rules --check`.

**Split:** the sweep of the other fragments goes to one writing subagent once the first three items
have landed. It gets the list and the new `programs/autoload.md`.

### 2. the call form parses, and the map adds up the features of every line per folder

- [x] `crates/nvs-syntax/src/parser/decl.rs:747`: `parse_autoload_decl` parses
  `autoload(<path or list>, {<key>: <literal>, ...});`. `crates/nvs-syntax/src/ast.rs:2304`:
  `AutoloadDecl` keeps the paths, the prefix and each key with its span, so every diagnostic and the
  editor point at one key. The old form still parses in this stage and maps to the full set (stage 5
  removes it). The literal-only check at `decl.rs:816` covers every value, and a value not written
  directly is E0123 widened.
- [x] `crates/nvs-hir/src/autoload.rs:117`: `Site` carries a feature set in place of `links: bool`.
  `AutoloadMap::build` (`:392`) builds one map in which each folder has the added features of every
  line that reaches it. The links half, `links_shadowed` (`:300`) and the glob shadowing in `fill`
  (`:515`) are removed. `resolve` only answers for folders with `code`. `resolve_link` (`:675`)
  answers for folders with `links`.
- [x] The diagnostics of § *Diagnostics*, each on the span of the key or line it is about, and each
  error about adding up names every line involved. `crates/nvs-diagnostics/src/code/names.rs:111`.
- [x] `render` (`autoload.rs:856`): `nvs check --autoload-map` prints each folder with its features,
  and keeps the `missing` section.
- [x] The tests of the check `map`, in a `mod autoload_features` beside the map tests at
  `crates/nvs-hir/src/requires.rs:2180`. The old helpers `links`, `discover` and `discover_under`
  (`requires.rs:2913`) give way to one helper that takes a feature set. Then
  `cargo test --lib autoload_features` once.

### 3. a class gets rows and a place in implementing only from the features of its folder

- [x] `crates/nvs-types/src/check.rs:987`: the `ClassDecl` arm runs every check as before, then
  `keep_rows_of_features` drops the command and route rows the class added when its file lacks
  `commands` or `routes`. The declaration checks still run for every class.
- [x] `crates/nvs-types/src/test_code.rs:153`: `listed_implementors` keeps only classes whose folder
  has `discoverable` (with `require`d files and the entry always kept).
- [x] `crates/nvs-hir/src/requires.rs:596`: the scan lists only folders with a listing feature
  (`enumerate_recording`, `autoload.rs:790`). `crates/nvs-cli/src/bundle.rs:397` bundles what
  § *A scan lists only* says.
- [x] `crates/nvs-types/src/test_inherit.rs:296`: the package filter is removed.
  `crates/nvs-cli/src/package/fetch.rs:589` writes `autoload('./<slug>/src', {prefix: '<prefix>', code: true});`.
  The package entry's own line is settled as § *`tests` replaces the package test rule* says.
- [x] The five conformance cases of the check `rows` at `tests/conformance/lang/<name>.nvst:1`, plus
  one that a subclass in a code-only folder nothing names cannot be created. The four tests of the
  check `scan` in a `mod autoload_scan` in `requires.rs`. Then each check once.
  - [x] The four `scan` tests, green once.
  - [x] `a-route-in-a-folder-without-routes-is-not-served.nvst`
  - [x] `a-command-in-a-folder-without-commands-is-not-a-command.nvst`
  - [x] `a-test-in-a-folder-without-tests-does-not-run.nvst`
  - [x] `a-class-in-a-folder-without-discoverable-is-not-listed.nvst`
  - [x] `a-class-of-a-code-only-folder-runs-where-it-is-named.nvst`, and the case that a subclass
    in a code-only folder nothing names cannot be created. Then the check `rows` once.

### 4. a link reaches a route through the links feature, here or on another mount

- [x] `crates/nvs-hir/src/requires.rs:644`: the link walk reads targets from folders with `links`, and
  `crates/nvs-hir/src/link_targets.rs:1` reads a class's routes when its folder has `links` and no
  `routes`, whether or not it also has `code`.
- [x] `crates/nvs-types/src/links.rs:700`: a link to a route in a folder with `routes` and `links` is a
  local link. A link to one with `links` and no `routes` is a link to another module (`foreign_route`,
  `links.rs:860`). A link to a route in a folder without `links` is the new error, with a fix that adds
  `links: true` to the line that adds `routes`.
- [x] `crates/nvs-cli/src/serve.rs:2815` and `crates/nvs-runtime/src/inproc.rs:227`: the boot table
  reads the module links the same way. A row with the target handler in its own table is the
  linking row itself.
- [x] The four tests of the check `links` in `crates/nvs-cli/tests/links_between_modules.rs:1`. Then
  `cargo test --test links_between_modules` once.

### 5. every file of the tree is rewritten, and the old syntax is gone

- [x] A Bun script under `.agent-tmp/` rewrites every old line as § *Old syntax* says, across the 262
  lines in `.nvs`, `.nvst` and `.lspt` files and the inline fixtures of 53 Rust files (the corpus
  list is in the handoff). It runs once, its diff is read, and it is deleted. `tools/nv/cmd/scaling.ts:532`
  and `tools/nv/cmd/serve-mem.ts:169` generate lines and are rewritten by hand.
- [x] `crates/nvs-syntax/src/parser/decl.rs:747`: the old form gives one error that shows the call
  form, and the test of the check `old-syntax` in `crates/nvs-syntax/src/parser/tests/decl.rs:1`.
  The `discover`, `links` and `from` words leave `completion.rs:3399`,
  `editors/vscode/syntaxes/nvs.tmLanguage.json:478` and its grammar fixture
  `editors/vscode/test/grammar/fixtures/keywords.nvs:1`.
- [x] `crates/nvs-fmt/src/chain.rs:236`: the call form gets one layout. The bag stays on one line when
  it fits, and otherwise has one key per line. `bun nv nvs-fmt` reformats the corpus.
- [x] The teaching files are cut down to the features each uses, as § *Old syntax* says.
- [x] `cargo build`, `cargo clippy --all-targets -- -D warnings`, and the test of the check
  `old-syntax` once.

**Split:** the teaching files go to writing subagents in disjoint batches: `docs/examples/`, then
`website/` with `website/snippets/`, then `benches/`, `apps/`, `examples/`, `viewer/` and `packages/`.
Each batch is held to AGENTS.md § *Text an end user reads*. The session builds once they all end.

### 6. the editor says what every feature does

- [x] The feature table of § *The editor explains every feature from one table*, in `crates/nvs-types`
  beside `ATTRIBUTE_DOCS` (`derive.rs:223`). The bag check of stage 2 reads it.
- [x] `crates/nvs-lsp/src/hover.rs:187`: hover on a key gives what it adds and what it needs. Hover on
  `prefix` and on a path keeps today's answer (`hover.rs:945`). Hover on a glob path lists the folders
  it matched.
- [x] `crates/nvs-lsp/src/completion.rs:1685`: inside the bag, the keys not yet written, each with its
  text. `crates/nvs-lsp/src/hover.rs:394`: signature help on the call lists the path, `prefix` and
  every feature.
- [x] Each new diagnostic carries its `Suggestion`. A feature without `code` gets "add `code: true`",
  `false` gets "delete the key", and a link without `links` gets "add `links: true`".
- [x] The five `.lspt` cases of the check `editor-docs`. The old cases that pin "nothing" on an
  autoload line are rewritten for the call form:
  - `tests/lsp/hover/an-autoload-declaration-has-no-hover.lspt`
  - `tests/lsp/signature/an-autoload-declaration-answers-none.lspt`
  - `tests/lsp/actions/an-autoload-declaration-is-offered-nothing.lspt`

### 7. the editor shows what each folder ends up with, and which programs serve a route

- [x] `crates/nvs-lsp/src/index.rs:718`: `SymbolIndex` keeps, per entry, the feature set of each
  folder its map reaches. `crates/nvs-lsp/src/disk_index.rs:97` stores it. A changed autoload line
  moves the read in the change graph (`crates/nvs-lsp/src/graph.rs:1`), so every lens that reads it is
  redone.
- [x] `crates/nvs-lsp/src/hints.rs:93`: the third hint shape after each autoload line. Its module doc
  (`hints.rs:1`) says there are three shapes.
- [x] `crates/nvs-lsp/src/server.rs:2905`: the lens on `#[Route]`, `#[Command]` and `#[Test]` methods,
  from `SymbolIndex::readers` (`index.rs:2104`) joined with each entry's features. `Declaration`
  (`index.rs:311`) gains the command flag it lacks.
- [x] The `.lspt` cases of the check `editor-view` and the two tests of the check `index-features` in
  `crates/nvs-lsp/tests/index.rs:1`. Then each check once.

### 8. the feature proofs, the help and the website

- [ ] `docs/examples/lang/programs/autoload-find-a-class-by-its-namespace/about.md:1` and `details.md`
  carry the feature table. The examples are:
  - one module with its own line
  - another module's code, used without its routes
  - a package whose routes the application opts into with a second line

  `docs/examples/tools/server/links-between-modules/about.md:1` says a link needs `links`.
- [ ] An attack under `tests/hostile/lang/programs/`: a module tries to get another module's routes
  served, its tests run, or its classes listed by naming one of its classes. Every attempt should fail.
- [ ] A bench under `benches/members/lang/`: building the map for many lines over many folders, with its
  growth.
- [ ] `bun nv proofs --owed --goal autoload-features` names nothing.
- [ ] Each page is reread and stamped:
  - `website/src/content/docs/guides/how-to-use/modules.mdx:1`
  - `website/src/content/docs/guides/how-to-use/project-layout.mdx:1`
  - `website/src/content/docs/syntax/programs/namespaces.mdx:1`
  - `website/src/content/docs/syntax/programs/require.mdx:1`
  - `website/src/content/docs/syntax/attributes/routes.mdx:1`
  - `website/src/content/docs/syntax/index.mdx:1`
  - `website/src/content/docs/tools/cli/index.mdx:1`
  - `website/src/content/docs/tools/editor/index.mdx:1`
  - the four example-app guides under `website/src/content/docs/guides/example-apps/`
  - `website/src/content/docs/guides/extensions/rust.mdx:1`

  Every `about.md` and `details.md` that the corpus search named is reread too.
- [ ] `website/src/data/changes.json:1`, two entries of kind `changed`:
  - `lang:programs/autoload-find-a-class-by-its-namespace`: the new syntax and the features
  - `tools:server/links-between-modules`: a link needs `links`

**Split:** the examples, the attack and the bench go to one writing subagent, and the page rereads to
another. The two sets of files are disjoint.

### 9. the goal is verified once, and every failure is fixed

- [ ] The newcomer review, [prose.md](../agent/prose.md) § *A newcomer reads it*, and
  `bun nv site --check review` green.
- [ ] Every rule whose record says `"goal": "autoload-features"` is set back to `"status": "shipped"`,
  its `goal` key removed, and `bun nv rules --render` and `bun nv rules --check` are green.
- [ ] Run the check the pack names for this stage: `looper verify` at a full gate, or a build and the tests this goal wrote, by name, at a close.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test, then run it once more, and it is green.

## Handoff

### State

Stage 7 is done, and `editor-view` and `index-features` are green.

- The nightly's two reds ran on the release commit `97d8395a9b`, and `main` has both fixes
  (`50d6fc8a09`, `7df06f482b`). Nothing more is owed for them.
- `nvs-hir`: `AutoloadMap::folders`, `AutoloadMap::reached_by(line)`, `features_in`, and
  `Features::bits`, `from_bits` and `intersection`.
- `nvs-lsp`: `SymbolIndex::programs` and `programs_reaching` (`index.rs`), `Declaration::serves`,
  the index file at format 10 (`disk_index.rs`), the third hint shape (`hints.rs`, its module doc
  says three), and `programs_lenses` (`server.rs`). § *Decided in stage 7* has the choices.
- New cases: `hints/an-autoload-line-shows-the-features-of-each-folder.lspt`, the two `lens/` cases
  of `editor-view`, and the two `index-features` tests in `crates/nvs-lsp/tests/index.rs`.
  `tests/lsp/lens` and `tests/lsp/hints` are green (35 cases).
- `rule:ide/the-request-set-is-closed` and `rule:ide/a-request-line-is-closed` say what the lens lists
  and the new `in=` argument. `cargo clippy --all-targets -- -D warnings` is green.

### Next

1. Stage 8 from its first item: the feature proofs, `nvs help` for `autoload` from `FEATURE_DOCS`,
   `PATH_DOC` and `PREFIX_DOC` (`crates/nvs-types/src/autoload_features.rs`), and the website.
2. `bun nv render && bun nv render --website` is owed: the examples changed, so the reference
   chapters, `core.json` and `llms-full.txt` are stale.
3. The `links` backlog item below is stage 8's.

Tests expected red until stage 9: any `.out`/`.err` expectation beside a reformatted program that
quotes a line or column (`bun nv nvs-fmt --bless` writes them again); the CLI and conformance cases
that print `--autoload-map` with the old columns; fixtures whose explicit prefix repeats a glob's prefix
at another folder (now E0315); an `.err` or JSON expectation of E0340 or E0342 that prints the
diagnostic's fixes. A `tests/lsp` case outside `lens/` and `hints/` whose program has `autoload`
lines may gain the new hint or lens. Website pages edited here need `bun nv site --check stale` stamps.

### Backlog` with what blocked it.

**Lanes.** Stages run in order. Stages 2 to 5 share `crates/nvs-hir/src/autoload.rs` and
`requires.rs`. Stages 6 and 7 share `crates/nvs-lsp/src/server.rs`. Stage 8 depends on all of them.
Nothing runs as a side goal.

## Stages

### 1. the rules say what each autoload feature adds

- [x] `docs/rules/programs/autoload.md:1` is rewritten whole: the call form, the six features and the
  table, the adding up, `false`, the glob in the path, `prefix`, the errors, and what it spends. The
  Declined list adds:
  - a row of keywords after `autoload`
  - named arguments
  - `false` as a no-op
  - an `all` shortcut
  - a `library` modifier
  - an explicit line that overrides a glob
  - the `discover` keyword
  - `searchable` and `listed` as names for `discoverable`

  The old Declined items about `for links` and a separate `link` declaration stay, reworded.
- [x] `docs/rules/routing/a-link-reaches-another-module.md:1` and
  `docs/rules/routing/routes-are-compiled-not-registered.md:3`: the route table holds the routes of
  folders with `routes`. A link needs `links`, and `routes` decides where it goes. The Declined item
  "compiling the linked module into the linking program" is rewritten: `code` and `links` together now
  allow it, and routes still stay out.
- [x] `docs/rules/programs/implementing.md:26`: a scan lists only folders with a listing feature, and
  only `discoverable` puts a class in the list. `docs/rules/testing/test-attribute.md:14`: the package
  paragraph is replaced by `tests`. `docs/rules/packaging/a-fetched-package-is-an-autoload-line.md:1`:
  the generated line adds `code`. `docs/rules/packaging/autoload-probes-fold-into-the-cache-key.md:1`:
  only listed folders are listed directories.
- [x] `docs/rules/ide/the-request-set-is-closed.md:9`: the hover, completion and signature help of the
  autoload bag, the third inlay hint shape, and the lens of every entry that reaches a route's file.
- [x] An `Explore` subagent lists every fragment under `docs/rules/` that shows the old syntax in a
  code sample or prose (21 fragments mention `discover` or `autoload links`, among 85 that mention
  `autoload`). Each is rewritten to the call form. The `docs/ground-rules.md` lines of every changed
  title agree. Then `bun nv rules --check`.

**Split:** the sweep of the other fragments goes to one writing subagent once the first three items
have landed. It gets the list and the new `programs/autoload.md`.

### 2. the call form parses, and the map adds up the features of every line per folder

- [x] `crates/nvs-syntax/src/parser/decl.rs:747`: `parse_autoload_decl` parses
  `autoload(<path or list>, {<key>: <literal>, ...});`. `crates/nvs-syntax/src/ast.rs:2304`:
  `AutoloadDecl` keeps the paths, the prefix and each key with its span, so every diagnostic and the
  editor point at one key. The old form still parses in this stage and maps to the full set (stage 5
  removes it). The literal-only check at `decl.rs:816` covers every value, and a value not written
  directly is E0123 widened.
- [x] `crates/nvs-hir/src/autoload.rs:117`: `Site` carries a feature set in place of `links: bool`.
  `AutoloadMap::build` (`:392`) builds one map in which each folder has the added features of every
  line that reaches it. The links half, `links_shadowed` (`:300`) and the glob shadowing in `fill`
  (`:515`) are removed. `resolve` only answers for folders with `code`. `resolve_link` (`:675`)
  answers for folders with `links`.
- [x] The diagnostics of § *Diagnostics*, each on the span of the key or line it is about, and each
  error about adding up names every line involved. `crates/nvs-diagnostics/src/code/names.rs:111`.
- [x] `render` (`autoload.rs:856`): `nvs check --autoload-map` prints each folder with its features,
  and keeps the `missing` section.
- [x] The tests of the check `map`, in a `mod autoload_features` beside the map tests at
  `crates/nvs-hir/src/requires.rs:2180`. The old helpers `links`, `discover` and `discover_under`
  (`requires.rs:2913`) give way to one helper that takes a feature set. Then
  `cargo test --lib autoload_features` once.

### 3. a class gets rows and a place in implementing only from the features of its folder

- [x] `crates/nvs-types/src/check.rs:987`: the `ClassDecl` arm runs every check as before, then
  `keep_rows_of_features` drops the command and route rows the class added when its file lacks
  `commands` or `routes`. The declaration checks still run for every class.
- [x] `crates/nvs-types/src/test_code.rs:153`: `listed_implementors` keeps only classes whose folder
  has `discoverable` (with `require`d files and the entry always kept).
- [x] `crates/nvs-hir/src/requires.rs:596`: the scan lists only folders with a listing feature
  (`enumerate_recording`, `autoload.rs:790`). `crates/nvs-cli/src/bundle.rs:397` bundles what
  § *A scan lists only* says.
- [x] `crates/nvs-types/src/test_inherit.rs:296`: the package filter is removed.
  `crates/nvs-cli/src/package/fetch.rs:589` writes `autoload('./<slug>/src', {prefix: '<prefix>', code: true});`.
  The package entry's own line is settled as § *`tests` replaces the package test rule* says.
- [x] The five conformance cases of the check `rows` at `tests/conformance/lang/<name>.nvst:1`, plus
  one that a subclass in a code-only folder nothing names cannot be created. The four tests of the
  check `scan` in a `mod autoload_scan` in `requires.rs`. Then each check once.
  - [x] The four `scan` tests, green once.
  - [x] `a-route-in-a-folder-without-routes-is-not-served.nvst`
  - [x] `a-command-in-a-folder-without-commands-is-not-a-command.nvst`
  - [x] `a-test-in-a-folder-without-tests-does-not-run.nvst`
  - [x] `a-class-in-a-folder-without-discoverable-is-not-listed.nvst`
  - [x] `a-class-of-a-code-only-folder-runs-where-it-is-named.nvst`, and the case that a subclass
    in a code-only folder nothing names cannot be created. Then the check `rows` once.

### 4. a link reaches a route through the links feature, here or on another mount

- [x] `crates/nvs-hir/src/requires.rs:644`: the link walk reads targets from folders with `links`, and
  `crates/nvs-hir/src/link_targets.rs:1` reads a class's routes when its folder has `links` and no
  `routes`, whether or not it also has `code`.
- [x] `crates/nvs-types/src/links.rs:700`: a link to a route in a folder with `routes` and `links` is a
  local link. A link to one with `links` and no `routes` is a link to another module (`foreign_route`,
  `links.rs:860`). A link to a route in a folder without `links` is the new error, with a fix that adds
  `links: true` to the line that adds `routes`.
- [x] `crates/nvs-cli/src/serve.rs:2815` and `crates/nvs-runtime/src/inproc.rs:227`: the boot table
  reads the module links the same way. A row with the target handler in its own table is the
  linking row itself.
- [x] The four tests of the check `links` in `crates/nvs-cli/tests/links_between_modules.rs:1`. Then
  `cargo test --test links_between_modules` once.

### 5. every file of the tree is rewritten, and the old syntax is gone

- [x] A Bun script under `.agent-tmp/` rewrites every old line as § *Old syntax* says, across the 262
  lines in `.nvs`, `.nvst` and `.lspt` files and the inline fixtures of 53 Rust files (the corpus
  list is in the handoff). It runs once, its diff is read, and it is deleted. `tools/nv/cmd/scaling.ts:532`
  and `tools/nv/cmd/serve-mem.ts:169` generate lines and are rewritten by hand.
- [x] `crates/nvs-syntax/src/parser/decl.rs:747`: the old form gives one error that shows the call
  form, and the test of the check `old-syntax` in `crates/nvs-syntax/src/parser/tests/decl.rs:1`.
  The `discover`, `links` and `from` words leave `completion.rs:3399`,
  `editors/vscode/syntaxes/nvs.tmLanguage.json:478` and its grammar fixture
  `editors/vscode/test/grammar/fixtures/keywords.nvs:1`.
- [x] `crates/nvs-fmt/src/chain.rs:236`: the call form gets one layout. The bag stays on one line when
  it fits, and otherwise has one key per line. `bun nv nvs-fmt` reformats the corpus.
- [x] The teaching files are cut down to the features each uses, as § *Old syntax* says.
- [x] `cargo build`, `cargo clippy --all-targets -- -D warnings`, and the test of the check
  `old-syntax` once.

**Split:** the teaching files go to writing subagents in disjoint batches: `docs/examples/`, then
`website/` with `website/snippets/`, then `benches/`, `apps/`, `examples/`, `viewer/` and `packages/`.
Each batch is held to AGENTS.md § *Text an end user reads*. The session builds once they all end.

### 6. the editor says what every feature does

- [x] The feature table of § *The editor explains every feature from one table*, in `crates/nvs-types`
  beside `ATTRIBUTE_DOCS` (`derive.rs:223`). The bag check of stage 2 reads it.
- [x] `crates/nvs-lsp/src/hover.rs:187`: hover on a key gives what it adds and what it needs. Hover on
  `prefix` and on a path keeps today's answer (`hover.rs:945`). Hover on a glob path lists the folders
  it matched.
- [x] `crates/nvs-lsp/src/completion.rs:1685`: inside the bag, the keys not yet written, each with its
  text. `crates/nvs-lsp/src/hover.rs:394`: signature help on the call lists the path, `prefix` and
  every feature.
- [x] Each new diagnostic carries its `Suggestion`. A feature without `code` gets "add `code: true`",
  `false` gets "delete the key", and a link without `links` gets "add `links: true`".
- [x] The five `.lspt` cases of the check `editor-docs`. The old cases that pin "nothing" on an
  autoload line are rewritten for the call form:
  - `tests/lsp/hover/an-autoload-declaration-has-no-hover.lspt`
  - `tests/lsp/signature/an-autoload-declaration-answers-none.lspt`
  - `tests/lsp/actions/an-autoload-declaration-is-offered-nothing.lspt`

### 7. the editor shows what each folder ends up with, and which programs serve a route

- [x] `crates/nvs-lsp/src/index.rs:718`: `SymbolIndex` keeps, per entry, the feature set of each
  folder its map reaches. `crates/nvs-lsp/src/disk_index.rs:97` stores it. A changed autoload line
  moves the read in the change graph (`crates/nvs-lsp/src/graph.rs:1`), so every lens that reads it is
  redone.
- [x] `crates/nvs-lsp/src/hints.rs:93`: the third hint shape after each autoload line. Its module doc
  (`hints.rs:1`) says there are three shapes.
- [x] `crates/nvs-lsp/src/server.rs:2905`: the lens on `#[Route]`, `#[Command]` and `#[Test]` methods,
  from `SymbolIndex::readers` (`index.rs:2104`) joined with each entry's features. `Declaration`
  (`index.rs:311`) gains the command flag it lacks.
- [x] The `.lspt` cases of the check `editor-view` and the two tests of the check `index-features` in
  `crates/nvs-lsp/tests/index.rs:1`. Then each check once.

### 8. the feature proofs, the help and the website

- [ ] `docs/examples/lang/programs/autoload-find-a-class-by-its-namespace/about.md:1` and `details.md`
  carry the feature table. The examples are:
  - one module with its own line
  - another module's code, used without its routes
  - a package whose routes the application opts into with a second line

  `docs/examples/tools/server/links-between-modules/about.md:1` says a link needs `links`.
- [ ] An attack under `tests/hostile/lang/programs/`: a module tries to get another module's routes
  served, its tests run, or its classes listed by naming one of its classes. Every attempt should fail.
- [ ] A bench under `benches/members/lang/`: building the map for many lines over many folders, with its
  growth.
- [ ] `bun nv proofs --owed --goal autoload-features` names nothing.
- [ ] Each page is reread and stamped:
  - `website/src/content/docs/guides/how-to-use/modules.mdx:1`
  - `website/src/content/docs/guides/how-to-use/project-layout.mdx:1`
  - `website/src/content/docs/syntax/programs/namespaces.mdx:1`
  - `website/src/content/docs/syntax/programs/require.mdx:1`
  - `website/src/content/docs/syntax/attributes/routes.mdx:1`
  - `website/src/content/docs/syntax/index.mdx:1`
  - `website/src/content/docs/tools/cli/index.mdx:1`
  - `website/src/content/docs/tools/editor/index.mdx:1`
  - the four example-app guides under `website/src/content/docs/guides/example-apps/`
  - `website/src/content/docs/guides/extensions/rust.mdx:1`

  Every `about.md` and `details.md` that the corpus search named is reread too.
- [ ] `website/src/data/changes.json:1`, two entries of kind `changed`:
  - `lang:programs/autoload-find-a-class-by-its-namespace`: the new syntax and the features
  - `tools:server/links-between-modules`: a link needs `links`

**Split:** the examples, the attack and the bench go to one writing subagent, and the page rereads to
another. The two sets of files are disjoint.

### 9. the goal is verified once, and every failure is fixed

- [ ] The newcomer review, [prose.md](../agent/prose.md) § *A newcomer reads it*, and
  `bun nv site --check review` green.
- [ ] Every rule whose record says `"goal": "autoload-features"` is set back to `"status": "shipped"`,
  its `goal` key removed, and `bun nv rules --render` and `bun nv rules --check` are green.
- [ ] Run the check the pack names for this stage: `looper verify` at a full gate, or a build and the tests this goal wrote, by name, at a close.
- [ ] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test, then run it once more, and it is green.

## Handoff

### State

Stage 6 is done, and `editor-docs` is green.

- The nightly's two reds (`docs` links in `CHANGELOG.md`, and the aarch64 read-order test in
  `crates/nvs-stdlib/src/process.rs`) ran on the release commit `97d8395a9b`. `main` already had
  both fixes (`50d6fc8a09`, `7df06f482b`), and `bun nv links` is green here.
- `crates/nvs-types/src/autoload_features.rs` is the one table (§ *Decided in stage 6*).
- `crates/nvs-lsp/src/autoload_bag.rs` answers hover on a key and on a glob path, completion in the
  bag and signature help on the call. `hover.rs`'s `answer` and `help_at`, and `completion.rs`'s
  `Asked::AutoloadKey`, call it. `Site::matched` (`nvs-hir/src/autoload.rs`) lists a glob's folders.
- E0340 deletes the key and its comma, and E0342 inserts `, code: true` after the key. E0344's
  `links: true` fix was already there from stage 4.
- New cases: the five of `editor-docs` and `hover/an-autoload-glob-lists-the-folders-it-matches.lspt`.
  The three old "nothing" cases and four stale `links/` and `selection/` cases are in the call form.
  The whole `tests/lsp` tree is green (815 cases).
- `cargo clippy --all-targets -- -D warnings` is green.

### Next

1. Stage 7 from its first item: per-entry folder features in `SymbolIndex` (`crates/nvs-lsp/src/index.rs:718`)
   and `disk_index.rs:97`, then the third hint shape (`hints.rs:93`), then the lens
   (`server.rs:2905`) from `SymbolIndex::readers` (`index.rs:2104`).
2. `bun nv render && bun nv render --website` is owed: the examples changed, so the reference
   chapters, `core.json` and `llms-full.txt` are stale. Stage 8 or the gate runs it.
3. Stage 8's `nvs help` text for `autoload` reads `FEATURE_DOCS`, `PATH_DOC` and `PREFIX_DOC`.

Tests expected red until stage 9: any `.out`/`.err` expectation beside a reformatted program that
quotes a line or column (`bun nv nvs-fmt --bless` writes them again); the CLI and conformance cases
that print `--autoload-map` with the old columns; fixtures whose explicit prefix repeats a glob's prefix
at another folder (now E0315); an `.err` or JSON expectation of E0340 or E0342 that prints the
diagnostic's fixes. Website pages edited here need `bun nv site --check stale` stamps.

### Backlog

- **`Core\Command::run` and `nvs test` start no scan.** The feature table says `commands` and
  `tests` make a folder's methods commands and tests of the program. Today a class in such a folder
  counts only once a name loads it. That was also true before this goal. Owner: the session of
  stage 9, or a goal of its own. The safe fix adds `Core\Command::run` to the scan's members and makes
  `nvs test` scan, and it costs those programs the directory listing.
- **The module doc of `crates/nvs-hir/src/autoload.rs:1`** still describes explicit prefixes,
  `discover` globs, a links half and a `shadowed` section. Owner: stage 9, rewritten whole from what
  `AutoloadMap::build` and `render` do now.
- `docs/rules/programs/autoload.md`'s table says `links` covers `url` and `urlAbsolute`, and E0344's
  card also names `urlSigned`. Stage 8 checks which is true and fixes the other.
