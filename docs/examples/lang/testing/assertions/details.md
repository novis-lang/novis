`Core\Test::assertSame` compares numbers, strings and arrays by value. Two objects pass only when
they are the same object, so `assertSame(new P(1), new P(1))` fails.

`assertEquals` is the same as `assertSame`, but it compares two objects with their `compareTo`
method. It passes when `compareTo` returns `0`. For a class without `compareTo`, it throws a
`RuntimeError`, and the test fails.

`assertEqualsDeep` compares arrays entry by entry and objects property by property. The message
names the first place where the two differ, such as `$actual->rows["1"]->name`. An object may have a
`secret` property. The property is compared, and the message shows `«redacted»` in place of its value.

Both sides of `assertSame`, `assertEquals`, `assertEqualsDeep`, `assertNotSame` and `assertNotEquals`
have one type. `assertSame(1, "1")` and `assertSame(1, 1.0)` are `E0401`. `assertTrue` takes a `bool`,
so `assertTrue(1)` is `E0401`.

`assertCount` checks the number of entries in an array.

`assertFalse`, `assertNotNull`, `assertNotSame` and `assertNotEquals` check the opposite of
`assertTrue`, `assertNull`, `assertSame` and `assertEquals`.

`assertGreaterThan`, `assertGreaterThanOrEqual`, `assertLessThan` and `assertLessThanOrEqual` compare
two values as `>`, `>=`, `<` and `<=` do. These operators do not work on strings, so a call with two
strings does not compile.

`assertContainsText` passes when a string contains another string. `assertNotContainsText` passes
when it does not. For both, `A` and `a` are different characters. An empty search string fails both.

`assertHasText` passes when a string has at least one character that is not whitespace.
`assertNoText` passes for `null`, for an empty string and for a string of only whitespace.

These four text assertions accept a `tainted` string, which is text from outside the program. A
`secret` string, such as a password, is the compile error `E0401`. The message of a failed assertion
would show it.

The other assertions that show a value do not take a `secret` value either. This is the compile error
`E0724`. To compare two secrets, write `Core\Test::assertTrue($a == $b)`. `assertNotNull` and
`assertCount` accept a `secret` value, because their messages do not show it.

`assertCalled` and `assertNeverCalled` show the arguments of the recorded calls. An argument for a
`secret` parameter is shown as `«redacted»`.

`assertThrows` passes when the function throws the class you name or a subclass of it. Its message
names the class that was thrown instead, or says that the function returned. `assertDoesNotThrow`
fails with the message of the error the function threw.

An assertion that fails inside the function you give `assertThrows` still makes the test fail. To
test that an assertion fails, use `Core\Test::expectFailure`. It passes when an assertion inside the
function failed, and that failure does not count against the test. It fails when no assertion
inside the function failed.

A failing assertion throws, so the lines after it in the test do not run. If the test catches the
`Core\Test\Failure`, the next lines run. The report then lists every failed assertion.

`Core\Test\Failure` is a `Throwable`. It is not a `RuntimeError` and not a `LogicError`.

Under `nvs run`, an assertion that fails throws the same `Core\Test\Failure`. If nothing catches it,
the program ends with exit status `1`.

`Core\Test::advance` is not an assertion. `#[Test(at: ...)]` starts a test at a fixed time, and
`advance` moves that time forward.
