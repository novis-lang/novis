`type Name = TypeExpr;` declares a compile-time-only synonym for a type expression, written either at
file and namespace scope alongside `use` and `namespace` or as a member of a class, interface or enum
body (`rule:types/class-scoped-alias`) — never inside a method body, a block or an anonymous function's body, where
it is `E0233` by name like any other declaration written where control flow can reach it.

```nvs
type UserId = uint;
type Result = User|NotFoundError;
type Matrix = array<array<float>>;
type Point  = {x: int, y: int};
```

`TypeExpr` is any production of the type grammar (`rule:types/grammar`) but one
(`rule:types/alias-is-never-a-bare-class`). The name is `PascalCase` like a class's, at both
sites and by the same check (`rule:core-api/identifier-casing`), because an alias stands where a class
name stands and reads as the type it names. The alias name is then lexically valid anywhere a class
name is, resolved by the same contextual lookup that already tells `self`/`static`/`parent` and an
enum's name apart from a class's, and reached through ordinary `use`/FQN resolution — nothing is
auto-imported.

An alias is **fully transparent, never nominal**: `UserId` and `uint` are the same type everywhere, in
both directions, needing no `as`, because after the checker resolves the alias there is only one type
there. It is not a newtype, and it has **zero runtime footprint** — nothing downstream of the checker
ever sees the alias name, not codegen, not the value layout, not `Core\Reflect::typeOf`, not an
isolate boundary crossing. That is what keeps it clear of `rule:statements/nothing-gets-a-second-name`:
it creates no name a runtime observer can see.

Aliases are resolved eagerly and a cycle is a diagnostic — `type A = B; type B = A;` is rejected at
check time rather than left to loop or bottom out at `mixed`. An expansion has at most 10,000 parts
and 128 levels, where an alias inside another one is a level, and a larger one is `E0348`. Each use
copies the expansion, so without the bound forty lines that each use the one before twice would never
finish compiling. Aliases are non-parametric:
`type Rows<T> = …` is out of scope while user-defined generics are.

An alias exists because a mandatory annotation can be long: `array<array<int|string>>` written at
every parameter and property is noise that a short name removes. A file-scope alias does not reopen
`rule:classes/no-free-functions-or-constants`, which closes names that exist at run time with no class
to own them; an alias, like a `use` import, is resolved and discarded before code is generated.

**`Core` declares aliases too.** `Core\Bytes::Source` and `Core\Bytes::Chunks` are class-scoped aliases
(`rule:types/class-scoped-alias`) of a `Core` class, declared in the registry's `ALIASES` roster
because their owner is declared there. `Owner::Name` reads one after a source alias and before an
enum, and it is as transparent as a source alias: a program's own `Core\Bytes::Source` parameter takes
exactly what the written-out union takes. The checker keeps the name for one purpose: a message, a
hover, a card and the website show `Core\Bytes::Source` and not the union it stands for. A `Core`
member's parameter wraps its own type under the name, so its qualifier marks stay its own
(`rule:core-api/a-member-takes-the-source-the-program-holds`).

**Declined:**
- **A nominal alias, a newtype that needs an explicit conversion.** A distinct type over an existing
  representation is a different feature with its own costs, and an alias is a transparent synonym
  only.
