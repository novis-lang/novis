`Core\Test::double()` builds a test double: an object that you use in a test in place of a real one.
You write the interface in angle brackets, `Core\Test::double<Mailer>(...)`, and give one callable
for each method of that interface. The result is a `Mailer`. You can pass it to any code that takes
a `Mailer`.

When your code calls a method on the double, the callable for that method runs and its result is the
return value. You write the callables in the call itself, and the compiler checks them. A missing
method, an extra method or a callable with the wrong types does not compile. A callable may have
fewer parameters than the method, so you can leave out the last ones.

You may leave out a method that has a body in the interface. Then that body runs.

The double also keeps a list of its calls. `Core\Test::assertCalled` and
`Core\Test::assertNeverCalled` check this list.

**The examples below** show a fixed clock, and two doubles that test an accepted and a declined
payment. The last one tests a report with a fake order store.
