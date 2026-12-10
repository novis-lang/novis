`Core\Test::request()` sends a request to your program and returns its response. `jsonAs<T>()`
reads the body of that response as one JSON object, and returns a new instance of the class `T`.
The class needs the
`#[Core\Json\Derive]` attribute. Write `array<T>` to read a JSON array with one object for each
element. It works like `Core\Request::jsonAs`, which reads the body of a request.

If a field is missing or has the wrong type, `jsonAs` throws a `ParseError`. The error's `issues`
property is a list with one entry for each wrong field. Each entry has the `path` of the field and
a `message`. An empty body throws a `ParseError` too. The `maximumDepth`
option sets how deep the document may nest. The default is 512.

A `tainted string` is text that came from outside your program, and your code must check it before
use. `Core\Request::jsonAs` reads text from a client, so its class needs `tainted string`
properties. Here the body comes from your own program. So a property of `T` can be a plain
`string`.

Each call creates new objects.

**The examples below** show how to read a response into a class, how to read a list, and what
happens when a field has the wrong type.
