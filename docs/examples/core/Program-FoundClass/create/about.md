Creates a new object of the class that a row of `Core\Program::classes` lists.

`$class->create()` runs the constructor of the row's class, as `new` does, and returns the new object.
Each call creates a new object. The result has the type `T` of the query.

Without a second type argument, `create()` takes no arguments. With one, `create` takes the arguments
of that function type: `Core\Program::classes<Tab, callable(Db, User): Tab>()` gives
`$class->create($db, $user)`. A parameter with a default value that the function type does not list
gets its default value.

Novis checks every listed constructor while it compiles your program. A constructor that cannot take
the arguments does not compile, and the message names the class. A `private` or `protected`
constructor does not compile either.

**Good to know:** a row is an ordinary value. You can pass it to a function, and `create()` there
still creates the row's class.

**The examples below** create one handler picked by its name, create only the plugins that are
switched on, and pass a row to a function that creates the object.
