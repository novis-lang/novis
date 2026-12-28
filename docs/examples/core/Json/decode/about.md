Reads a JSON text and returns the value it contains.

A JSON object becomes an array with string keys, and a JSON array becomes a list. A JSON number
becomes an `int`, or a `float` when it has a fraction or an exponent. A JSON string becomes a `string`.
`true` and `false` become a `bool`, and `null` becomes `null`. The result has the type `mixed`, so you convert each
part with `as` before you use it, for example `$person["name"] as string`.

If the text is not valid JSON, `decode` throws a `ParseError`. It also throws one when an object has
the same key twice, or when a whole number is too large or too small for `int`. The `maximumDepth`
option limits how deep the document may be nested. The default is 512 levels, and a deeper document
throws a `ParseError`. `decode` never returns `null` to report an error.

**Good to know:** if you know the structure of the document in advance, use `Core\Json::decodeAs`.
It reads the document into a class or an object type such as `{name: string}`.

**The examples below** read the fields of one object, show three texts that throw a `ParseError`,
and add up the total of a shopping cart.
