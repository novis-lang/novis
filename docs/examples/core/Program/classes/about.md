Returns every class of your program that matches a query.

`Core\Program::classes<T>()` returns one row for every class that implements or extends `T`. Without
`T`, the list has every class. Novis builds the list while it compiles your program, so reading it
costs almost nothing. The list is sorted by the full class name. An `abstract` class is never in it.

Each row has `$class->name`, the full class name, and `$class->create()`, which creates a new object
of the class.

Filters go in braces after the type, and a class must match all of them: `hasMethod`, `declares`,
`withAttribute`, `inNamespace` and `alsoIs`. Each value is written in the call itself. With
`withAttribute`, each row also has `matches`: every place the attribute is written, with its values.

**Good to know:** a class from an `autoload` folder is listed only when that folder has
`discoverable: true`.

**The examples below** list the plugins that have a `render` method, list the admin pages with
their routes, and create tabs with the arguments their constructors need.
