You can write `tainted`, `secret` or both, in the order `secret tainted string`. They go before
`string` and `bytes`, and `secret` also goes before `mixed`. `tainted int` and
`tainted secret string` are syntax errors (`E0102`). You can use them on a parameter, a local
variable, a property and a return type. The compiler checks both words, so they do not make the
program slower.

`array<tainted string, int>` is an array of numbers whose keys come from outside your program. A loop
over it gives each key as a `tainted string`.

A tainted string stays tainted through `.` and interpolation. It also stays tainted through every
`Core` method that returns text built from it, such as `Core\Str::upper`, `trim` and `split`. A method that
returns a count or a `bool`, such as `Core\Str::length` or `contains`, returns a plain value.

Some `Core` parameters do not take a tainted string. Examples are a regular expression, a
`Core\Str::format` template, a `Core\Bytes::pack` format and a date pattern. The compiler gives the
error `E0401` for such a call. `string $plain = $input;` is `E0401` too when `$input` is tainted.

For a tainted string, `as int`, `as uint`, `as float` and `as bool` give a plain value. A conversion to
an enum does too. For a secret string, each of these is `E0894`. Write `Core\Secret::reveal($value, "reason")
as int` instead. `as string` and `as bytes` keep `tainted` and `secret`, so
`string $s = $input as string;` is `E0401`. A type test keeps them too: after `$x is string`, a
`?tainted string` is a `tainted string`. Two methods give a plain string that is safe in one place:
`Core\Regex::quote` for a pattern and `Core\Uri::encodeComponent` for a link.

A secret string stays secret through `.` and interpolation, separately from `tainted`. These do not
compile with a secret value. `echo` and `print` are `E0790`, also for `echo "Bearer {$token}"`.
In an error message, it is `E0422`. `Core\Debug::dump` and `Core\Debug::render` are `E0724`, and
`Core\Json::encode` is `E0791`. A `Core` parameter of type `string` or `bytes` does not accept a secret
value: that is `E0401`. A parameter of type `tainted string` does not accept one either, so
`Core\Str::length($token)` does not compile.

A `Core\Test` assertion that shows the value in its message is `E0724`, such as
`Core\Test::assertSame($token, "a")`. Write `Core\Test::assertTrue($token == "a")` instead.

You can compare a secret with `==`, because the result is only `true` or `false`. The other side can
be a secret or a plain string.

A declared `array<secret string>` keeps `secret`, so `Core\Json::encode` of it is `E0791`. An array
that you write directly in the call is `E0791` too, such as `Core\Json::encode(["token" => $token])`.

A secret value can be in a `mixed` variable only when you write `secret mixed`.
`mixed $m = $token;` is `E0401`. A value read from `secret mixed` is secret, and `as string` gives a
`secret tainted string`. A secret value is never an array key, in any array. `$a[$token] = 1;` is
`E0896`, because `Core\Arr::keys` and `foreach` return the keys as plain text. Store the secret as the
value of the entry instead.

A secret or tainted value is not allowed where the compiler does not know the type that receives it.
In these places, a `mixed` value counts as tainted too. Each of these is `E0895`:

- An argument of a `callable` with no parameter types. Write the types, such as
  `callable(secret string): void`.
- An argument of a method call on a `mixed` value.
- A value you assign to a property of a `mixed` or an `object` value. For this and for the method call,
  test the class first with `$x is ClassName`.
- A value you give to `set`, `call` or `construct` of `Core\Reflect\ClassInfo`.

`Core\Secret::reveal($value, $reason)` gives a plain string, and `Core\Secret::revealBytes` gives
plain `bytes`. It removes only `secret`. For a `secret tainted string`, the result is a
`tainted string`.
