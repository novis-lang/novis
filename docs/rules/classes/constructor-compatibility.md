`new $cls(...)` over a `class<T>` types its arguments against **`T`'s** constructor, exactly as
`new static(...)` types them against the current class's. That is the only signature the site can see,
and the value may be any implementor of `T`.

So both sites are refused, at the `new`, when any implementor of `T` declares a constructor
incompatible with `T`'s (`E0794`), and the diagnostic names that subclass. The mismatch is found at the
site that can cause it, not when the wrong subclass arrives at run time. This is stricter than PHP and
never different from it: every program it accepts, PHP runs the same way.

**Compatible is what `rule:classes/an-override-keeps-its-parents-signature` asks of parameters.** The
constructor has the same number of them, with `inout` and a variadic tail where `T`'s has them, and each
one accepts the type of `T`'s with no conversion. It demands no parameter that `T`'s leaves optional. A
compiled constructor reads its arguments in place, with no count and no tag check, so anything else reads
memory nobody wrote or a number as a pointer. A further parameter is refused even with a default, because
the site fills defaults from `T`'s constructor.

**A `T` with no constructor accepts an implementor's constructor with no parameter**, and the `new` runs
it. The class is a run-time value there, so the `new` looks the constructor up: one lookup and one branch
per such `new`, and no memory.

It is checked at the `new` and not at the class declaration on purpose. A subclass never instantiated
through a class reference is nobody's problem, and refusing it at its declaration would make an
unrelated file's `new` the reason a class cannot be written. The cost is one hierarchy-wide question
asked per dynamic `new` site; `new Dog()` pays nothing.

**Declined:** an argument count passed to every constructor and checked there. Every `new` would pay for
it, and a wrong type would still need a check of its own.
