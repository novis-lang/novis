Reads the query string of the request into a class or a shape that you write. The query string is
the part of the address after the `?`, such as `q=shoes&page=2`. A shape is an object type without a
class, such as `{ min: uint, max: uint }`. You write the type between `<` and `>`:
`Core\Request::queryParametersAs<Search>()`. A class needs the `#[Core\Json\Derive]` attribute, and
each public property reads the parameter with the same name.

The address comes from the client, so every string field must be `tainted string`. `tainted` means
that the value comes from outside your program. This also applies to a class inside a shape or an
array, however deep it is.

Every value in a query string is text. A field of another type, such as `uint`, converts the text
the same way `as` does. Parameters that the type does not name are ignored.

The option `name` reads only the parameters that have this name before the brackets. For
`price[min]=10`, you write `{ name: "price" }`, and the field `min` gets `10`. If the query
string has no such parameter, `queryParametersAs` throws a `ParseError`. This happens even when every
field is optional.

If a field is missing or its value does not convert, `queryParametersAs` throws a `ParseError`. Its
`issues` list has a `path` and a `tainted string` `message` for each wrong field.

**The examples below** read a search into a class and show the error for a wrong page number. The
last one filters a product list by a price range.
