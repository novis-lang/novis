With `[debug] store` on, a request served in `development` records its method, path, query, headers and
the body bytes the program read, up to `[limits] request_body`, and its response's status, headers and
body, up to the same `[limits] request_body`. Before the record is written, the values of `Authorization`,
`Cookie`, `Set-Cookie` and `Proxy-Authorization` are replaced with `[redacted]` in the request and the
response alike, and so is every body field and query parameter the program decoded into a `secret` property, and every
request body field and query parameter named as a credential. In `production` the record holds the request's outcome and
its trace events as in development, but no header and no body of the request or the response, and no
dumped value.

**A production dump keeps its site, each value's type and its size.** `Core\Debug::dump` on a
`production` request writes its `dump` line with `withheld` set and a tree of one `$withheld` node,
which lists each value's type (`string`, `int`, a class's name) and, for a string or `bytes`, its
length in bytes and, for an array, its entry count. No byte of a value is in it, and the value tree is
not rendered at all, so a dump left in shipped code keeps no customer's data and costs no walk. The
viewer draws the node as *Not recorded in production mode* with the types and sizes. A program that
needs a value in production writes it with `Core\Log`, which the operator controls.

**A request body field named as a credential is replaced, listed and marked.** Before a recorded
request body is written, the value of each field named `password`, `passwd`, `secret`, `token`,
`api_key` or `apikey`, in any case, is replaced with `[redacted]` (quoted in JSON): in a JSON body,
at any depth, in a URL-encoded form and in a multipart form, as the request's `Content-Type` names it
(`crates/nvs-runtime/src/spool/credentials.rs`). The scan reads tokens and parses nothing whole, so a
value the cap cut is replaced to the end of what was kept. The body's record lists the replaced
names, at most 32, as `replaced`, and the request page shows them. A body of any other type is kept
as it was sent and is marked `unchecked`, and so is a multipart body whose boundary has more than 70
characters. `Core\Request` refuses such a boundary, and the scan compares it at every byte of the body,
after the request, where no time limit ends it. For an unchecked body, the request page says it was not checked for
passwords. A response body is written as the program writes it and is not scanned.

The input is what makes a recorded request comparable with another and replayable, and what
`request-aware-editor` turns into a `Core\Test::request` case, which writes a placeholder where the
record says `[redacted]`. Those four headers are replaced by name, before anything reaches the disk,
because they carry a credential in every application, and a replayed request must not log in as the
person who sent the original. So is each header whose name is one of the credential names above or ends
in one after a `-`, such as `X-Api-Key` and `X-Auth-Token`. The address in `Referer`, `Location` and
`Content-Location` loses the credentials of its query string, because it repeats the query of another
page. A header's name stays, so a compare shows that one was sent. The
response is what a test made from the record asserts: its status, its key headers and its body, a
JSON body compared structurally, and what the viewer's compare view diffs between two requests.

**The response body is capped at `request_body`.** `max_output` has no default cap, so it cannot bound
a record, and the request body's own cap already exists. A longer response body is cut at the cap with
a marker, and a test made from that record asserts only the status and the headers. The body is
written through to the spool file as the program writes it, so it is never held whole in memory.

**The body is what the program read.** The server streams a body to the program one chunk at a time
and reads nothing the program did not ask for (`crates/nvs-server/src/body.rs`), and recording does not
change that: the record keeps each chunk the program pulled, up to `request_body`, and says how many
bytes the request declared. A body the program never read is recorded as not read. Reading the rest
of the body to record it would change what the server does under the debugger, and a large upload would
be held twice.

**A body decoded into a class keeps its `secret` fields off the disk.** When the handler reads the body
through `Core\Request::jsonAs<X>()` or `postAs<X>()`
(`rule:routing/a-request-body-is-read-from-the-handlers-own-call`), the decoder knows which field lands
in a `secret` property of `X` (`rule:security/secret-qualifier`), and the record replaces that field's
value with `[redacted]` in the stored body. A body the program read any other way is stored as it
arrived, so a password in a development login form read as raw bytes is on disk until the index forgets
it (`rule:testing/the-debug-index-holds-what-the-viewer-reads-for-a-bounded-time`), in a directory only
the service's account can open. The `nvs debug` reference page says so. A `jsonAs` or `formFieldsAs` that
throws replaces the fields as well, because the bytes it read are recorded either way. Where those
fields cannot be found, the record keeps no byte of the body and says `withheld`: a body that is not
one JSON document or nests deeper than 128 levels, a multipart form, and a class that writes its own
decoder, each where `X` can reach a `secret` property. A body with more than 4,096 values of `secret`
properties is withheld too (`SECRETS_MAX`, `crates/nvs-runtime/src/spool.rs`). A client writes such a value in
a few bytes, and each one is replaced after the request, where no memory limit counts.

**A query string loses its credentials the same two ways.** `Core\Request::queryParametersAs<X>()` gives
the record the range of each parameter that lands in a `secret` property of `X`, also where the decode
then throws. The names above are replaced in every recorded query. The door holds the query as it was
sent and replaces the values when it writes the line, so a cancelled request and a streamed answer
lose them too. The ranges are on the request's shared head
(`nvs_runtime::spool::RecordedQuery`), which a `Core\Html::later` slot and a rerun read as well. A query
with more than 4,096 such values is recorded as `[redacted]` alone. A
`secret` value under another name that the program reads with `queryParameter` is stored as it was sent.

- **Memory:** per recorded request, the bytes the program read, up to `request_body`, held until the
  request's record is written at its end, one replaced copy of a body with a credential field while it
  is written, and one small allocation for the ranges of the query. The response
  body is written through to the spool, so it adds one write's bytes at a time. A request with the
  gate off holds nothing more. A production dump writes a few names and numbers in place of its tree.

**Declined:**
- **Recording input or a response body in production.** A production request's body is a customer's
  data, and the spool is a debugging aid. The mode, not a second key, decides it. The outcome and the
  trace events are what a production incident needs, and they carry no body.
- **A dumped value in production, whole or cut.** A dump is a developer's aid that is easy to leave in
  shipped code, and any part of a value can be the secret. The type and the size say what was there.
- **Relying on the `secret` property alone.** It is still the precise way, but a body read as raw
  bytes or decoded into a plain array has none, and a development login form is the commonest such
  body. The names catch it, and a field named some other way is no worse off than before.
- **Scanning the response body.** It is written through to the spool as the program writes it, so a
  scan would hold the whole body, or carry a tokenizer's state across chunks, on every recorded
  response.
- **Replacing a credential with a hash.** A hash of a short token is a token, so a dictionary turns
  the record back into the credential.
