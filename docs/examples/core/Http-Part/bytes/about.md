Creates the body of a request, or one field of a form upload, from a string or `bytes` value your
program already has.

You give it the data and a file name. The file name is required, because the other server sees it
as the name of the uploaded file. The result is a `Core\Http\Part`. Pass it as `body` to send it
as the whole request, or put it in `multipart` to send it as one field of a form.

The option `contentType` of `Core\Http\Part::bytes` sets the media type, for example `text/csv`. If
you leave it out, a form field is sent as `application/octet-stream`. A part sent as `body` then has
no media type, unless the request has its own `contentType` option.

A `Core\Http\Part` has no methods, so you cannot read the data back from it. In a form
upload, a quote or a line break in a field name, a file name or a media type throws a `RuntimeError`.

**Good to know:** the examples run without a network, so every request in them throws an error before
it is sent.
