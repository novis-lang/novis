A method with `yield` in its body must return `Iterator<T>`. Any other return type is the error
`E0446`, for example `Iterable<T>`, `array<T>` or `void`. There is no type `Generator`, so that name is
the error `E0303`. A method that returns `Iterator<T>` but has no `yield` is an ordinary method. It
must return a value, or it is the error `E0739`.

`yield` works only in the body of the generator itself. A `yield` at the top level of a file, or in
an anonymous function, is the error `E0445`. This is also true for an anonymous function inside a
generator.

A static method and an instance method may each be a generator. The method `iterate()` of the interface
`Iterable<T>` may be one too. `foreach` calls `iterate()` when you loop over an object of the class.
Each loop gets a new generator, so you can loop over the same object many times.

`yield` is a statement and has no value. These forms are the error `E0448`:

- `int $x = yield 2;`, since nothing is sent back into a generator.
- `yield "a" => 1;`, since an `Iterator<T>` has no keys.
- `yield;` with no value.
- `yield from G::inner();`. Write `foreach (G::inner() as int $v) { yield $v; }` instead.

The value of a `yield` must have the type `T`. `yield "a";` in an `Iterator<int>` is the error
`E0401`.

`return;` ends the sequence early. `return 5;` is the error `E0447`, because a generator has no
return value.

A generator cannot take an `inout` parameter. That is the error `E0492`. The arguments are copied
when the method is called. A change to the caller's array after the call is not seen by the
generator.

`current()` called before the first `advance()`, or after `advance()` returned `false`, throws a
`LogicError`. Once the sequence has ended, every later `advance()` returns `false`.

A loop over a generator cannot have a key. `foreach (G::g() as string $k => int $v)` is the error
`E0444`.

A generator cannot be cloned. `clone G::g()` does not compile, with the error `E0858`. `clone` of a
generator in a variable throws a `LogicError` when the program runs.

A `finally` block around a `yield` runs when the body reaches its end. It also runs when the loop
stops early with `break`, before the code after the loop. The block also runs when Novis frees a
generator that has started. Novis frees a generator when its last variable gets a new value. When no
later line uses the variable, Novis can free the generator before the function ends. A generator that
never started runs nothing.

An error thrown in the body is thrown again at the `foreach` loop or the `advance()` call.
The values yielded before it have already been given to the loop. A `try` and `catch` inside the body
can catch the error, and the body can then go on yielding.

The body of a generator can loop over another generator with `foreach`. It can also loop over a new
call of the same generator method.

A `foreach` over a `mixed` variable is the error `E0443`, even when the value in it is a generator. Test
the type first. Inside `if ($m is Iterator<mixed>)`, the loop over `$m` works. The test is `true` for
every generator, such as an `Iterator<int>`.
