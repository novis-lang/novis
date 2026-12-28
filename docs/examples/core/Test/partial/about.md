`Core\Test::partial()` builds a test double that replaces only some methods of a real object. You
write the interface in angle brackets, then give the real object and one callable for each method you
want to replace. You write the callables in the call itself. The result has the interface type, so you
can pass it to any code that takes one.

A call to a replaced method runs your callable. A call to any other method runs the method of the
real object, with the same arguments. Inside the real object, `$this` is still the real object. So
when a real method calls another method on `$this`, it calls the real one and not your callable.

An interface can give a method a body. If the real class does not declare that method itself, the body
in the interface runs. There, `$this` is the double that `partial` returned, not the real object. So when that body calls a
replaced method, your callable runs.

The double keeps a list of its calls. `Core\Test::assertCalled` checks this list.

**The examples below** show how to replace one method and how the real object keeps its own state.
The last one tests a disk that is full.
