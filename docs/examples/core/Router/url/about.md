Builds the link to one of your routes. You give `Core\Router::url` the method that has the
`#[Route]`, written without `()`, such as `Articles::show`, and an array of values. A capture is a
part of the route's path in braces, such as `{id}` in `/articles/{id}`. Each value fills the capture
with the same name. The other values become the query string. The result is a string such as
`/articles/42?page=2`.

Every value is percent-encoded, so a visitor's text cannot change where the link goes. When you
write the method directly in the call, the compiler checks that it has a `#[Route]`. It also checks
the type of each value. The method can also belong to another module, which is another program on
the same server. Then the `autoload` line for the folder of that module needs the option `links:
true`.

The method can also be a variable, such as an item of an `array<callable>` menu. For an instance
method, write `$shop->order(...)`. With a variable, `url` checks the call when it runs. It throws a
`RuntimeError` in each of these cases:

- The variable is not a method with a `#[Route]`.
- A key in the array is not a capture or a `#[Query]` parameter of the route.
- The route does not match the value of a capture, such as `abc` for a `uint` capture.

A `bool` is written `1` or `0`, and a date as its ISO text. An object of a class that implements the
interface `Parses` is written as the text its `format` method returns. A `null` query value is left
out.

When a path changes, you change only the `#[Route]`, and every link follows it.

The examples show captures, query values, a menu and a link to another module.
