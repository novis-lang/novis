Reads a form that a browser sent with `POST` into a class or a shape such as
`{ width: uint, height: uint }`. Write the type in the call: `Core\Request::formFieldsAs<SignUp>()`.
A class needs the `#[Core\Json\Derive]` attribute. Each public property reads the field with its
name.

The form comes from the client, so its text is `tainted` (from outside your program). Write each
string field as `tainted string`, also in a class or shape inside your type.

Every value in a form is text. A `uint` field converts it like the cast `$text as uint`. Form fields
that the type does not name are ignored.

The option `name` reads only the fields with this name before the brackets. With
`{ name: "address" }`, `address[city]=Paris` sets the field `city`. If the form has no such field,
`formFieldsAs` throws a `ParseError`.

It throws the same error if a field is missing or its value does not convert. The error's `issues`
list has a `path` and a `message` for each wrong field.

**The examples below** read a sign-up form, show the error for a wrong age, and read an order form.
