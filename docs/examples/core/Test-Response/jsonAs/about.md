`Core\Test::request()` sends a request to your program and returns its response. `jsonAs<T>()`
reads the body of that response as one JSON object, and returns a new instance of the class `T`.
The class needs the `#[Core\Json\Derive]` attribute, which lets Novis convert it to JSON and back. If
the body is a JSON array of objects, write `jsonAs<array<T>>()`. `Core\Request::jsonAs` does the same for the body of a request.

If a field is missing or has the wrong type, `jsonAs` throws a `ParseError`. The error's `issues`
property has one entry for each wrong field, with the `path` of the field and a `message`. An empty
body throws a `ParseError` too. If the body is not valid UTF-8 text, such as an image, `jsonAs`
throws a `RuntimeError`.

The `maximumDepth` option sets how deep the document may nest. The default is 512, and the value
must be from 1 to 1024. Any other value throws a `LogicError`.

A `tainted string` is text from outside your program, which your code must check before use.
`Core\Request::jsonAs` reads text from a client, so a class for it needs `tainted string` properties.
Here the body comes from your own program, so a property of `T` can be a plain `string`.

**The examples below** show how to read a response into a class, and how to read a list. The last
one shows what happens when a field has the wrong type.
