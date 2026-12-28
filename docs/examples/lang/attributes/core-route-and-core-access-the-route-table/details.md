Novis collects every route into one table at compile time. A capture is a part of the path in braces,
such as `{id}` in `/users/{id}`. It takes the text at that place of the address, and gives it to the
parameter with the same name. A segment is the text between two `/`. `{name?}` matches one segment or
none, and `{name...}` matches all segments that are left.

Each code on this page, such as `E0750`, is a compile error.

`Core\Router::url` builds the link to a route. It needs a method reference. This is the class and the
method without parentheses, such as `Shop::show`. An unknown method, a method with no route or a
missing capture is a compile error. The server matches each request to a route before your program
runs. A program can read the match, a `Core\Router\Match` object, with `Core\Request::route()`.
`Core\Router::match` finds the route for a path that you give it.

`#[Core\Access(allow: ...)]` says who may use a route. `Core\Router::dispatch` calls the method of the
matched route. It takes an object of a class that implements `Core\Router\Gate`. The class has
three methods. `allows` returns whether the visitor may use the route. `refused` runs when the route
method cannot run, and its first argument is the reason, a case of `Core\Router\Refusal`. `failed`
runs when the route method throws an error.

A parameter with `#[Core\Query]` gets its value from the query string. In `/list?page=2`, the key
`page` has the value `2` for the parameter `$page`. A query parameter written `?uint $page = null` is
optional. When the key is missing, the parameter is `null`. When the key is there, its value converts
to a `uint`, and a bad value is a `400`. This works for every type that a query parameter can have,
such as a class that implements `Parses`.

A `bool` query value is `1` for `true` and `0` for `false`. Any other text, such as `true` or `on`,
is a `400`. A checkbox in a form sends `on`, so give it `value="1"`.

A capture or a query value may be a `Core\Time\Date`, `TimeOfDay` or `Instant`. A `#[Core\Query]`
value may also be a `Core\Time\DateTime`. Each is read from the text its `toIso` method writes, such
as `2026-01-05`, `08:30:00` or `2026-01-05T07:30:00Z`. An `Instant` needs `Z` or an offset such as
`+01:00`. A `DateTime` needs its zone in brackets, such as `2026-01-05T14:00:00+01:00[Europe/Vienna]`.
For a `DateTime`, the offset `+01:00` may be left out. A `DateTime` path capture is `E0752`. The zone
name has a `/`, which a path can only carry as `%2F`, and the server does not accept `%2F` in a path.
Use an `Instant` in the path instead.

A time value in the path must be written without percent-encoding. `/at/08:30` matches a `TimeOfDay`
capture, and `/at/08%3A30` does not. A capture that does not convert is a `404`, and a query value
that does not convert is a `400`. A capture of a class that implements `Parses` is different. If its
`parse` method throws an error, the request is a `400`.

In a query string, a `+` means a space. So `?from=2026-01-05T07:30:00+01:00` is a `400`. Write the `+`
as `%2B`, or build the link with `Core\Router::url`.

`Core\Router::url` writes a time value as its ISO text. In the path the text is not encoded. In the
query string, `:`, `+`, `/` and the brackets are percent-encoded, and the route reads that link.

A path must start with `/`, or it is `E0750`. A `{name?}` or `{name...}` capture that is not the last
segment is `E0750` too. A route with no `method:` is `E0747`, and a `method:` that is not a case of
`Core\Http\Method` is `E0401`.

Two routes with the same path and the same HTTP method are `E0748`. This is true when they are in two
classes, and when their captures only have different names, such as `/users/{id}` and
`/users/{key}`. One method may have several `#[Core\Route]` lines, one for each HTTP method. They
must all have the same path. Two different paths on one method are `E0891`.

A capture parameter may be a `tainted string`, `int`, `uint`, `decimal` or an enum. It may also be a
set of allowed values such as `"en"|"de"`, or a `Core\Time\Date`, `TimeOfDay` or `Instant`. A class
that implements `Parses`, such as `Core\Uuid`, works too. The text comes from the visitor, so a
plain `string` is `E0752`. `nvs check --fix` adds the word `tainted` for you.

A capture with no parameter of the same name is `E0751`. A `float` parameter is `E0752`, and so is a
`{name...}` parameter that is not a `tainted string`. A `{name?}` parameter with no default value is `E0753`.
A `#[Core\Query]` parameter takes the same types as a capture. It may also be `?T $x = null` for
any of those types `T`. A `?T` with no default, or with a default that is not `null`, is `E0752`.
A `bool` path capture does not compile, but a `bool` query value does. `#[Core\Query]` on a method
with no route is `E0765`.

For a `#[Core\Query]` parameter, `Core\Router::dispatch` reads the query string key with the same
name. A parameter with a default value makes its key optional, and a missing key gives the default.
These requests are a `400`, and the route method does not run:

- a value that does not convert to the parameter's type, also for a `?T $x = null` parameter,
- a `bool` value that is not `1` or `0`, such as `true`, `on`, an empty value or a key with no `=`,
- a missing key for a parameter with no default value,
- a key that is sent twice,
- a key with brackets, such as `page[]=1`.

For each `400`, the gate's `refused` gets `Core\Router\Refusal::BadCapture` and the match. A path capture that
does not convert is a `404`, because then no route matches the request. Only a capture of a class that
implements `Parses` matches first and converts later, so an error in `parse` is a `400` too.

