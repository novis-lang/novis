Builds the link to one of your routes. You give `Core\Router::url` the method that has the
`#[Route]`, without `()`, such as `Articles::show`, and an array of values. A capture is a part of
the route's path in braces, such as `{id}` in `/articles/{id}`. Each value fills the capture with
the same name. The other values become the query string. The result is a string such as
`/articles/42?page=2`.

Every value is percent-encoded, so a visitor's text cannot change where the link goes. When you
write the method directly in the call, the compiler checks its `#[Route]` and the type of each
value.

The method can also be a variable, such as an item of an `array<callable>` menu. Then `url` checks
the call when it runs. It throws a `RuntimeError` for a method without a `#[Route]`, or a value that
does not fit its capture. So does a key that is no capture and no `#[Query]` parameter.

The method can belong to another module, which is another program on the same server. Then the
`autoload` line for the folder of that module needs the option `links: true`.

The examples show captures, query values, a menu and a link to another module.
