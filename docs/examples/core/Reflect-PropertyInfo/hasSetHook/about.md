Tells you whether the property has a `set` hook.

`hasSetHook()` returns `true` for a property that declares a `set` hook. It returns `false` for
every other property. A property that a class inherits from its parent class returns `true` when the
parent class declares a `set` hook for it.

A `set` hook runs each time a program writes the property. `Core\Reflect\ClassInfo::set` runs it
too. The hook can check the new value or change it before it is stored. So the stored value can be
different from the value you wrote.

**The examples below** print which properties of a class have a `set` hook, show a hook from a
parent class, and fill a form and print the value that each hook stored.
