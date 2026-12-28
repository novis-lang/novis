`body()` returns the body of the response as a string. `Core\Test::request()` sends a request to
your own program in a test, and the program answers it. The body is everything the program wrote
with `echo`, in order. When the program used a method such as `Core\Response::sendJson`, the body is
what that method sent. If the program wrote nothing, the result is an empty string.

A request fails when the program throws an error that it does not catch. Then the result is also
an empty string, because the server sends no body for a failed request. A real visitor gets the
same empty body. A `HEAD` request has no body either, so the result is also an empty string.

If the body is not valid UTF-8 text, such as an image, `body()` throws a `RuntimeError`. Read such a
body with `bytes()`. You can call `body()` as often as you like. Each call returns the same text.

**The examples below** show how to read a written page, what a failed request returns, and how to
test the JSON that an API sends.
