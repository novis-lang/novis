Reads the query string of the request into a class or a shape such as `{ min: uint, max: uint }`.
The query string is the part after the `?`, such as `q=shoes&page=2`. Write the type in the call:
`Core\Request::queryParametersAs<Search>()`. A class needs the `#[Core\Json\Derive]` attribute. Each
public property reads the parameter with its name.

The address comes from the client, so its text is `tainted` (from outside your program). Write each
string field as `tainted string`, also in a class or shape inside your type.

Every value in a query string is text. A `uint` field converts it like the cast `$text as uint`.
Other parameters are ignored.

The option `name` reads only the parameters with this name before the brackets. With
`{ name: "price" }`, `price[min]=10` sets the field `min`. If the query string has no such
parameter, `queryParametersAs` throws a `ParseError`.

It throws the same error if a field is missing or its value does not convert. The error's `issues`
list has a `path` and a `message` for each wrong field.

**The examples below** read a search, show an error, and filter products by price.
