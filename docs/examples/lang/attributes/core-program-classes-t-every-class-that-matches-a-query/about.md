`Core\Program::classes<T>()` returns one row for every class in your program that implements or
extends `T`. `T` is an interface or a class of your program. Any other type does not compile. Novis
finds the classes while it compiles your program. A class in an `autoload` folder is in the list
only when that `autoload` call has the option `discoverable: true`. An `abstract` class is never in
the list.

Each row is a `Core\Program\FoundClass`. `$class->name` is the full class name, and
`$class->create()` creates a new object of the class. The array is sorted by the full class name.

You can add filters in braces after the type: `classes<Plugin>({ hasMethod: 'render' })`. A class
must match every filter. `hasMethod` and `declares` test for a method. `withAttribute` tests for an
attribute on the class, on a method or on a property. `inNamespace` tests the namespace. `alsoIs`
lists more interfaces or classes that the class must implement or extend. Write each filter value
directly in the call, such as `'render'`. A variable is not allowed.

With `withAttribute`, each row also has `matches`. It lists every place the attribute is written,
with the attribute's values.
