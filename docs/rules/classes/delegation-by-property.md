Each entry in a class's `implements` list may carry a `by $field;` suffix. The compiler then
synthesizes, for every method that interface requires, a one-line forward to the named property. The
field must be an ordinary declared property or a promoted constructor parameter, of a non-nullable
class or interface type that itself satisfies the delegated interface; a mismatch is refused where the
clause is written. Two interfaces may delegate to one field, and two fields may each answer a different
interface. A class may still write the member by hand, which is an ordinary override and beats the
forward.

The field is subject to the ordinary initialization rule, or is `lateinit`. A delegated call before
the slot is written throws the error those rules already define — the forward carries that check
itself, because an unwritten slot would otherwise read the forwarding class back and call itself until
the stack is gone.

Five member shapes get no forward and are refused where the clause is written: a `static` member has
no receiver to read the field off, and a variadic or `inout` parameter list is packed and written back
at the call site (`rule:statements/inout-is-written-at-the-call`), so a forward would do that twice.
`Comparable::compareTo` takes the receiver's own class
(`rule:classes/comparable-is-same-class-only`), and a forward would give the delegate an object of the
delegating class. A member that returns `static` promises the class the call names, and a forward would
return the delegate. Writing the member by hand is the way out. Every member the delegation does not supply is owed exactly
as it would be without the clause.

The field satisfies a generic interface at the type arguments the clause writes, compared as an
assignment compares them. The forward converts nothing, so `Iterator<string>` over a delegate of
`Iterator<secret string>` would drop the qualifier, and `Iterable<int>` over an `Iterable<string>`
would read a pointer as a number. A forward whose return contains a `secret` is on the class's list of
such methods (`rule:security/secret-sinks-refuse`).

A forward checks what a written method checks. A call by name compares each argument with the
interface's declared parameter type, and a `covariant` parameter passes on with its tag, so the
delegate's own entry test reads the value the caller gave.

A forward has the signature of the interface it is for, so it is compared with every other interface of
the class that declares the member (`rule:classes/an-override-keeps-its-parents-signature`).

**Memory:** each instance holds one pointer-sized property per delegated interface, plus the
delegate object it points to. That replaces the state a trait copied into every consuming class, so it
is not a new kind of cost, and it is an ordinary property a reader can inspect.

**Declined:**
- **A `compareTo` forward that unwraps the other object's field.** The compiler would have to read a
  property of the argument, which no other forward does, and the hand-written method is one line.
- **Default methods alone, with every forward written by hand.** It reproduces the boilerplate Kotlin's
  `by` and Go's struct embedding exist to remove, for a shape (state shared across unrelated classes)
  common enough in ported code to deserve its own syntax.
- **A nullable delegate field, with a delegated call a no-op or a checked throw on `null`.** No case
  needs it, and the field stays non-nullable.
