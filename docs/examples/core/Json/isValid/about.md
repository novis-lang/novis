Checks whether a text is valid JSON and returns `true` or `false`.

`isValid` returns `true` when the text is a valid JSON document at the default depth of 512. It
returns `false` for text that is not JSON and for a document nested deeper than 512 levels. It also
returns `false` for a whole number too large or too small for `int`. An object with the same key
twice, such as `{"id": 1, "id": 2}`, gives `false` too. `isValid` never throws an error, so you do
not need a `try` block.

`isValid` reads the text and builds no values. It is faster than `decode` and uses less memory. So
it can return `true` for a document that is too large for `decode` to read within the memory limit.

When you need the value too, call only `Core\Json::decode`. It throws a `ParseError` for text that is
not valid JSON. This way the text is read once.

**The examples below** check a few short texts and the lines of a log file. The last one rejects a
request body that is not JSON.
