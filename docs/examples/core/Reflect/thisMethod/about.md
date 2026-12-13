Returns the name of the method that contains the call.

The compiler writes the name in place of the call. When the program runs, the call does no work.
In the method `save` of the class `Shop\Cart`, the result is `save`. In a constructor, the result is
`constructor`. Inside an anonymous function, the result is the name of the method that contains the
function.

For the class name too, write `self::class . '::' . Core\Reflect::thisMethod()`. This gives
`Shop\Cart::save`.

**Good to know:** the call compiles only inside the body of a method. Code outside a class, a
constant's value, a property's default value, an attribute's arguments and a property hook (the
`get` or `set` code of a property) do not compile with it. You also cannot store
`Core\Reflect::thisMethod` in a variable and call it later.

**The examples below** print a log line that names its method, get the name from an anonymous
function, and build the full name with `self::class`.
