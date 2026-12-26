`$x is T` asks whether a value currently holds a `T` and answers `bool`, for any type a value can
inhabit. It is **strict** — nothing is coerced on the way to the answer — and it is **total**: it
always compiles, and a result the checker can settle by itself folds to a constant rather than
becoming a diagnostic. It is Novis's only type test: there is no second operator for the class case
(`rule:types/one-type-test`).

The right-hand side is a **type**, parsed by the same production `as` uses
(`rule:types/conversion`), not an expression — with the single exception of § *The value arm* below,
which a `$` opens and nothing else does. `is` is the question `as` was standing in for and never
answered: `"7" as ?int` is `7`, because `string → int` is a conversion row, while `"7" is int` is
`false`, because a `string` is not an `int`. One asks what a value can *become*, the other what it
*is*.

**A test keeps the subject's qualifiers.** The checker puts the subject's `tainted` and `secret` back
on the tested type before it folds or narrows, so `?tainted string is string` narrows to
`tainted string`, and `secret string is string` folds to `true` and leaves the variable `secret`. A
qualifier is erased at run time, so the answer is the same. Only the type the true edge proves
changes, and `is` is never a way to drop a qualifier.

```nvs
mixed $m = Core\Request::json();
if ($m is int) {
    // $m is an int here — no `as`, no throw path
}
```

## What may appear on the right

| form | example |
|---|---|
| a scalar type | `$x is int`, `is uint`, `is float`, `is decimal`, `is string`, `is bytes`, `is bool`, `is null` |
| `object`, a class, an interface | `$x is object`, `$x is Request` |
| an array | `$x is array`, `$x is array<int>` |
| a shape | `$x is {x: int, y: int}` |
| `iterable`, `callable`, a callable signature | `$x is iterable`, `$x is callable` |
| a single-value type | `$x is 5`, `$x is 'yay'`, `$x is true` |
| a class constant or an enum case | `$x is Mode::Read`, `$x is Limits::MAX` |
| an enum | `$x is Rank` |
| `mixed` | `$x is mixed` — always `true`, the wildcard |
| a union or an intersection of any of those | `$x is int\|float`, `$x is Stringable&Comparable` |
| a class reference held in a binding | `$x is $cls` — § *The value arm* |

`array<T>` with a named element type, and a shape, each cost an O(n) walk — the same walk
`as array<T>` already performs, in a spelling that answers instead of throwing. An enum is its cases:
`$x is Rank` answers exactly what asking every `$x is Rank::Case` in turn answers, at one payload
compare per case after one tag comparison, and `rule:enums/representation` owns what that can tell
apart — a case that reached `mixed` carries an enum tag, so it is told apart from an integer, but not
from another enum's case of the same value and backing. Every other row is one tag comparison, or the descriptor walk
the class-test instruction performs.

There is no `float` single-value type to test against (`rule:types/single-value-types`), so `$x is 3.14` is
refused by that rule and not by this one.

## The value arm

A `$` after `is` opens the one arm that is a value rather than a type: `$x is $cls` is the **dynamic
class test**, where `$cls` is a `class<T>` (`rule:types/class-reference`). It tests the class the
subject holds against the descriptor the reference carries — the same descriptor walk a written class
name lowers to — and narrows the subject to `T` on the true edge. `$x is $this->cls` is the same arm;
every other token after `is` starts a type, which keeps a DNF type's opening `(` a type.

A value on the right that is **not** a `class<T>` is `E0496`, the one report `new $v(...)` and
`$v::f(...)` already share, with its help naming `as class<T>`
(`rule:types/class-reference-sites`). A program that wants a computed class reference binds it to a
local and converts it there; a call or a constant after `is` is read as a type and resolves or fails
as one.

## A generic class

An object carries no type arguments at run time, so a test of a generic class is a test of the class
alone. `is` and `as` therefore compile only where the declared type of the value proves each argument:

- an assignment to the tested type would be accepted, with `tainted` and `secret` compared too
- the value can never be of the tested class, so the answer is `false`
- the tested type is one of the four iteration interfaces with `mixed` for each argument, such as
  `Iterator<mixed>`. Its reader checks each value it gets, and a class that gives secret values throws
  (`rule:security/secret-sinks-refuse`)
- the subject is the other half of the pair at the same arguments, such as `Iterator<Row>` over an
  `Iterable<Row>` (`rule:iteration/concrete-generic-implements`)

Anything else is `E1034`. A `Core` collection has no `mixed` form here, because a write through such a
view stores a value that the collection's other readers take for another type. The argument of
`$s as class<Iterator<int>>` follows the same rule, and a written `Foo::class` is compared with its
arguments (`E0708`)
(`tests/conformance/reject/a-test-and-a-conversion-do-not-trust-a-type-argument.nvst`).

**Declined:** type arguments kept on each object. They would cost a word per collection and per
generator, and a comparison per test, for a check the declared type already gives.

## The one type whose answer depends on the frame

`$o is static` and `$o is ?static` are the one written type whose answer depends on the frame: in a
class that is not `final`, they test the class the call names, read off the descriptor the frame
holds (`rule:statements/static-is-a-member-modifier`). The test is a descriptor walk, as the value
arm's is, and is never folded to `true`. In a `final` class `static` is that class and folds as its
name does.

