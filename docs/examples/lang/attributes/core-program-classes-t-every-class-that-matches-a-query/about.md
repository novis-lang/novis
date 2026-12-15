`Core\Program::classes<T>()` returns one row for every class in your program that is a `T`. `T` is an
interface or a class. Novis finds the classes while it compiles your program. Nothing is registered
while the program runs, and no list of classes is written anywhere. A class joins the list when it
implements or extends `T`. A class under an `autoload` folder joins it only when that folder has
`discoverable: true`.

Each row is a `Core\Program\FoundClass`. `$class->name` is the full class name, and
`$class->create()` creates a new object of the class. The array is sorted by the full class name. The
order is the same on every machine. An `abstract` class is not in the list.

You can add filters in braces after the type: `classes<Plugin>({ hasMethod: 'render' })`. A class
must match every filter. `hasMethod` and `declares` test for a method. `withAttribute` tests for an
attribute on the class, on a method or on a property. `inNamespace` tests the namespace, and `alsoIs`
tests for more interfaces or classes. Each filter value is written directly in the call.

With `withAttribute`, each row also has `matches`. It lists every place the attribute is written,
with the attribute's values.
