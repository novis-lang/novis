Returns every class of your program that matches a query.

`Core\Program::classes<T>()` returns an array with one row for every class that implements or extends
`T`. Without `T`, the array has every class. Novis builds the array while it compiles your program,
so reading it does not allocate memory. It is sorted by the full class name. An `abstract` class is
never in it.

A row is an object. `$class->name` is the full class name, and `$class->create()` creates a new
object of the class.

Filters go in braces after the type, and a class must match all of them: `hasMethod`, `declares`,
`withAttribute`, `inNamespace` and `alsoIs`. Each filter value must be written in the call, such as
`'render'` or `Route::class`. A variable is not allowed. With `withAttribute`, each row also has
`matches`. It lists every place the attribute is written, with its values.

A class from a folder that `autoload` loads is in the list only when that folder has
`discoverable: true`.

**The examples below** list the plugins that have a `render` method, list the admin pages with
their routes, and create tabs with the arguments their constructors need.
