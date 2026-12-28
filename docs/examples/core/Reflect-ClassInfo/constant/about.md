Reads the value of a class constant when the constant's name is in a string.

`constant($name)` returns the value of the constant `$name`, including one the class inherits. It is
the same value a normal read such as `Report::COLUMNS` gives. The result has the type `mixed`, so
convert it with `as`.

A constant can be read only where a normal read of it would be allowed: a private constant cannot
be read from outside its class.

`constant` throws a `LogicError` for a name the class has no constant for, and for a constant whose
value is a calculation, such as `20 * 1024`. `ConstantInfo::hasValue` tells you whether a constant
has a value to read. A constant you may not read throws a `RuntimeError`.

A `secret` value is a value your program must keep hidden, such as a password. A constant with
`secret` in its type always throws a `RuntimeError`, even inside its own class. The reason is that
the `mixed` result cannot be `secret`. A constant of the type `array<secret string>` throws too.
