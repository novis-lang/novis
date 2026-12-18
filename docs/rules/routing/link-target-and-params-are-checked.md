`Core\Router::url(callable $route, array<string, mixed> $params = []): string` takes the route by its
method reference — `Router::url(App::show, ['id' => 3])` — and reverses the table from that method.
The compiler resolves the call against the whole program's table after every file has been walked, so
the route may be declared in a file the scan reaches later. The editor checks such a link the same way
when its analysis leaves out the file that declares the route: it builds that file's rows from its
declarations, without checking its bodies.

**A reference written at the call is checked while compiling**, and each failure is an error reported
at the argument: **a method that does not exist**, **a method with no `#[Route]`**, and **a `$params`
array literal that does not cover the route's captures** — every `{name}` and `{name...}` the path
writes needs a key of that name, and only a `{name?}` may be left out, whose whole segment is then
dropped. A key in that array literal that is neither a capture nor one of the route's declared
`#[Query]` parameters is refused in the same shape, so a typo cannot silently become a query
parameter. `$params` defaults to `[]`, so a route with no captures is linked as `Router::url(App::home)`.

**A reference passed as a value**, such as a menu entry built elsewhere, is resolved when the call
runs, and the call throws when the method has no route. A computed `$params` is not checked at all —
there are no keys to read. The table is on every program's context, with or without a request, so
the same reference finds its route under `nvs run`, in a served request, and in a test, its fixtures
and its class hooks under `nvs test`.

**A link calls nothing**, so an instance method needs no object (`App::show` names it whether or not
it is `static`), and its visibility is not checked: a `private` handler is linked to like a `public`
one. A user method that takes a route through a `#[Core\Router\Target]` parameter keeps both checks,
because it receives a callable it can call (`routing/a-route-target-parameter-is-checked-like-a-link`).

**A value written in the `$params` array literal is held to the type of the parameter it supplies**,
a capture's or a `#[Query]` parameter's. A value whose static type cannot be that type is `E1010` at
the value: a `Date` for a `uint`, an `int` for a `Date`, one `Parses` class for another. A value passes
when its type is the parameter's or a subtype of it, when it is a `string` of any qualifier or `mixed`,
or when it is a scalar whose text the parameter's conversion reads: `int` and `uint` for `int`, `uint`
and `decimal`, `float` for `decimal`, any scalar or enum for `string`, and its backing type for an
enum. The `null` part of a value's type is not judged here: a `null` query value writes no key
(`rule:routing/a-leftover-link-key-is-a-query-string`). A route under a folder with `links` and no `code`
has no signature in this program, so its values are not type-checked. **What it spends:** compile time only,
one type comparison per written key.

**A literal value is then held to the conversion of the parameter it supplies**, and one the
conversion refuses is `E0772` at the call: `"x"`, `-3` and `2.5` for a `uint`. The check runs the
matcher's own conversion on the segment the value builds, for the types the matcher converts itself
(`int`, `uint`, `decimal`, `Core\Uuid`); a closed set is
`rule:routing/a-capture-narrows-to-a-closed-set`'s. A `float` literal is refused for each of those but
`decimal` without being turned into text. What neither check reaches is the text of a computed
`string` or `mixed` value, and every value of a computed `$params`: the route checks that text when the
link is followed.

**A value whose class implements `Parses` is written as its `format()` text**, the text the class's
`parse` reads back (`rule:expressions/try-parse`): percent-encoded into its own segment, or
form-encoded in the query string. `Core\Uuid` and `Core\Queue\Id` are written the same way. An object
of any other class throws when the link is built, and the message names `Parses` and `format`; a
`Stringable` object is not written through `toString`. **What it spends:** one method call per
`Parses` value per link built, charged to the request that builds it.

The result is a laundered URL path (`rule:security/launderers-are-sink-named`): each substituted
value is percent-encoded into its own segment under RFC 3986's component rules, so a `tainted`
parameter produces a plain `string` that is safe *as a path* and for nothing else. **A `Core\Time`
value is written as its `toIso` text**, the text the matcher converts back. A `Date`, `TimeOfDay` or
`Instant` is written into its segment unencoded, because the matcher reads a time capture as the
segment arrived and never decodes it, so `08:30` encoded as `08%3A30` would not match. That text
cannot leave its segment: it is written verbatim only when every byte is a letter, a digit, `-`, `:`,
`.` or `+`, each an RFC 3986 `pchar` that is not `/`, `?`, `#` or `%`. A `DateTime`'s zone holds a
`/`, so it is encoded like any value, and only a `string` capture can take it. A reference passed as
a value has its time values checked with the capture's own conversion, as every other value is. `urlAbsolute` is
the same link with a configured origin in front, and refuses exactly the same targets. The path a link
is built on is the mount-relative one (`rule:routing/link-carries-the-mount-prefix`).

**Declined:**
- **Checking the handler's visibility.** A link builds a path and invokes nothing, so a `private`
  handler is no less reachable for being linked to; the route's `#[Access]` is what guards it.
- **Writing an object through `Stringable`.** `toString` is the text a person reads, and it may
  differ from the text `parse` reads. A link written from it is a `404`.
- **A second interface beside `Parses` that only writes the text.** A class could then be a capture
  that no link can be built to, and the language gains a name for half a contract.
- **Refusing a `string` value for a `uint` or a `Date` parameter.** A program often has the text
  already, such as a value read from a form. The route checks that text when the link is followed.
