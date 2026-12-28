`Core\Json::decodeAs<User>($text)` reads a JSON object and returns a new instance of your class
`User`. Write `array<User>` to read a JSON array of objects.

The class needs the `#[Core\Json\Derive]` attribute, and each public property reads the key with the
same name. You can also use the class as a part of another type, such as `{user: User}` or
`array<User>`. It needs the attribute there too. The compiler checks this. A property with a default value is optional: with
`?string $city = null`, a missing `city` key gives `null`. The elements of an `array<?int>` property
may be `null`.

A property can also be a time value or a `Core\Uuid`, written as a JSON string. A date is its ISO
text, such as `"2026-05-14"`. A `DateTime` needs its time zone, as in
`"2026-05-14T08:30:00+02:00[Europe/Vienna]"`.

Text that is not valid JSON, or a missing or wrong field, throws a `ParseError`. An object with the
same key twice throws one too. The `issues` list of the error has one entry for each wrong field, and
at most 64 entries. The constructor of your class runs only
when all fields are correct.

**The examples below** read one object, show the error for two wrong fields, read a list of orders,
and read time values and an id.
