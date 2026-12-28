`Core\Test::sentHttp()` returns every HTTP request your program sent to a fake web service. You
create the fake service with `Core\Test::answerHttp`. The list is in the order the requests were
sent, and the first request comes first. Each item is a `Core\Test\SentRequest`.

A `SentRequest` has four methods. `method()` returns the HTTP method, such as `Core\Http\Method::Post`.
`url()` returns the whole URL the program used. `header($name)` returns one header, or `null` if the
request did not have it. The name can use upper or lower case letters. `body()` returns the body as
`bytes`. Reading the list does not clear it. Before your program sends anything, the list is empty.

A `secret` value is a value your program must keep hidden, such as a password. If your program sent
one, it is plain text in the `SentRequest`. A test can then compare it with the value it expects.

Code of a package can call `sentHttp` only under `nvs test`. Otherwise it throws a `LogicError`. A
package here is code that has its own line in the `[grants]` table of `package.toml`. That line says
what the package may do.

**The examples below** show how to read one request, and how the list grows with each request. The
last one tests an API client that must send a token.
