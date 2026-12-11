Returns the value of one field of an attribute, by the name of the field.

The value is the same value `Core\Attributes::get` gives for that field. It can be a `string`, an
`int`, a `float`, a `bool` or `null`. It can also be an array, an anonymous object or an enum case.
When the attribute uses a class constant, such as `Limits::MAX`, `field` returns the value of the
constant. `Foo::class` gives the class name as a `string`.
The return type is `mixed`, so you convert the result with `as` to the type you expect.

`field` throws a `LogicError` when the attribute has no field with that name. The keys of `fields`
are the names that exist.

**Good to know:** an array or an enum case from `field` is equal to the one `Core\Attributes::get`
gives, so `==` compares them. An anonymous object is a new object at each read, so compare its
properties one by one.
