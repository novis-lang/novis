Above a method, a code lens says "used by N routes, M tests". A click runs exactly the tests it
counted, through the Test Explorer's own filtered run
(`rule:ide/the-test-tree-is-discovered-and-run-through-the-cli`).

**A route counts through the call graph.** A route counts when its handler reaches the method through a
chain of calls the checker resolved, the handler itself as the first link. The chain is a call graph
read off the one reference index (`rule:ide/five-features-are-one-reference-index`). Each occurrence
records the function or method it is written in, so an occurrence that resolved to a method is an edge
from that function to it. The graph is the index read one more way, never a second walk of the
workspace. Reach walks callers backwards from the method and visits each function once, so a recursive
chain ends.

**A test counts through the last coverage run, and through the call graph where there is none.** The
user decided this. When the Coverage run profile has run, its JSON report lists the lines each test
reached (`rule:testing/report-formats`, `rule:testing/coverage-report`), and a test counts when it
reached a line of the method. That count is exact for the run it came from. Where no report exists,
a test counts when its `#[Test]` method reaches the method through the call graph, or when it calls
`Core\Test::request` with a literal method and path that the compiled route table matches to a route
that counts (`rule:testing/in-process-request`), and the lens marks the test count "static". The match
is the server's own matcher, so the lens and the server never disagree about which handler answers a
path. A path built at run time is not matched.

**The answer is never too low. The user decided this.** A call is followed to every method it may
run, so a count may be too high, and a test it names may never run the method. A call resolved to a
method that the reached method overrides, at any height, may run it: a call through an interface, an
abstract method, a parent's method, or `$cls::f()` on a `class<T>` value, which resolves to `T`'s
method. A call resolved to an override of the reached method is not followed, because it never runs
that method. A call by name on a `mixed` receiver may run every method of that name. A `new` runs the
constructor its class declares or inherits, and a `new $cls(...)` also runs every constructor that
overrides its bound's. A direct `T::f()` and a `new T()` count as calls that may run an override too,
because the graph does not tell a call that dispatches from one that does not.

A method taken as a callable value, such as `$p->base(...)` or `Prices::base`, is reached by the
function that takes it, as a call written in a closure is. Where the reached method or one it
overrides is taken as a value, it is also reached by every function that calls a callable value it
fits: `$f()` on a plain `callable` or `mixed` value fits every method, and a call through a
`callable(...)` signature fits a method with at least as many parameters as the call passes. A method
with a variadic parameter is never a callable value. A function that passes a value to a `Core`
method's `callable` parameter calls it too, unless the value is a method reference or a closure
written in that call, because its taker is already followed.

A `Core\Reflect\ClassInfo` `call` names its method by its `name` argument, and a `construct` names the
constructor. A string literal name is a call by that name, as on a `mixed` receiver. A `ClassInfo` the
index can trace to its class names every method of that class, the methods it inherits, and the methods
of every class below it, and only the one method of that name where the name is a literal too. The
receiver is traced when it is `Reflect::forClass(X::class)`, `Reflect::forClass('X')`, or
`Reflect::forObject($x)` with `$x` of a class type or `$this`, written in the call or as the value of a
variable given a value once in the same method.

Each of these is an edge read off the index: a reached method costs its own postings, one lookup per
method it overrides and one for its name. A walk that reaches a method taken as a value reads the
list of calls of a callable value once, and every walk reads the list of `ClassInfo` calls with a
traced class once.

The lens puts "at least" before a count read off the graph only where a call it cannot follow could
reach the method: a `ClassInfo` `call` whose class and name the index traces neither of may reach any
method, so while the workspace writes one, every count is "at least". A
call written in a closure counts as a call from the method that writes the closure, which is where a
reader looks for it.

The route count and a static test count are read from the index, so they are current after every edit.
A test count from a report is as old as its run, and the next coverage run refreshes it. The lens is
gated on `nvs.codeLens.enable` with the other lenses.

**The client keeps the reports, one per program.** The VS Code client writes the JSON report of each
program's last coverage run into a directory of its own storage, with every file name made absolute,
and names that directory in `initialize`'s `coverage.dir`, as it names `stubs.dir`. A report applies
to a file one of its tests reached. Where none did, the count is the call graph's and says "static". A
test the index no longer declares is not counted. **A method that no route and no test reaches has no
"used by" lens**, for the reason a hierarchy lens is written only where it has something to say.
**Neither has a `#[Test]` method**: it would count 0 routes and the one test that is itself, and the
Test Explorer's run button beside it already runs it. For the same reason, a `#[Test]` method and the
class that declares it have a reference count only when it is above 0. The runner finds both by the
attribute, so "no references" would be true of every test. A click carries `nvs.runTests` with the
tests as `Class::method`, for a client that names that command.

- **Memory:** one function name per occurrence in the index, held in the editor process for the
  index's life, and one entry with its caller per unresolved call by name, per method taken as a
  callable value, per call of a callable value, per callable value passed to `Core`, per Reflect
  call by name and per `new` that runs a constructor, and the newest report's per-test lines while
  the server holds it. Each lens request
  allocates its visited set and frees it with the answer. Nothing at compile time for running, and
  nothing at run time.

**Declined:**
- **Counting tests by the call graph alone.** A test that reaches the method only through a `callable`
  or a path built at run time would never count, and a test that names the method on a branch it never
  takes would. The coverage run already records what each test reached.
- **A lower bound.** Counting only calls resolved to one method made the answer too low wherever a
  call dispatches. A tool that selects tests by it skips a test it should run, and "at least" was on
  almost every answer.
