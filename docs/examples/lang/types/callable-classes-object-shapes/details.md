A string is never a `callable`. `callable $f = "strlen";` is the error `E0418`. Write a method
reference such as `Core\Str::length` instead.

A plain `callable` does not say which parameters it takes, so each call of it is checked while the
program runs. If a parameter has the type `callable(int): string`, the function you give it must take an
`int` and return a `string`. A function with other types is the error `E0401`. A variable of the plain type
`callable` is `E0401` there too, so test it first with `$f is callable(int): string`. You can also call
a plain `callable` directly. If the arguments do not fit the function, the call throws a `LogicError`.

Any class instance can be assigned to an `object` variable. You can read a property through it by
name, and the result is `mixed`. A property the object does not have throws a `RuntimeError`.
`$o is Cell` tests the class, and `$o as Cell` converts to it. If the object is another class, `as`
throws a `RuntimeError`. `as ?Cell` is the error `E0473`, so use `is` to test first.

A `class<T>` variable contains a class and no object of it. This value is a class reference. `T` is a
class or an interface. A `class<Animal>` can contain `Animal` and every class that extends it. When `T`
is an interface, the variable can contain every class that implements it. A `class<Dog>` can be
assigned to a `class<Animal>`. Two class references are equal when they are the same class.

There are two ways to get a class reference. Where a `class<T>` is expected, `Dog::class` is a class
reference. That place can be a variable, a parameter, a return value or a default value.
`self::class`, `parent::class`, `static::class` and `$obj::class` work the same way. The compiler
checks the class. A class that is not `T` and does not extend or implement `T` is the error
`E0708`. Everywhere else, `Dog::class` is a `string`, the class name.

The other way is `as class<T>`, for a class name in a string. A class name in quotes is checked when
the program compiles. A name in a variable is checked when the program runs. A wrong name throws a
`RuntimeError`, and `as ?class<T>` gives `null` for it. A `string` where a `class<T>` is expected
does not compile. The error message shows how to write the `as`. `$cls as string` gives the class
name.

You can use a class reference in place of a class name in three ways: `new $cls()`, `$cls::f()` and
`$x is $cls`. A `string` in any of the three is the error `E0496`. Comparing a `string` with a `class<T>` is the error `E0466`.

You can put a class reference in a `mixed` variable or in an array, and it is still a class
reference. It is not a string. `==`, `Core\Arr::contains` and `Core\Test::assertSame` compare it by
its class, and it is never equal to the string `"Dog"`. `Core\Reflect::typeOf` returns `Class` for
it. `$cls as ?string` gives `null` when the `?class<T>` variable is `null`.

JSON, a log line and a test failure message write the class name. `Core\Cache`, the session,
`Core\Queue` and a database parameter store a value outside the running program. They cannot store a
class reference, and they throw a `LogicError` for it. Convert it with `as string` first.

A shape is a type that lists the fields of an object and the type of each one, such as
`{ x: int, y: int }`. A shape cannot be written in front of a variable, because a `{` at the start of a
statement opens a block. `{ x: int } $p = …;` is the error `E0134`. Name the shape with `type` first.

A value assigned to a shape needs every field of the shape, and each field must have the type that the
shape lists. A missing field or a field of another type is the error `E0401`. An anonymous object is an
object written as `{ x: 5, y: 6 }`. You can assign a new value to one of its fields. Adding a field it does not have throws a `RuntimeError`.

`as Point` checks the type of each field too. `{ x: 5, y: "six" } as Point` throws a `RuntimeError`,
and `as ?Point` gives `null` for it.

A `///` comment above a field of a shape describes that field. The editor shows the text when you
type the field's name in an object for that shape, or point at it.
