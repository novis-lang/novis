Two objects may be compared with `<`, `>`, `<=`, `>=` or `<=>` only when their class implements the
global interface `Comparable`, whose single member is `compareTo(self $other): int` returning
negative, zero or positive. A class that does not implement it cannot be ordered, and the attempt is
a compile-time diagnostic naming `Comparable` as the fix. There is no fallback path anywhere in the
implementation.

`compareTo` is also what every member with a natural ordering reads: `Core\Arr::sort`, `Core\Arr::min`
and `max`, `Core\Math::min`, `max` and `clamp`, and a `Core\Heap` built without a comparator all order
two objects by it and throw for a pair whose class does not implement it. A `Core`-owned instance — a
`Core\BigInt`, a `Core\Time\Instant`, a `Core\Time\DateTime` — is ordered the same way and through the same one entry
point. A `DateTime`'s `compareTo` reads its moment alone, so two values in different zones order as
the instants they name (`rule:types/ordering`).
An ordering a class states once is the only one anything in the language reads.

No ordering walks two same-class objects' declared properties in order and takes the first
difference. That would be behaviour that exists ambiently, that no class opts into or out of, and
whose cost is unbounded in the size of the graph it recurses into. An ordering a class produces should be the ordering its own
code states, once, reviewably.

`Comparable` lives in the global namespace beside `Stringable` and `Parses`, not under `Core`, because
it is a contract an ordinary class implements rather than a domain class holding `static` members. Equality
is a separate question and is unaffected: a `Comparable` class of a program still compares by identity
under `==`, and only the six `Core\Time` values and `Core\Queue\Id` compare by value
(`rule:expressions/object-identity-equality`). Asking the content question explicitly is
`$a->compareTo($b) == 0`.

The common `compareTo` is one line that delegates to a field's own `<=>`, which every numeric type
already defines (`rule:types/ordering`). A sort written with its own comparator, such as
`fn ($a, $b) => $a->x <=> $b->x`, never reads the objects' `compareTo` and is untouched by this rule.

- **Memory:** none. An ordering is one ordinary method call, with no storage and no runtime
  representation of its own.

**Declined:**
- **One magic method per operator**, such as `__lessThan` and `__greaterThan`. A class could
  implement them inconsistently, so that `$a < $b` and `$b > $a` disagree
  (`rule:classes/ordering-lowers-to-compare-to`).
- **Folding equality into `Comparable`**, so that `compareTo` returning `0` also means `==`. Every
  class wanting a custom order would then have to redefine equality too, and the two are often
  independent.
