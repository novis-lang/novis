`Core\Program::classes<T>()` returns one row for every class in your program that is a `T`. `T` is an
interface or a class of your program, with no type arguments. `Iterator<int>` is `E0743`. Novis finds the classes while it compiles your program. A class joins the list when it
implements or extends `T`. A class under an `autoload` folder joins it only when that
`autoload` call has the option `discoverable: true`.

Each row is a `Core\Program\FoundClass`. `$class->name` is the full class name, and
`$class->create()` creates a new object of the class. The array is sorted by the full class name. An `abstract` class is not in the list.

You can add filters in braces after the type: `classes<Plugin>({ hasMethod: 'render' })`. A class
must match every filter. `hasMethod` and `declares` test for a method. `withAttribute` tests for an
attribute on the class, on a method or on a property. `inNamespace` tests the namespace. `alsoIs`
is a list of more interfaces or classes, and the class must implement or extend all of them. Each filter value must be
written in the call, such as `'render'`. A variable is not allowed.

With `withAttribute`, each row also has `matches`. It lists every place the attribute is written,
with the attribute's values.
