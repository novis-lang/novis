In `Core\Program::classes<T>()`, `T` can be an interface or a class. When `T` is a class that is not
`abstract`, `T` itself is in the list. A class that implements an interface which extends `T` is in
the list too. The test for each class is the same as `$object is T`. `classes()` with no type in
angle brackets returns every class, and `create()` then returns an `object`.

`T` must be an interface or a class that your program declares. For any other type, the call is the
error `E0743`. Examples are an enum, `{ name: string }`, `int`, `mixed` and `object`. An interface
with a type in angle brackets, such as `Iterator<int>`, is `E0743` too. A name that nothing declares
is `E0303`.

The filters are:

- `hasMethod: 'render'`: the class has a method with this name. An inherited method counts, and so
  does a `static` or a `private` method.
- `declares: 'render'`: the class itself declares a method with this name. An inherited method does
  not count.
- `withAttribute: Route::class`: the attribute is written on the class, on one of its methods or on
  one of its properties. A promoted constructor parameter (one that also declares a property,
  such as `public string $name`) is a property. An inherited method or
  property counts. An attribute on a parent class does not count. A name that is not an attribute
  declaration is `E1008`. An attribute that can never be written on a class, a method or a property
  is `E1029`.
- `inNamespace: 'App\Admin'`: the full class name starts with this namespace. The test uses whole
  parts of the name, so `App\Admin` finds `App\Admin\Page` but not `App\AdminTools\Page`.
- `alsoIs: [Auditable::class]`: the class is also each of these interfaces or classes. The row's type
  is still `T`.

Each filter value must be written directly in the call: a string in quotes, an `X::class`, or an
array of `X::class`. A variable, an empty string and an empty array are `E1027`.

`$class->matches` exists only with `withAttribute`. Reading it on any other row is `E1028`. Each entry
has `member`, `target` and `attribute`. `target` is `'class'`, `'method'` or `'property'`, and
`member` is the method or property name, or `''` for the class itself. `attribute` has the values
written in the attribute.

`create()` takes no arguments unless you write a second type argument. The second type argument is
a function type that returns `T`: `classes<Tab, callable(Db): Tab>()` gives `$class->create($db)`. Novis checks every
listed constructor against these arguments, as a written `new` is checked. A constructor that cannot
take them is `E0839`, and the message names the class. A second type argument that is not a function
type returning `T` is `E0838`. Without the second type argument, a class whose constructor needs an
argument is `E0744` at each `create()` call. A query that never calls `create()` may list such a
class.

Each call to `create()` runs the constructor again, so two calls give two different objects.

The list is sorted by the full class name, which includes the namespace. So `Alpha\Zebra` comes
before `Middle`, and `Middle` before `Zed\Apple`. The list has the classes of the entry file and of
every file it requires. It also has the classes under each `autoload` folder with `discoverable:
true`, even when no code names those classes or their files. A class under a folder without
`discoverable` is not in the list. A `#[TestOnly]` class is never in the list, not even under `nvs
test`.
