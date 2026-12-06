Checks whether two strings are equal, and can ignore upper and lower case.

`Core\Str::equals` returns `true` when the two strings are equal, and `false` otherwise. With no
option, it gives the same result as `$a == $b`.

`{ ignoreCase: true }` makes upper and lower case letters equal. The strings are compared as
`Core\Str::fold` changes them, so `"straße"` is equal to `"STRASSE"`. This is the option to use
when a person typed the text.

`{ ignoreCaseByLetter: true }` compares each letter in lower case, as `Core\Str::lower` changes
it. Here `"ß"` and `"SS"` are different. Use it when your program must give the same result as
another system that compares this way. You can not set both options to `true`.

`equals` makes no copy of either string, so it is faster than comparing two `Core\Str::lower`
results. A `secret` string (a password or a key) is not allowed here. Compare secrets with `==`.
It takes the same time for every value, so the time does not show the secret.

**The examples below** check a status typed in any case, compare a German street name in two ways
to write it, and keep `"ß"` and `"SS"` different.
