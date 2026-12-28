Reads a form that a browser sent with `POST` into a class or a shape that you write. A shape is an
object type without a class, such as `{ width: uint, height: uint }`. You write the type
between `<` and `>`: `Core\Request::formFieldsAs<SignUp>()`. A class needs the `#[Core\Json\Derive]`
attribute, and each public property reads the form field with the same name.

The form comes from the client, so every string field must be `tainted string`. `tainted` means that
the value comes from outside your program. This also applies to a class inside a shape or an array,
however deep it is.

Every value in a form is text. A field of another type, such as `uint`, converts the text the same
way `as` does. Form fields that the type does not name are ignored. `formFieldsAs` reads both kinds
of form: `application/x-www-form-urlencoded` and `multipart/form-data`.

The option `name` reads only the fields that have this name before the brackets. For
`address[city]=Paris`, you write `{ name: "address" }`, and the field `city` gets `Paris`. If the
form has no such field, `formFieldsAs` throws a `ParseError`. This happens even when every field is
optional.

If a field is missing or its value does not convert, `formFieldsAs` throws a `ParseError`. Its
`issues` list has a `path` and a `tainted string` `message` for each wrong field.

**The examples below** read a sign-up form into a class and show the error for a wrong age. The
last one reads the lines of an order form into a list.
