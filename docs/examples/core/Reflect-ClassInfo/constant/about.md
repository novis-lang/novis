Reads the value of a class constant when the constant's name is in a string.

`constant($name)` returns the value of the constant `$name`, including one the class inherits. It is
the same value a normal read such as `Report::COLUMNS` gives. The value can be a
`string`, a number, a `bool`, an array or an enum case. It can also be a class reference such as
`Foo::class`, or the value of another constant. The result has the type `mixed`, so
convert it with `as`.

A constant can be read only where a normal read of it would be allowed: a private constant cannot
be read from outside its class.

`constant` throws a `LogicError` for a name the class has no constant for, and for a constant whose
value is a calculation, such as `20 * 1024`. `ConstantInfo::hasValue` tells you whether a constant has a value to read. A constant you
may not read throws a `RuntimeError`. A constant declared `secret` is never returned, not even inside
its own class, because a `mixed` value cannot stay secret.
