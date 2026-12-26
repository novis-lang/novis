Saves a record of each request. You look at the records later with `nvs debug`.

With `store = true`, Novis writes a record of each request to files in `debug/spool` in the data
folder. A record has the result, the log lines, each `Core\Debug::dump` value and the time of each
query. Jobs from `[[schedule]]` and the queue are recorded too, and so is each run of `nvs run` and
`nvs test`.

In development mode, a record also has the request and the response. The `Authorization` and
`Cookie` headers are replaced with `[redacted]`. So is the value of each form or JSON field named
`password`, `passwd`, `secret`, `token`, `api_key` or `apikey`. A parameter of the query string with
one of these names is replaced too, and so is a header such as `X-Api-Key`. A body of another type is
saved as it was sent. The viewer marks it as not checked for passwords.

In production mode, a record has no headers and no body. A dump record has the type and size of
each value, but not the value.

The default is `false`. A program can turn recording off for its own request. It cannot turn it on.
