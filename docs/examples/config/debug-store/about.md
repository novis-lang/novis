Saves a record of each request. You read the records with `nvs debug`.

With `store = true`, Novis writes the records to files in `debug/spool` in the data folder. A record
has the result, the log lines, each `Core\Debug::dump` value and the time of each query. Scheduled
jobs, queue jobs and each run of `nvs run` and `nvs test` are recorded too.

In development mode, a record also has the request and the response. Novis writes `[redacted]` in
place of these values:

- the headers `Authorization`, `Cookie`, `Set-Cookie` and `Proxy-Authorization`,
- a form field, a JSON field or a query parameter named `password`, `passwd`, `secret`, `token`,
  `api_key` or `apikey`,
- a header whose name is one of these names or ends in one, such as `X-Api-Key`. In a header name,
  `-` counts as `_`.

A body that is not a form and not JSON is saved as it was sent, also with a password in it.

In production mode, a record has no headers and no body. A dump has only the type and size of each
value.

The default is `false`. A program can turn recording off for its own request, but not on.