Sometimes a wrong link should still show a page. For this, declare the parameter as a `tainted string`
with a default, such as `tainted string $page = ''`. Any valid UTF-8 text is allowed there, so the
request is not a `400`. Then convert the value in the route method, such as `($page as ?uint) ?? 1`. A bad
value gives `1`. A typed parameter is the better choice in most cases, because it checks the value
for you.

A route with no `#[Core\Access]` is `E0762`. `#[Core\Access]` on a method with no route is `E0788`.
Two `#[Core\Access]` lines on one method are `E0763`, and one with no `allow:` is `E0760`. The
`allow:` value must be an enum case or a class constant. A number is `E0761`.

The server checks the `Origin` header before it looks for a route. A `POST`, `PUT`, `PATCH` or
`DELETE` from another origin gets `Core\Router\Refusal::Csrf` and the status `403`. This is also true
when no route has its path, so such a request never gets `NotFound`.

The option `csrf: false` of `#[Core\Access]` turns this check off for one route. On a method whose
routes are all `Head` or `Options`, it is `E0764`. You can also write it on a `Get` route. A
WebSocket connection starts with a `Get` request, and the server checks the origin of that request
too.

A fixed segment is tried before a capture, so `/users/new` matches the route `/users/new` and not
`/users/{id}`. The order of the two routes in the code does not matter.

A fixed segment is compared exactly, so `/U` does not match `/u`. A path with an extra `/` at the
end, such as `/u/`, does not match the route `/u`. An `int` capture matches `-4`, `+4` and `04`. It
does not match a number too large for an `int`. A `uint` capture does not match a negative number.
A `decimal` capture matches `1.50` and not `x`. A `{name...}` capture needs at least one segment, so
`/files` does not match `/files/{path...}`.

An enum capture matches the name of a case exactly, such as `De`, and not `de` or `1`. When every
case of the enum has a written value, the capture matches that value instead of the name. For `enum
Lang { En = 3, De = 7 }`, `/7` matches and `/De` does not.

A capture of a class that implements `Parses` matches any segment. The class's `parse` method runs
inside `Core\Router::match`, before it returns. If `parse` throws an error, `Core\Router::match`
throws the same error. `Core\Router::dispatch` turns it into the status `400`.

For a match in `$match`, `$match->parameter("id")` returns the value of the capture `{id}`. The value
is already converted, but the compiler does not know its type here, so convert it with `as`. A text
capture gives a `tainted string`. A time capture gives an object, such as a `Core\Time\Date`. An enum
capture gives the number of the case, also when the path has the name of the case. For
`enum Status { Active, Banned }`, the text `Banned` gives `1`. A name that is not a capture gives
`null`.
Inside `Core\Router::dispatch`, the match also has each `#[Core\Query]` value under its parameter's
name, so the gate's `allows` can read it. The match from `Core\Request::route()` has no query values.
`access()` returns the full name of the `allow:` value, such as `Role::Staff` or `Users::ADMIN`.
`accessAs<Role>()` returns the `allow:` value as a case of the enum `Role`. When the value is not a
case of that enum, the result is `null`.

`Core\Router::url` with a method that has no `#[Core\Route]` is `E0754`. A method the class does not
have is `E0309`. The second argument of `url` is the params array. Its keys are the names of the captures and the
query parameters. A params array that leaves out a capture is `E0755`. A key that is neither a capture
nor a `#[Core\Query]` parameter is `E0759`. A value that is not in a set of allowed values, such as
`"fr"` for `"en"|"de"`, is `E0772`. The compiler makes these checks only when you write the method reference and
the array directly in the call.

Directly in the call of `url`, write every method as `Shop::show`, also when it is not `static`. `url`
does not call the method. You can also put a method reference in a variable, such as an
`array<callable>` for a menu. There, write a static method as `Shop::products`. Write an instance
method as `$shop->order(...)`, where `$shop` is an object of the class. The `(...)` makes a reference
and does not call the method. A `callable` with no route throws a `RuntimeError` when the program runs.
A params array in a variable that leaves out a capture throws a `RuntimeError` too.

The compiler checks the type of each value written in the params array. A value whose type the
parameter cannot take is `E1010`, such as a `Date` for a `uint` capture. A `string` value always
compiles. `"x"` for a `uint` capture gives the link `/x`, and that link does not match the route.
A value of a class that implements `Parses` is written as the text its `format` method returns. An
object that is neither a `Parses` object nor one of the time values above throws a `RuntimeError`.

A capture value is encoded for one segment, so `x/y?z#` becomes `x%2Fy%3Fz%23`. The server does not accept
`%2F` in a path, so put a value that can contain a `/` in the query string. An empty string gives an
empty segment. A space is `%20` in the path and `+` in the query string, and `&` in a query value is
`%26`.

For the route `/u/{name?}`, a params array without `name` gives the link `/u`. A `null` value for `name`
gives `/u/`. This route matches both links, and for both the parameter `$name` has its default value. A
`null` value for a `#[Core\Query]` key leaves that key out of the query string.

`Core\Router::urlAbsolute` builds a link that starts with the address of your site, such as
`https://example.com`. The address is the `origin` setting of the `[[app]]` block in `nvs.toml`.
Without that setting, `urlAbsolute` throws a `RuntimeError`. An `origin` that ends in
`/` does not give two `/` characters in the link.
