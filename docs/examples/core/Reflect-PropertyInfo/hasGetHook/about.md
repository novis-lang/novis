Tells you whether the property has a `get` hook.

`hasGetHook()` returns `true` for a property that declares a `get` hook. It returns `false` for
every other property. A property that a class inherits from its parent class returns `true` when the
parent class declares a `get` hook for it.

A `get` hook runs each time a program reads the property. `Core\Reflect\ClassInfo::get` runs it
too. So the value you read can be different from the value that is stored. Checking `hasGetHook()`
tells you which values come from a hook.

**The examples below** print which properties of a class have a `get` hook, show a hook from a
parent class, and print every value of an object with a label on each value that a hook returns.
