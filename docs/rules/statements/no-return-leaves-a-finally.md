`return` inside `finally` does not compile. It would replace whatever the region was leaving with —
including a throw in flight, which would be discarded with no `catch` anywhere in the program, the
one way an exception could vanish without a handler. The diagnostic names the two rewrites: change
the result in a `catch`, or after the region.

`break` and `continue` whose target lies outside the `finally` are refused on the same grounds; a
loop wholly inside the block keeps both.

`yield` inside `finally` does not compile either (`E0255`). The block also runs with a throw in
flight and while an abandoned generator unwinds (`rule:iteration/generators`), and neither path can
suspend. PHP allows it.

**An error that leaves a `finally` keeps the one in flight.** A `throw` in the block, or a call in it
that throws, is not refused: the error it raises gets the error in flight as its `previous` when its
own `previous` is `null`. When its `previous` is already set, it leaves unchanged and the error in
flight is dropped, because one error has one `previous` and the program set it. A `try` written
inside the block catches first, so an error it handles changes nothing. A `finally` that completes
re-raises the error in flight unchanged.

**`Core\Script::finish()` wins over an error it meets in a `finally`.** The marker it raises is no
`Throwable` and has no `previous`, so the two cannot be chained. A `finally` that throws while a finish
is in flight does not stop the finish, and a `finally` that calls `finish()` ends the script although an
error is in flight. The error reaches no `catch`. It goes to the `[log] handler` or the log, so it does
not vanish. In the `finally` of an abandoned generator it goes to the log alone.

**A `return` gives the value from before the block.** `try { return $s; } finally { $s = "b"; }` returns
what `$s` was at the `return`. The frame keeps its own reference to the value while the block runs, so a
write to `$s` frees nothing the caller gets, and a block that throws releases it. It costs one retain and
one release, only on a `return` of a variable with a `finally` still to run.

Whether an override was a bug (usually) or intent is the author's call, so the diagnostic names both
rewrites and picks neither.

**Memory:** none. The checks run in the front end, and the chaining reuses the `previous` slot every
error already has.

**Latency:** two class tests, one field read and one null test, only on a throw out of a `finally`.

**Declined:**
- **A run-time deprecation warning, with the spelling still allowed.** The line can be refused where it
  is written, and a warning would only permit for a while code that is refused afterwards
  (`rule:expressions/no-keyword-logical-operators`).
- **Refusing a `throw` in a `finally`.** A direct `throw` could be refused where it is written, but a
  call in the block can throw too, and refusing every call there would leave a `finally` that cannot
  close a file. Chaining covers both with one behaviour.
- **An error that stops a finish.** Code after `finish()` would then run in the `catch`, which the
  member promises never happens.
- **Appending the error in flight to the end of the new error's chain.** It would keep both when
  `previous` is set, but it writes into an error the program built and may still hold elsewhere.
