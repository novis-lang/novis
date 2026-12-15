Creates a new object of the class that a row of `Core\Program::classes` lists.

`$class->create()` runs the constructor of the row's class, as `new` does, and returns the new object.
Each call creates a new object. In `Core\Program::classes<Plugin>()`, the result has the type `Plugin`.

Without a second type argument, `create()` takes no arguments. The second type argument is the type
of `create`: `Core\Program::classes<Tab, callable(Db, User): Tab>()` gives `$class->create($db, $user)`.
A constructor may have more parameters, if each one has a default value. Those parameters get their
default values.

Novis checks every listed constructor while it compiles your program. A constructor that cannot take
the arguments does not compile, and the message names the class. A `private` or `protected`
constructor does not compile either.

**Good to know:** a row is an ordinary value. You can pass it to a function, and `create()` there
still creates the row's class.

**The examples below** create one handler picked by its name, create only the plugins that are
switched on, and pass a row to a function that creates the object.
