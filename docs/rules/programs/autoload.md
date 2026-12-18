`autoload` is a top-level call with a path, or a list of paths, and an options bag. The bag names a
`prefix` and the **features** the line adds to the folders it reaches:

```nvs
autoload('./', { prefix: 'Framework', code: true });           // one prefix, one folder
autoload(['../vendor/acme/lib', '../vendor/acme/compat'], {     // one prefix, several folders
    prefix: 'Acme\Legacy',
    code: true,
});
autoload('../src', { prefix: 'App\{..}', code: true, routes: true, links: true });
autoload('../../*/src', { code: true, discoverable: true });    // each folder names its own prefix
autoload('../../*/src', { prefix: 'Framework', links: true });  // the same, behind a fixed prefix
```

**The six features, and what each adds to a folder.** Nothing else is a feature.

| Key | Adds | Needs |
|---|---|---|
| `code` | Classes under the folder load by name and compile where they are used | nothing |
| `routes` | Its `#[Route]` methods are served by this program | `code` |
| `commands` | Its `#[Command]` methods are commands of this program | `code` |
| `tests` | Its `#[Test]` methods run in this program's `nvs test` | `code` |
| `discoverable` | Its classes are listed by `Core\Program::classes` | `code` |
| `links` | `Core\Router` may link to its routes. `urlSigned` links only to a route this program serves | nothing |

