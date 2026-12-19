The assertion surface is static members on `Core\Test`, each taking its **subject first**:
`assertEquals($actual, $expected)`, with one trailing options shape, nothing mutating and failure
throwing. Both operands of an equality member are one type variable, so comparing an `int` against a
`string` does not compile. Because reversing the two is the commonest mistake in the ecosystem this
language is migrated from, every failure report labels the sides by name rather than by position, so
a reversed call still reads correctly.

Three equality members, and which one was asked for is visible at the call site. `assertSame` is
identity. `assertEquals` compares values — scalars natively, objects only through `Comparable`.
`assertEqualsDeep` is an explicit structural walk of properties, arrays and shapes, with a diff.
`assertEquals` on an object with no `compareTo` names `assertEqualsDeep` rather than falling back to
a property walk: a comparison that quietly changes meaning when a class gains a field is a bug found
years later.

`assertThrows`'s second argument is a `C::class` written at the call, and `C` is a class of the
`Throwable` tree (`E0865`). A string, a variable and a class outside the tree do not compile: a
misspelt name would otherwise fail only when the test runs, and a class nothing throws makes an
assertion that can never pass. The parameter stays a `string`, since `C::class` is one
(`rule:types/class-reference`), so the check is made at the argument.

**A question with a common name has a member, so a failure prints the values it judged.** An
`assertTrue($a > $b)` can only say that a `bool` was `false`. An object is printed as its class name.

- `assertFalse`, `assertNotNull`, `assertNotSame` and `assertNotEquals` each negate one member and
  take its operands. The last two record no comparison for an editor, because their two values are
  the same. `assertNotNull` does not narrow its argument (`rule:types/narrowing`).
- `assertGreaterThan`, `assertGreaterThanOrEqual`, `assertLessThan` and `assertLessThanOrEqual` use
  the operator's own order. A pair `<` cannot order is an error at the arguments, by the operator's
  own check and not by a second list of ordered types. Two objects of different run-time classes
  throw a `LogicError` (`rule:classes/comparable-is-same-class-only`).
- `assertContainsText` and `assertNotContainsText` match as `Core\Str::contains` does. An empty
  `$needle` fails both, because every string contains it and the check would check nothing.
- `assertHasText` and `assertNoText` take a `?string`. `null`, an empty string and a string of only
  Unicode white space are no text, because a heading of non-breaking spaces looks empty on a screen.

The text members accept `tainted`, which is what page text is. They refuse `secret`, because a failure
prints its subject and a test report is a sink (`rule:security/secret-sinks-refuse`). The members
over `T` and `mixed` that print a value refuse a `secret` argument too (`E0724`), and
`assertTrue($a == $b)` compares two secrets. `assertCalled` and `assertNeverCalled` print
`«redacted»` for a recorded argument whose parameter is declared `secret`.

The roster is wide on purpose, and completion lists every member of it. Its size is not a reason to
reshape the API into a chain.

**Declined:**
- **A fluent matcher chain** (`Core\Test::that($actual)->equals($expected)`). A chain's one
  advantage over a static roster is matchers scoped to the subject's type, and that needs members
  that exist only at some instantiations of a generic class, which Novis does not have. Without it
  every matcher is declared for every subject, so `that(5)->startsWith("x")` checks the prefix and
  not the subject: the chain type-checks strictly less than the roster, and also costs a builder and
  a second shape unlike every other `Core` member. Only member specialization would reopen it, never
  the roster's size.
- **Static members for scalars beside a per-kind assertion class for collections.** It does scope
  its matchers correctly, and it buys not repeating the subject across consecutive lines at the cost
  of two ways to assert about an array and a boundary between them to defend forever. Each repeated
  line also carries its own failure location.
- **`assertAtLeast` and `assertAtMost` as the only ordering members.** A strict `>` on a `float` has
  no form in them. The four names are the ones PHPUnit uses, so a programmer already knows them.
- **An `assertEmpty` for arrays.** `assertCount($a, 0)` reads plainly and prints the count.
- **`assertStartsWith`, `assertEndsWith`, `assertMatchesRegex` and `assertArrayHasKey`.**
  `assertContainsText` and `assertTrue` cover them until a need is counted.
- **`assertNotNull` narrowing its argument.** That is a checker mechanism for every call that throws,
  and not a property of one assertion.