## The refusals

| refused | code | why |
|---|---|---|
| `$x is tainted string`, `is secret bytes` | `E0813` | `rule:security/tainted-qualifier` erases both qualifiers before codegen. There is no runtime bit, so the question has no answer — not merely a knowable one. Over a `mixed` or `object` subject `tainted` is admitted and tested as plain text, because there it is the answer `rule:security/taint-propagation` gives anyway |
| `$x is void`, `$x is never` | `E0811` | no value inhabits either |
| `$c is class<Dog>`, alone, in a union, or inside an array element or a shape field | `E0867` | a class reference carries the class it names and no tag for the `T` it was declared with, so there is no run-time row. `$c as ?class<Dog>` walks the named class and gives `null` when it is not a `Dog` |
| `$x is property<T>`, `is propertyPath<T>`, `is string<K>`, alone, in a union, or inside an array element or a shape field | `E0867` | each is a plain string at run time, so there is no run-time row. A union with a class is told apart by testing the class, and `$s as ?property<T>` checks a string's text |
| `$xs is array<static>`, `$o is static\|int`, in a class that is not `final` | `E1021` | the lowered type cannot tell a deeper `static` from the declaring class, so there is no run-time row for the called class there. `is static` on each element is the test |
| any `is` that writes `static`, inside an anonymous function | `E0834` | an anonymous function's frame carries no called class |
| `$m is Iterator<int>`, `$m is Core\ObjectMap<K, int>`, alone, in a union, or inside an array element or a shape field, where the subject's type does not prove the arguments | `E1034` | an object carries its class and no type arguments (§ *A generic class*) |
| `$m is {name: string}` over a `mixed` or `object` subject, or an object whose `name` field is `mixed`, tainted or not declared | `E0851` | text out of `mixed` is `tainted` (`rule:security/taint-propagation`), and a written shape says so itself: `$m is tainted {name: string}` |

Nothing else is refused. In particular a test whose answer the declaration already settles is **not**:
`int $n; $n is int` compiles and is `true`, `int $n; $n is string` compiles and is `false`, and
`int $n; $n is Request` compiles and is `false` like the rest. `is` is applicable to every subject,
because every value has a representation, and a knowable answer is not a meaningless question.

A target nothing is ever an instance of settles the same way. A `Core` **namespace** class is a name
for static members alone, so `$x is Core\Str` is `false` for every subject and every spelling that
reaches one: a member of an intersection settles the whole test, while a union answers on its live
members — `$x is int|Core\Str` is the `int` row. Deeper, the answer belongs to the position rather
than to the test, so `[] is array<Core\Str>` is `true`, an empty array having no element to fail.

Narrowing is the second reason. Once `is` narrows, a guard written inside an already-narrowed branch
is statically true by construction, and refusing that would let a flow analysis turn working code into
a compile error.

## What it narrows

`is` narrows its subject on the **true edge**, and is one of the four spellings in
`rule:types/narrowing` — which owns every other property of narrowing, including that it changes what
is known about a binding and never its declared type.

## Where the tags are finer than they look

`int` and `uint` are separate tags (`rule:types/uint`), so a value from a `BIGINT UNSIGNED` column
answers `is uint` and **not** `is int`; `is int|uint` tests for any integer. `string` and `bytes` are
separate the same way (`rule:types/string-is-utf8`, `rule:types/bytes`), so binary data answers
`is bytes` and not `is string`. Both are consequences of a finer type system rather than of this
operator.

A guarded branch is cheaper with `is` than without it: the `as` a program wrote after a
`Core\Reflect::typeOf` comparison, and its throw path, are gone, because the test narrows.

**An array stays alive while its elements are tested.** The walk of `is array<T>` polls once per element,
so another task of `Core\Task::all` can replace the property the array was read from. The test therefore
holds a reference to an array it read from a property, a static property or an element of either. A walk that
the runtime does in one call, such as the one of `array<int>`, has no poll and holds nothing
(`tests/conformance/in-place/a-task-that-replaces-a-property-does-not-free-an-array-another-task-tests.nvst`).
It costs one retain and one release per test.

**Memory:** none. `is` adds no representation, and every row reads a tag a value already carries.
A class row, `is static` among them, walks the descriptor chain the value already points to.

**Declined:**
- **No operator, with the question asked through `Core\Reflect::typeOf`.** An equality against an
  enum case does not narrow (`rule:types/narrowing`), so every use pays a redundant `as` with a live
  throw path.
- **A diagnostic for a test whose answer is statically known.** It would fire on code narrowing itself
  produces. Dead branches, if they are worth reporting, are a lint over every condition, not a
  property of this operator.
- **`array<T>` accepted only in its bare form, to keep every test O(1).** `as array<T>` already
  performs the same walk and is accepted, so refusing the spelling that does not throw optimises
  nothing and misstates the cost.
- **`is callable` refused, by analogy with `Core\Reflect::TypeKind` having no `Callable` case.**
  `TypeKind`'s cases partition the tag space, and a closure is already an `Object`. `is` has no
  partition to keep, and overlapping questions are what an operator over the type grammar is for.
- **An `integer`-style spelling matching both integer tags.** It adds surface to hide the `int` and
  `uint` split rather than stating it, and `int|uint` already says it in the grammar a reader knows.
