# The ladder tree — how a program's cost grows with its input

A bench under [`benches/members/`](../members/README.md) runs one input many times, so it shows what
one operation costs and whether each operation leaves something behind for the next. It says nothing
about **input size**, and input size is where quadratic work hides. A ladder runs the same program at
growing sizes and fits how its cost grows. `bun nv scaling` runs every ladder here; the ramp, the
agreement test, the bounds and what each `expect` allows live in its module doc,
[`tools/nv/cmd/scaling.ts`](../../tools/nv/cmd/scaling.ts), and nowhere else.

## What a ladder is

One `.nvs` file under `benches/scaling/<area>/`, where `<area>` is one of the names in `AREAS` in
that module. Its shape is a bench's: a `Bench::run` that does the work, and a closing line,
`echo Bench::run(N)`, that passes the size as one integer literal. The literal is the ladder's
`start`; the tool rewrites it in a copy for every size it runs.

```nvs
<?nvs
// Sorts a list of n prices, as a shop does before it shows the cheapest products first.
// scaling: start 1000
// scaling: max 64000
// scaling: expect nlogn
...
echo Bench::run(1000), "\n";
```

| Line | Says |
|---|---|
| `// scaling: start N` | the first size, and the literal in the closing line |
| `// scaling: max N` | the largest size the ramp may reach; at least three doublings above `start` |
| `// scaling: expect <class>` | the growth the work may have: `constant`, `linear`, `nlogn` or `karatsuba`. `quadratic` is never accepted |
| `// scaling: kind <kind>` | what is measured: `run` (the default), `compile`, `lsp`, `fmt`, `serve`, `fetch`, `mutate` or `reload` |
| `// scaling: size <what>` | a `serve` ladder's size: `requests` (the default), `headers`, `header-bytes`, `body-bytes`, `query`, `form`, `connections` or `routes` |
| `// scaling: rounds N` | a `run` ladder's work is repeated: the closing line passes N beside `start`, and the difference of half and all of N rounds is judged, so the input it builds once cancels |
| `// scaling: proposal` | the ladder grows past its bound and the fix waits for a decision; it is reported, and does not fail |

Size the work so that **the size is the only thing that grows**: build the input inside `run` from
the size, do the operation once over it, and return something that depends on the result so nothing
is skipped. A `compile` ladder's `run` returns the source of a program of that size instead, and the
closing line prints it; the tool checks and runs the program it printed. A line `// scaling: file
<name>.nvs` in what it prints starts another file, written beside the program for it to `require`. The name may start with folders, as `m1/src/K1.nvs`,
so a program can `autoload` many folders. An `fmt` ladder prints a
file the same way for `nvs fmt`, and an `lsp` ladder prints a document that marks one cursor with
`<|>`, as an `.lspt` case does: the tool opens it in `nvs lsp`, edits it, and asks for completion,
hover and references at the cursor, and for the document's code lenses. A `serve` ladder is the program every request runs, with no
`Bench::run` and no closing literal: its `start` and `max` count what its `size` line names —
requests served, or the headers, header bytes, body bytes, query parameters or form fields of each request, or
open connections — and the tool serves the file with `nvs serve` and sends that load. Under `size
routes` the ladder is written as a `compile` ladder is: it prints a program that declares that many
routes, the last of them `/last`, and the tool serves the printed program and requests `/last`. A `fetch`
ladder is a `run` ladder that downloads from a server: the tool serves `<name>/server.nvs` beside it
and gives the program the server's address in the environment variable `NVS_SCALING_URL`. A `mutate`
ladder prints a program with its `#[Test]` methods, as a `compile` ladder does, and the tool runs
`nvs test --mutate` on it. A `reload` ladder prints a program of many files, as a `compile` ladder
does, with its server's `nvs.toml` as one more `// scaling: file nvs.toml`, and marks one integer
literal in one file as `/*edit*/ 0`. The tool serves the program, raises that literal and runs `nvs
reload`, then adds a comment line above it and runs `nvs reload` again. Each `program reloaded`
record's `checked`, `compiled` and `written` must be the same at every size. A ladder that needs Unix
sockets declares `// requires: unix`, and one that needs a service of `tests/db/compose.yaml`
declares `// requires: <service>`, as a bench does. A folder's
`nvs.toml` applies to every ladder in it, as in the bench tree.

## Running them

```
bun nv scaling                  every ladder, judged against what it declares
bun nv scaling arrays/sort      only the ladders whose path contains this
bun nv scaling --check          the same, with one closing line when every ladder passes
bun nv scaling --areas          fails while an area has no ladder
```