**A package's line adds `code` and `links` alone.** A line written in a file of a package
(`nvs_types::package`'s placement) that names `routes`, `commands`, `tests` or `discoverable` is
`E_PACKAGE_AUTOLOAD_FEATURE` at that key, and the fix deletes the key. Those four decide what the
program serves, runs and lists, so they are the program's own call: a package offers its classes, and
the program writes the line that serves them, over the package's folder. The check is one compare per
key of a package's line, while compiling.

**Lines add up, and nothing removes.** A folder has the features of every line that reaches it, and
a line reaches its folders and everything below them, so a file has the features of every folder it
lies in. Line order never matters. The map is the **union** of the lines in the bootstrap chain, so it
is order-independent by construction, and an application's request entry and its scheduled scripts
may each write the line they need while `nvs check` over the folder reads them together. One line
says `code`, another `routes`, and the folder has both. This is how a module uses another module's
classes without serving its routes: `{ code: true }` on the other module's folder adds its classes and
nothing else.

**The bag is a declaration, not an expression.** It is never evaluated at run time, and the compiler
reads it only in a file reachable through `require` from the entry point. Every value is written
directly: the path a string literal or a list of string literals, `prefix` and `routePath` string
literals, and each feature the literal `true`. A value written any other way is `E_AUTOLOAD_PATH_NOT_WRITTEN_DIRECTLY`,
reported by the parser, the only place the difference is still visible. The checks on the bag, each
a compile error at the line:

- **A line with no feature does not compile.** It would reach folders and add nothing to them.
- **`false` does not compile,** and the message says to delete the key. A line can only add, so a
  `false` would read as a removal that does not happen.
- **A key the table does not name does not compile,** and neither does a key written twice. The
  message names the closest key.
- **A feature that needs `code` is checked on the folder's added features,** never on the one line.
  A line with only `routes: true` compiles when another line adds `code` to that folder. Without one,
  the error names the folder and suggests `code: true`.
- **A path without a `*` needs a `prefix`.** Such a path names one folder, and nothing else would give
  its classes a namespace.

**A path with a `*` names each folder it matches.** The glob has exactly one `*`, occupying a whole
path segment. Every directory it matches is a folder of the line, and the matched segment is that
folder's prefix, behind `prefix` when the line writes one: `autoload('../../*/src', { prefix:
'Framework', code: true });` maps `Shop/src` to `Framework\Shop`. A matched directory whose name is not
a legal `PascalCase` namespace segment is **skipped, not diagnosed**, because a glob over a filesystem
inevitably sweeps `.git` and `vendor`. The glob itself is held stricter: one that is not a single
whole-segment `*`, one written inside a list, and one whose base directory does not exist are all
`E_AUTOLOAD_GLOB_SHAPE`, because a typo that silently reaches nothing is the worst outcome on offer.

Paths resolve **relative to the file that declares them**, never to the entry point, which is what lets
one framework directory serve many unrelated project trees. A prefix carries no trailing separator;
matching appends one. A single-quoted `'Acme\Legacy\'` could not be written anyway: its `\'` escapes the
quote and swallows the rest of the line.

Because the map is source, it travels with the code: it resolves identically under `nvs run`,
`nvs serve`, `nvs build --compile`, the wasm target and an editor's `nvs check`, none of which share a
deployment configuration, and there is no configuration file under a document root to reach.

Every prefix segment is a `PascalCase` namespace segment, or the line is `E_AUTOLOAD_PREFIX_SHAPE`: a
prefix that no name can match, such as the PSR-4 `'App\*'`, is reported where it is written. So is a
prefix whose first segment is `Core`, since no file of a program can declare a name there, and so is a
folder named `Core` that a glob with no `prefix` matches. One segment
may instead be `{` + a path of `.` and `..` steps + `}`, which is replaced while compiling by the name of
the directory those steps reach from the declaring file, as the disk spells it. `{ prefix: 'App\{..}' }`
in `Blog/public/index.nvs` is `{ prefix: 'App\Blog' }`. That name is held to the same shape, and a prefix
takes one such segment at most. This is how many modules share one entry file byte for byte while each
maps only its own folder.

The braced segment is resolved while the map is built, so the map, `Core\Program::classes` and
`--autoload-map` see only the result. It produces a namespace segment held to the same test as any
other, never a path, so it opens no traversal. Where a program writes it, the program's meaning
depends on a directory's name: renaming the directory renames the namespace, and every class under it
then fails `E_AUTOLOAD_FILE_SHAPE` (`rule:programs/one-declaration-per-autoloaded-file`). The compile
cache keys a unit on its entry's path, so identical entry files in two directories never share a unit.

**One prefix has one home.** Two lines whose prefix is the same and whose folders resolve to the same
directories in the same order are one home, and their features add up. Any other pair is
`E_DUPLICATE_AUTOLOAD_PREFIX`, naming both lines, whether each came from a path or from a glob. No
line overrides another, so the map never depends on which line a reader looks at first.

Longest matching prefix wins; within a prefix, folders are probed in the order the line lists them and
the first hit wins, which is what makes a vendor override work. Remaining segments are directories,
the last is the file name plus `.nvs`, and the on-disk entry is compared exactly
(`rule:programs/path-case`). Only a folder with `code` is probed: a name under a folder whose lines
add only `links` is never loaded, which is the promise that no code of that module runs in this
program.

**A class's rows come from its folder.** A class declared in a file under a folder gets a route,
command or test row only when that folder has `routes`, `commands` or `tests`, and a place in the
`Core\Program` lists only when it has `discoverable`. This holds however the class was loaded: by a
scan, by name, or as a parent class. A file reached by `require`, and the entry itself, have every
feature, because `require` names the file directly. A site that cannot tell which folder a class came
from gives it no rows, never every row.

**`routePath` is the template a tool writes a route's path from.** It is a second value key beside
`prefix`, not a feature, and it changes nothing the program serves:

```nvs
autoload('../src/Admin', { prefix: 'App\Admin', code: true, routes: true,
    routePath: '/admin/{namespace}/{class}/{method}/{params}' });
```

The `E0747` quick fix writes the path of a `#[Route]` that has none by expanding its file's template
(`rule:routing/a-quick-fix-writes-a-derived-path`), and so do `nvs code fill-paths` and a rename.
All of them call one expansion, `nvs_hir::route_path`, so two tools never write two strings. The
grammar: the template starts with `/`, and every segment is a literal route segment or exactly one
placeholder, never a placeholder inside a literal.

| Placeholder | Expands to |
|---|---|
| `{class}` | the declaring class's short name, a trailing `Controller` removed |
| `{namespace}` | the class's namespace segments below the prefix of the line that gave the template, each its own segment |
| `{method}` | the method's name, nothing for `index` |
| `{params}` | one `{name}` per capture parameter, in declaration order |

A name placeholder takes an optional transform: `{class:kebab}` (the default), `{class:snake}` and
`{class:lower}` (lowercase, no separator). `{params}` takes none. A placeholder that expands to nothing
removes the `/` before it, and a template that does not place `{params}` gets the captures appended.
A literal segment is not empty and has no brace, which is all the path grammar asks of fixed text. An
unknown placeholder or transform, a placeholder inside a literal, a second `{params}`, an empty segment
and a template not starting with `/` are each `E_AUTOLOAD_ROUTE_PATH_SHAPE` at the key, and its fix
writes the closest valid template. A class outside the giving line's prefix gets no namespace segments.

A folder with no template, and a file reached by `require`, use `/{class}/{method}/{params}`, the
derivation the quick fix always wrote. **A template is a value, and values do not add up as features
do**, so a file takes the template of the **deepest** folder a line with `routePath` reaches. This is
the one place a deeper line wins over a shallower one. It is safe because the template changes only
text a tool offers, never what the program serves. Two lines that reach the same folder with different
templates are `E_AUTOLOAD_ROUTE_PATH_CONFLICT`, naming both lines. The same template written twice, in
any of its spellings (`{class}` and `{class:kebab}` are one), is one template. `routePath` needs
`routes` on the folder's added features, checked as a feature that needs `code` is, and is
`E_AUTOLOAD_ROUTE_PATH_NEEDS_ROUTES` with a fix that adds `routes: true`. A package's line may not
write it, for the reason it may not write `routes`, and it is `E_PACKAGE_AUTOLOAD_FEATURE` with the
same fix: delete the key. `nvs check --autoload-map` prints each folder's template.

A template never joins the artifact cache key, because it changes no compiled output. A changed
template is a changed entry file, which already invalidates what reads it. The editor completes
`routePath` in the bag, and each placeholder and transform inside its string.

**A scan lists only the folders with `routes`, `commands`, `tests` or `discoverable`**
(`rule:programs/classes`). A folder with only `code` or `links` is never listed, so it adds no
directory to the cache key (`rule:packaging/autoload-probes-fold-into-the-cache-key`), and a program
whose other modules are code-only scans fewer folders. `nvs build --compile` bundles the files the
compile loaded and the files of the listed folders.

A root that does not exist is allowed, because a deployment leaves a module out by not shipping its
directory. `nvs check --autoload-map` prints the map: each prefix with its folders in probe order and
the added features of each, then counted `skipped` and `missing` sections, a missing folder canonical
as far as the disk allows so it prints beside the others.

A miss is not a diagnostic of its own: the name stays undeclared, and the site that named it is
`E_UNDEFINED_CLASS`. When the program declares any `autoload`, that diagnostic carries a note naming
where resolution looked: every file probed for a name under a prefix, in probe order, and the prefixes
there are for a name under none. A wrong folder then reads differently from a typo in the class name.
The note is built on a failed compile only, with one probe per folder, through the plain resolve, so
the cache key's probe trace does not move (`nvs_hir::AutoloadMap::note_searched_roots`).

A line inside an autoloaded file is `E_AUTOLOAD_IN_AUTOLOADED_FILE`, because the map would otherwise
depend on itself; operationally the map is fixed the moment it is first consulted, so the rule reaches
the whole autoloaded sub-graph.

The old keyword form, `autoload 'P' from '...'`, `autoload discover` and `autoload links`, is one parse
error. It names the call form and shows the line rewritten.

Path traversal is structurally impossible, with no sanitizer: a resolved suffix is built only from
namespace segments, which are `PascalCase` identifiers that may not begin with `_`, so `.`, `..` and a
path separator cannot occur in one.

A hard cross-module reference requires that module while compiling: `Blog\Thing extends Shop\Base` does
not build if `Shop` is not deployed, where PHP fails only if the line is reached. Modules that depend on
interfaces the framework owns, rather than on each other's concrete classes, are unaffected.

- **Memory:** the effective map is O(prefixes) per host, a few hundred bytes, and each folder adds one
  small feature set. Nothing of it is held per request. A braced segment costs one canonicalization
  while compiling, and a class with an attribute row costs one feature lookup while compiling. Nothing
  at run time. A `routePath` costs one parsed template per line that writes one, while compiling, and
  nothing in the compiled unit.

**Declined:**
- **A row of keywords after `autoload`** (`autoload routes tests '...'`). Six features in any order and
  any subset make a sentence nobody reads twice the same way. A bag says each feature by its key.
- **Named arguments** (`autoload(path: '...', prefix: 'App', code: true)`). The features are a set, not
  parameters. A call with named arguments reads as a function that runs, and the bag is never run.
- **`false` as a no-op.** It reads as a removal, and a line cannot remove what another line added.
- **An `all` shortcut.** It hides which features a folder has, and a seventh feature would join every
  line that wrote `all` without anyone choosing it.
- **A `library` modifier** for a code-only folder. `{ code: true }` already says it, with no second word
  to learn.
- **An explicit line that overrides a glob** at the same prefix. The map would depend on which line
  wins, and a module would drop features it was given silently. Two different homes for one prefix are
  an error instead.
- **The `discover` keyword.** A `*` in the path already says that each folder names its own prefix.
- **`searchable` and `listed` as names for `discoverable`.** `searchable` suggests a text search, and
  `listed` is what a scan does to every folder with a listing feature, not only this one.
- **A list of globs in one line.** The probe order between two globs that reach the same prefix would
  need a rule of its own. Write one line per glob.
- **A manifest file found by walking up from the entry file.** It lands inside or beside a document
  root, and a walk-up finds the wrong root when many project trees share one framework directory. It
  would also need a format, a discovery rule, an `extends` key and path anchors that a line in the
  framework's own bootstrap file gets for free (`rule:config/nvs-toml-is-not-a-project-manifest`).
- **An `[autoload]` table in `nvs.toml`.** The map is a property of the source tree, not of the
  deployment (`rule:config/nvs-toml-is-not-a-project-manifest`).
- **A `declare()`-style pragma.** Novis has no `declare()` grammar to extend, and a top-level statement
  shaped like `require` already fits.
- **Convention only, the entry file's directory as the global namespace root.** It cannot express
  `src/` beside `tests/` beside `vendor/`, several folders for one prefix, or a framework outside the
  project tree.
- **A generated classmap.** A build step producing a file that goes stale is strictly worse than
  resolving from the source the compiler already reads.
- **A PSR-4 wildcard, `'App\*'` over `'../../*/src'`, to share one entry file.** It maps every module
  under one prefix with every feature, so each module's `#[Route]` table and class query hold
  every other module's classes, and two modules that both declare `/` collide. It would also need roots
  that resolve by name without being enumerated, and still a way to name the current module.
- **`*` instead of `{..}` inside a prefix,** such as `{ prefix: 'Framework\*' }`. A reader coming from
  PSR-4 reads `*` as a wildcard, and that is the meaning the braced segment does not have; `'App\*'` is
  the mistake `E_AUTOLOAD_PREFIX_SHAPE` names.
- **A links feature written as a trailing clause,** such as `for links` after the paths. It would sit
  far from the line's start, after a list of paths of any length. `links: true` sits in the bag with
  every other feature.
- **A separate `link` declaration.** It would be a second keyword with the same path rules as
  `autoload`. `links` is one feature of the same line.
- **A missing root as an error.** A deployment leaves a module out by leaving its directory out.
- **Every feature on a package's line.** A package the program requires would add endpoints,
  commands and tests to it, and list its classes to `Core\Program::classes`, with no line of the program
  saying so. The program writes those features for the package's folder itself.
- **The route path template in `nvs.toml`.** The map is source, not deployment
  (`rule:config/nvs-toml-is-not-a-project-manifest`), and two deployments would offer two paths.
- **The template as an editor setting.** Two machines would offer two different paths for one route.
- **The template on a class attribute.** A class-level prefix is declined in
  `rule:routing/route-attribute`, and a template on the class is one with more steps.
- **Templates that add up across lines,** a deeper template appended to a shallower one. A value has
  no union, and a reader would have to walk every folder above a file to know its path.
- **Pluralization and suffixes other than `Controller` in `{class}`.** Pluralization is English-only and
  irregular, and the developer edits the inserted text.
