`Core\Test::request()` sends a request to your program and returns its response. `html()` reads
the body of that response as an HTML page. The result is a `Core\Xml\Node`, an object for the whole
page. Use `find()` and `findAll()` on it to get the elements you want to check.

`html()` reads HTML as a browser does, like `Core\Html::parse`. Broken HTML does not throw an error.
A missing end tag is added, and so is a missing `html`, `head` or `body` element.

If the body is empty, `html()` throws a `ParseError`. If the body is not valid UTF-8 text, it throws a
`RuntimeError`. The `Content-Type` header is not checked.

Each call reads the body again and returns a new object. Keep the result in a variable if you check
more than one element.

**The examples below** show how to check one element of a page and several pages in a loop. One shows
what happens with an empty body.
