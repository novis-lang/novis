An assertion diff is simultaneously output, a log line, a dump and a `Throwable` message — all four of
the things a `secret` value may not become (`rule:security/secret-sinks-refuse`). So a `Core\Test`
assertion that would print a `secret` argument does not compile (`E0724`). The check is static because
`secret` is erased at run time, where a `secret string` is plain text. `assertTrue($a == $b)` compares
two secrets and prints neither.

A `secret` **property** inside an object still compiles, since the class carries the mark at run time.
`assertEqualsDeep` compares it and `assertMatchesInline` renders it, and the **report is redacted,
always**, with no flag and no build mode that lifts it. The failure object's own diff is redacted too,
so catching the failure does not recover the value.

Separately and always, the reporter escapes control characters in every value it renders. A `tainted`
string is not confidential and may be shown, but a fixture full of terminal escapes must not be able
to rewrite the developer's terminal from inside a failure message.
