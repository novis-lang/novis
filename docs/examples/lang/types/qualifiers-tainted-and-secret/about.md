`tainted` and `secret` are two words you can write before `string` or `bytes`. `tainted string` is
text from outside your program, such as a form field. `secret string` is a confidential value, such
as a password or an API key.

A string built from such a value with `.` or interpolation is tainted or secret too. When you pass
tainted text to a `Core` method such as `Core\Str::upper`, the text it returns is tainted too. A method
that reads from outside your program, such as from a request or a database, also returns tainted
text. The return type in the method's documentation shows it. The compiler checks both words, so they
do not make the program slower.

The keys of an array can come from outside too. `array<tainted string, int>` is an array of numbers
with such keys, and a loop over it gives each key as a `tainted string`.

You cannot use a tainted string as a regular expression or a format template, or assign it to a plain
`string` variable. The error
names the method that makes the value safe there, such as `Core\IO::within` for a path. You cannot use a
secret value in `echo`, an error message, a debug dump or `Core\Json::encode`. Such code does not
compile.

`secret` can also go before `mixed`. To get a plain string from a secret one, call
`Core\Secret::reveal($value, "reason")`. For `bytes`, call `Core\Secret::revealBytes`.

Examples 04 to 07 show each kind of mistake, and none of them compiles. Example 09 shows an array
with keys from outside.
