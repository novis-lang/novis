`nvs meta --json` with no argument prints the `Core` registry, a static compile-time table, exactly as
`rule:tooling/meta-json` states. With an entry path it prints the same registry plus that program's own
declarations:

```
nvs meta --json                 # the Core registry
nvs meta --json app.nvs         # the Core registry, plus that program's own declarations
```

The second form is **program-dependent** — it parses and resolves the program — which is a materially
different command wearing the same name, so it is stated here rather than discovered. A user declaration
is emitted in a shape mirroring the registry's own: name, signature, and a `doc` card with the `Core`
card's keys (`rule:tooling/doc-comment-tags-are-closed-and-checked`). `short` is the doc comment's prose,
`params` is each `@param` as `{name, desc}` in signature order, `return` is the `@return` sentence, and
`errors` is each `@throws` as `{error, desc}`, the class as written. `see` and `example` list those tags.
A `@see` file target in `see` is written relative to the program root, the entry file's folder, with `/`
separators and its anchor kept, so a consumer finds the file without knowing which source file wrote it.
Each key is left out when it is empty. A method also carries `names`, its parameters without their `$`, as
a registry member does, and the registry member's typed keys: `params`, each parameter as `{name, type,
default, variadic}` with its `name` without the `$`, and `returns`. A property carries `type`, its
declared type without `readonly` or `lateinit`, so `public readonly ?int $count` has `"type": "?int"`.
Each type and default is the source text, the spelling a user constant's `type` and `value` have, and a
key the declaration does not write is left out: a constructor has no `returns`. A consumer that generates
types reads these keys and never parses `signature`. A promoted constructor parameter is listed as a `property` member, and its card's
`short` is the constructor's `@param` for it. A property's signature writes its `readonly` and
`lateinit` modifiers before the type, in source order, as `lateinit ?Customer $buyer`; `nvs code` writes
a property's signature with the same function. The `Core` half of that shape is the registry's and is
unchanged by this; the user half is this rule's.

A user class also names its lineage: `extends` is its parent class and `implements` the interfaces it
lists, in the order written, and an interface's `extends` is the list of interfaces it extends. Every one
of them is **fully qualified**, resolved through the declaring file's namespace and `use` imports the way
the compiler resolves it, and each key is omitted when the declaration has none. Only what the declaration
itself writes is listed; an interface reached through the parent is on the parent's entry. The resolution
is `nvs_hir::resolve_ref`, the function the compiler uses, so a consumer reads a class's lineage without
resolving a name itself, and a consumer that wants every ancestor walks the edges. A static method's
`static` is the member's `kind`, never part of its `signature`, which is the member's own spelling as the
registry writes it.

An `extend` block (`rule:classes/an-extend-block-adds-members-to-a-type`) is a row of its own in the
program's `blocks` roster, never in `classes`, because it declares no type. The row has `kind: "extend"`,
`name`, the block's own qualified name, and `target`, the type it adds to, fully qualified by
`nvs_hir::resolve_ref` as a lineage name is. Its body is written with a class's keys: `members`,
`constants`, `enums` and `types`, with each member's `visibility`, `signature` and `///` card as a class
writes them. A nested enum or alias is named under the target, `Core\Time\Date::Name`, the name a program
that uses the block writes. `nvs agent` indexes each added member under `<Target>::<member>`, and its line
ends with `added by <Block>`.

A user class whose `#[Json\Derive]` codec the checker recorded carries `json`, the codec's object schema.
It is the schema `nvs build --openapi` writes for that codec, from the same renderer, so the two
documents never disagree: inherited fields first, each under its wire key, a skipped field absent, and a
set of allowed values as `{"type": "string", "enum": [...]}`. A nested class is a `$ref` to
`#/program/schemas/<name>`, and the program object carries a `schemas` map with each class a schema
reached, once, under OpenAPI's component name; the map is omitted when nothing was reached. A class with a
hand-written `toJson` and no derive has no `json` key, because nothing knows its shape.

The no-argument form must emit byte-identical output before and after the argument exists: the seam is
one input added to one document, never a fork.

**Memory:** nothing at run time; this is compile-time output. The document grows by one short string per
lineage edge, per property and per parameter, and by one schema per derived class plus one per class a
`$ref` reaches.

**Declined:**
- **The names as written.** `Item` means `Shop\Item` only in the file that imported it, so a renderer
  would have to repeat the compiler's resolution to link it, which is the second resolver
  `rule:statements/one-function-resolves-every-name` forbids.
- **The transitive closure of every ancestor.** It repeats each edge on every descendant, and a
  renderer could no longer tell a direct parent from an inherited one.
- **`static` inside `signature`.** The signature is the member's own spelling, the same as the
  registry's, where `kind` already carries `static`; adding it would make the two halves disagree.
- **A class's raw `#[Json\…]` attributes in place of `json`.** A renderer that reads them repeats the
  derive rules, and `rule:ide/ast-json-schema-is-frozen` keeps literal text out of machine output.
- **Both the raw attributes and `json`.** That is two ways to read one fact, and they can disagree.
