Returns every field of an attribute as an array. The keys are the field names, in the order they are
written, and each value is the value `field` returns for that name.

For an attribute written as `#[Cache(seconds: 600, shared: true)]`, `fields` returns
`['seconds' => 600, 'shared' => true]`. A value can also be a list, an anonymous object or an enum
case. `Core\Arr::keys` gives the names alone.

`field` throws a `LogicError` for a name the attribute does not have. When a field is optional,
check the keys of `fields` first. A framework can also compare the keys with the names it knows, to
find a setting that somebody typed wrong.

**Good to know:** the keys are `tainted`, like the keys of every `array<mixed>`. A `tainted` string
is treated as text from outside the program. `field` does not accept a `tainted` name, so read each
value from the array itself.
