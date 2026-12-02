A test is an ordinary `public` method carrying `#[Test]`, on an ordinary class. There is no naming
convention, no base class to extend and no interface to implement: nothing about a test is inferred
from spelling.

The compiler collects every marked method into a table while it checks, keyed by class label, the
way the route table is built — so discovery costs nothing at startup, and five malformed shapes are
compile errors rather than tests that silently never run: two methods of one class sharing a name, a
`static` method, one returning anything but `void`, one that is not `public`, and one with no body.
The runner constructs the class and calls the member, so each of those is one question about what
shape a test method has, asked once. Each row also carries the span of its method's **name** — where every refusal
about that test already points — because that is the one fact about a test nothing downstream can
recompute, and it is what locates a test in a report and in an editor's test tree.

**The table keeps a `#[Test]` or `#[Property]` row only for a class whose folder has `tests`**
(`rule:programs/autoload`), or whose file is the entry or one it `require`s. A program loads a
dependency to call it, not to test it, and a failing or slow test of somebody else's code would
otherwise fail or slow the application's suite. The line `nvs pkg fetch` writes adds `code` alone
(`rule:packaging/a-fetched-package-is-an-autoload-line`), so a package's tests stay out of the
application's suite with no rule about packages. A package's tests run when the package's folder is
the entry, through its own line with `tests: true`. The rows leave once every class is checked, in the
step that drops an abstract class's tests, so a folder's fixtures and hooks stay, and a subclass in a
folder with `tests` runs every test it inherits (`rule:testing/hook-inheritance`). The editor's test
tree keeps every row, and the lens of a test that no entry gives `tests` says that no program runs
it (`rule:ide/the-request-set-is-closed`). Cost: one feature lookup per class
that has a row, once per compile; nothing at run time.

`#[Test]`'s payload is an options bag — `skip`, `at`, `seed`, `db`, `server`, `retries`,
`because`, `timeout` (`rule:testing/a-test-has-a-wall-time-limit`), `tags`
(`rule:testing/tags-and-shards-select-what-runs`) and `env` — every field optional and every field checked at its own type. An option the roster does
not name is refused, one written twice is refused, and `skip: true` is a `bool` where a `string` is
declared.

**`env: array<string>` sets environment variables for that test.** `Core\Env` reads them first and
the process environment after them. They reach the test, every request and run it makes
(`rule:testing/in-process-request`, `rule:testing/a-test-runs-a-command`), and no other test. The
`env` grant is still needed to read them, as it is in production. It is one option on the test and
not one per call: a program reads its environment at any point, and two values in one test would
test nothing a real deployment has. Cost: the test's own variables, freed with its isolate.

The attribute is matched **nominally**, by resolved name: `#[Core\Test]` and a `use`d `#[Test]` are
one attribute, and a userland `class Test` is never it. The marker and the assertions are one class,
so a single `use Core\Test;` places both.

**Declined:**
- **A `test` keyword** (`test "a name is trimmed" { ... }`). It reads better, and it costs new
  grammar, a second scoping rule and a construct the formatter, the language server, the resilient
  parser and the converter must each learn, for a readability gain over a mechanism the route table
  already uses.
- **A `test*` naming convention.** The compiler reads no meaning out of spelling
  (`rule:core-api/identifier-casing`), and a method misspelled `tsetFoo` would silently be nothing.
- **An option that runs a dependency's tests from the application.** A package's tests run from the
  package's own folder, where its manifest is the application's. A switch would put back the one
  case this rule removes, for a run any developer gets by naming the folder.
