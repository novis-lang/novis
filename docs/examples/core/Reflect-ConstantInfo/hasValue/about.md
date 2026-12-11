Tells you whether `Core\Reflect\ClassInfo::constant` can return the value of a class constant.

`hasValue()` returns `true` when the value is written in the declaration as a literal, an array, an
enum case, a class or another constant. It returns `false` when the value is a calculation, such as
`20 * 1024`. For such a constant, `constant` throws a `LogicError`, because it has no value to
return.

`hasValue()` does not check who may read the constant. It returns `true` for a private constant
with an `int` value, and `constant` can still throw a `RuntimeError` outside the class. `isPublic`
is the check for that.

**The examples below** show which kinds of constant have a value, and what happens when you read
one that has none. The last one prints the public settings of a class, and one of them is a
calculation.
