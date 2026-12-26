Every **output** sink refuses a `secret` value, and no neutralisation bypasses one: HTML and response
output refuse outright with no auto-escape, terminal output refuses with no carrier bypass, a log
field refuses, a serialiser refuses anywhere in the value it walks — including where the encode is
inside the member, as an enqueued job's payload is — a `Throwable` message requires the
plain type, an attribute payload refuses, and a debug dump renders a fixed placeholder instead of the
value. Escaping fully neutralises injection and does **nothing** for confidentiality — an escaped
credential is still a leaked credential, just HTML-safe.

"Terminal" understates the reach, which is the argument for the row: a scheduled script, a job worker,
a test method and a spawned isolate all write through that sink, so it covers a CI log, a job log and
a test report — which is where a credential in practice leaks. A terminal is the secret shown to a
person, which is disclosure, not use; a command whose purpose is to print a token writes
`Core\Secret::reveal()` with its reason on that one line. It also agrees with the way in:
`Core\Cli::askSecret()` reads a password with terminal echo disabled
(`rule:tooling/a-prompt-is-a-core-member`).

The refusal costs the cheapest debugging tool there is: `echo $x` does not work for exactly the
values hardest to reason about. A dump still shows a `secret`-typed property as a placeholder, so its
presence is visible and its bytes are not, and `Core\Secret::reveal()` with a reason is one line when
the bytes are what is being debugged.

**A `Core\Test` assertion refuses a `secret` argument it would print.** Its parameters are `T` or
`mixed`, which admit a `secret`, so the written argument is checked: both operands of `assertSame`,
`assertEquals`, `assertEqualsDeep`, `assertNotSame`, `assertNotEquals` and the four ordering members,
the subject of `assertNull` and `assertMatchesInline`, the needle of `assertContains`, and the `with`
option of `assertCalled`. `assertNotNull` and `assertCount` print no value and take one.

The arguments a double recorded are plain values at run time, so `assertCalled` and
`assertNeverCalled` read the declaration instead. An argument prints as `«redacted»` when its
parameter is declared `secret` by any interface the double conforms to, or by the class behind a
partial. That costs one name and position per `secret` parameter of a class, once per process, and
one lookup per argument printed by a failure.

The log sink is the opposite default from `tainted`, which a log takes freely
(`rule:security/log-is-not-a-sink`). `Core\Log::write`'s `fields` bag is `array<string, mixed>` on
purpose, so no parameter type can refuse a `secret` inside it. The argument's own type is read
instead: an array literal written as an argument keeps a `secret` element as `array<secret mixed>`
(`rule:security/secret-qualifier`), so `["token" => $t]` and `["auth" => "Bearer " . $t]` are both
refused at the call, by every sink that takes `mixed`. A `Throwable` message requires the plain type because a
credential in an exception message ends up in a stack trace or an error page. The dump placeholder is
a built-in rule keyed on the declared type, applied the same way to every class, and no class can hook
or override it.

**A `mixed` parameter of `Core` refuses a `secret` value unless its class is on a list.** `mixed` does not
keep the mark, so `Core\Str::format`, `Core\Response::sendJson` or `Core\Uri::buildQuery` would return or
send the value as plain text. A sink with a message of its own reports first, and every other member is
refused by `reject_secret_mixed_argument` in `crates/nvs-types/src/expr/quals.rs`, so a new member fails
closed. `TAKES_SECRET_MIXED` there has the classes that take one: the database and directory classes,
`Core\Reflect`, and `Core\Test`, which has its own roster. `Core\Str::format` returns no `secret string`
instead, because `.` already joins text and keeps the mark.

**A dump shows a generator's class and no slot.** Its slots are its parameters and local variables, and
none of them is a declared property that could be marked.

**A database error keeps the server's text only when no bound value is `secret`.** A server can quote
a bound value in its error, so that text is a sink too. The checker notes every `secret` value
written inside a call argument, and a statement call whose arguments hold no such value and no
`secret` type sets `QUERY_SITE_PLAIN_BINDS` in its query site word. Only then does
`Core\Db\DbError::serverMessage` carry the server's text (`rule:core-classes/db-error`). **What it
spends:** one flag per call while compiling and one branch on the error path.

**An erased read never returns a `secret` property, and an erased call never runs a method that
returns one.** A read through `mixed`, `object` or a shape type, `Core\Reflect\ClassInfo::get`, and a
shape test's field read all give `mixed`, which has no `secret`. So a property whose declared type
contains `secret` (`secret string`, `?secret string`, `array<secret string>`) throws a `LogicError`
there. A call through `mixed` and `ClassInfo::call` of a method whose declared return type contains
`secret` throws the same way. The message names the class and the property or method, and never the
value. The checker refuses a shape conversion over a known class with a `secret` property where it is
written (`rule:types/conversion`). **What it spends:** one bit test per erased read, on a path that
already looks the name up, and one sorted-name lookup per erased call. A read or call through a
variable of the class pays nothing. Each class keeps the names of its methods that return a `secret`,
once per process and not per request.

**`spawn script` starts no method whose declared result contains `secret`.** `await` gives the result as
`value`, a `mixed`. The entry is written at the spawn, so the refusal is a compile error and costs nothing
at run time. A script file's own `return` is checked against `mixed` where it is written. The entry of an
upgrade may return one, because nothing reads the result of a connection
(`tests/conformance/reject/spawn-script-refuses-a-method-that-returns-a-secret.nvst`).

**A class whose iteration gives secret values is never an `Iterable<mixed>`.** The same holds for
`Iterator`, `KeyedIterable` and `KeyedIterator` with `mixed` for each argument, because their reader gets
each value as `mixed`. A test, a conversion, a `class<Iterable<mixed>>` made from a name, and a call or a
write by name throw a `LogicError` there. An `is` throws too: `false` would let the other branch treat
the value as a type it does not have. The checker cannot decide it alone, because an `object` hides the
class. **What it spends:** one helper call per such test, and nothing for any other test
(`tests/conformance/core/an-iteration-that-gives-secret-values-is-no-iterable-of-mixed.nvst`).

**Two positions are deliberately not on the list**: bound database parameters, and an outbound
request's headers and body. A credential legitimately needs to reach a driver or an outbound call, and
refusing there would make the qualifier unusable for its own purpose. This closes *accidental*
exposure, not *intentional, narrow* use. The path, the arguments and the `env` of `Core\Process::run`
and `Core\Process::spawn` do refuse one, because the system can show a process's arguments to every
user of the machine. A program that needs it there writes `Core\Secret::reveal()` with its reason
(`tests/conformance/reject/process-run-and-spawn-refuse-a-secret.nvst`). An attribute payload is the
one sink with no way out at all, being folded into the program's own metadata; the fix is to carry the
name of where to read the secret from.

**Declined:**
- **A terminal refusal that depends on whether the output is a tty.** Output piped and read by a person
  later is the common case (`rule:tooling/terminal-output-is-a-sink`).
- **Letting `echo` write a `secret` for a command that prints a token.** `echo` reaches every captured
  output (`rule:tooling/echo-always-has-a-sink`), which is what the refusal is for. If such commands turn
  out to be common, the answer is a narrow, named `Core\Cli` member, never a wider `echo`.
