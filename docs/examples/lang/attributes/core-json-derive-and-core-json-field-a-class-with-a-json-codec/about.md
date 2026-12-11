`#[Core\Json\Derive]` on a class gives it a JSON encoder and a JSON decoder. `Core\Json::encode` then
accepts its instances, and `Core\Json::decodeAs` builds one from JSON text.

The keys of the document are the class's properties, in the order they are written. A subclass
also has the properties of its parent classes, and they come first. A decode calls your constructor.
So each property needs a constructor parameter with the same name and type. A class with its own
`fromJson` method gets only the encoder. Its constructor can have any parameters.
`#[Core\Json\Field]` renames one property's key or leaves it out.

A property can have a set of allowed values, such as `"draft"|"live"`. A `mixed` property takes any
JSON value. The elements of an `array<?int>` property may be `null`. A `Core\Uuid` or a `Core\Time`
value is written as a JSON string.

A decode checks the whole document before it builds anything. If a field is missing or has the
wrong type, the decode throws a `ParseError` that lists every bad field.

The examples show an encode, a renamed key, a request body, each check of a decode, each kind of
property and a class with its own `fromJson`.
