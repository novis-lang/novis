`Core\Test::request()` sends a request to your program and returns its response. `jsonAs<T>()` reads
the body of that response as one JSON object, and returns a new instance of the class `T`. The class
needs the `#[Core\Json\Derive]` attribute. If the body is a JSON array of objects, write
`jsonAs<array<T>>()`.

If a field is missing or has the wrong type, `jsonAs` throws a `ParseError`. The error's `issues`
property has one entry for each wrong field, with the `path` of the field and a `message`. An empty
body throws a `ParseError` too. If the body is not valid UTF-8 text, such as an image, `jsonAs`
throws a `RuntimeError`.

The body comes from your own program, so a property of `T` can be a plain `string`.
`Core\Request::jsonAs` is different. It reads text from a client, so a class for it needs
`tainted string` properties. `tainted` means that the text comes from outside your program.

The option `maximumDepth` limits how deep the document may nest. The default is 512.

**The examples below** read a response into a class, read a list, and show the error for a field
with the wrong type.
