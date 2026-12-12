Returns the whole query string of the request. The query string is the part of the address after
the first `?`, such as `q=red+shoes&page=2`. The result is a `tainted string`. Tainted text came from
the client, so Novis does not allow it in an SQL query or in HTML until you escape or check it.

The text is returned exactly as it arrived. It is not decoded, so `+` stays a `+` and `%20` stays
`%20`. An address with no `?` gives the empty string `""`. An address that ends with `?` gives `""`
too. The body of a `POST` request is not part of the query string, even when it is a form.

To read one decoded value, use `Core\Request::queryParameter`. When a name is sent twice, such as
`tag=red&tag=new`, `queryParameter` returns only the last value. `queryString` contains both.

A command-line program has no request, so `queryString` throws a `LogicError` there.

**The examples below** read the raw query string, read an address without a `?`, and read a name
that is sent twice.
