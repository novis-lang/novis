A double is a shape of callables, structurally checked against an interface:
`Core\Test::double<Clock>({now: fn(): Instant => ...})` **is** a `Clock` and may be passed wherever
one is taken. A method the interface does not declare, a method of it the double leaves
unimplemented, and an answer that cannot stand in for the method it names are each a compile error.
The third is `rule:types/callable-arity` and `rule:types/callable-variance` asked of a callable and
nothing more: a field may declare fewer parameters than the method and accept wider ones, and is
refused only where it would turn away what a call site passes or hand back something that call site
was never promised. The answers are an anonymous object written in the call, and any other argument
is `E0401`: an `object` names no field, and a variable of a shape type can hide a field with a wrong
result or lack an optional one. A bare `callable` as an answer is `E0828`, because it names no result
type and nothing compares the result while the program runs
(`tests/conformance/reject/a-double-takes-only-functions-the-compiler-can-compare.nvst`).
The result fits without a conversion, so an `int` does not answer a `float`: the caller reads the
result as it is. `static` is the interface the call names. Where the interface inherits a method from two
others, the answer fits both (`rule:classes/an-override-keeps-its-parents-signature`).
A call passes every argument of the method also to an answer that declares fewer parameters. The double
records them all and frees them all, so its method row has the interface's parameter count, which the
checker gives the call
(`tests/conformance/core/a-double-with-a-shorter-function-frees-and-records-every-argument.nvst`).
A method that two parents of the interface declare with different counts is `E0828`, because one row has
one count (`tests/conformance/reject/a-double-refuses-a-method-with-two-parameter-counts.nvst`).
An answer that declares a parameter the method takes as `inout` is `E0828` too: no callable takes an
`inout` parameter, so the double has no value to pass there. An answer may stop before that parameter,
and a method that a `partial` delegates takes it as the real class does
(`tests/conformance/reject/a-double-does-not-answer-an-inout-parameter.nvst`).
`Core\Test::partial<T>($real, {...})` overrides named methods and delegates the
rest to a real implementation, except a default method of `T` the real class does not override: that
runs its interface body with the partial as `$this`, as on a double without that field, so a call it
makes to a replaced method reaches the replacement. A delegated method has the visibility, the
parameter types and the `static`, `inout` and `secret` facts of the real one, so a call through `mixed`
that the real object refuses is refused on the partial too
(`tests/conformance/core/a-partial-called-through-mixed-keeps-the-checks-of-the-real-method.nvst`).

No class is generated, no source is evaluated, and nothing the author never wrote appears in a
backtrace. There is no builder, no matcher mini-language and no notion of a "nice" or "loose"
double — that last one is not a choice, since a double of `now(): Instant` has nothing legal to
return by default. Every double is strict because nothing else is expressible.
