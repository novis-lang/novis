A developer arms a capture on a server from the viewer, for a scope, up to the ceiling the server's
`[debug.remote] allow` names and for at most its `max_window`, and the capture ends on its own.
While it is armed, the requests it matches are recorded as a development request is. No request and
no code a request runs arms one.

**A capture is armed through the server's own endpoint.** The server's `nvs debug` receives the arm
from a connection with a listed key (`rule:testing/a-server-is-reached-by-listed-keys-only`) and
sends `capture 1 <json>\n` on the endpoint in the data folder's `run/`
(`rule:config/a-reload-command-checks-now-and-waits`), which only the server's account reaches. A
capture has an id, the name of the key that armed it, a scope, what it records, an end time and an
optional count of requests.

**Scopes:** `everything`; a route pattern; a session id; a header's name and value; a share of
requests in percent; and a named point, below. Each is matched where the request first knows what
it names: `everything`, a header and a share at the door, a route once its pattern matched, a
session once the program reads it, and a point at `recordIfArmed`. A request keeps the first
capture that matches it, and one matched after the door records what follows the match.

**The ceiling.** What a capture records is a subset of `allow`: `requests`, `headers`, `bodies`,
`dumps` and `queries`, with `["requests", "queries"]` the default. Its window is at most
`max_window`, `"15m"` by default. An arm beyond either is refused, and the refusal names the key that
limits it. On a production server, a capture inside `allow` may keep bodies and dumped values. Outside
a capture, a production record keeps no header, no body and no dumped value
(`rule:testing/a-recorded-request-keeps-its-input-with-credentials-replaced`).

**Credentials are replaced in every capture**, as a development record replaces them: the four
credential headers, and the credential fields of a form or a JSON body
(`rule:testing/a-recorded-request-keeps-its-input-with-credentials-replaced`).

**It ends on its own:** at its end time, at its count, at a reload that removes the key that armed it,
and at a disarm. A server restart ends every capture, because nothing about a capture is persisted.

**On the request path,** a server with no capture armed reads one atomic generation number per
request and goes on. A changed generation makes the worker read the armed list once. A request a
capture matches records with the capture's subset, and its record names the capture's id. Nothing
is decided from the request's own input but the match itself.

**`Core\Debug::recordIfArmed(string $point): bool`** names where to record and never when. It does
nothing until a developer arms a capture with the scope `point` and that name, and returns whether
this request is now recorded. Code a request runs reaches only that answer, so
`rule:testing/writing-a-debug-record-to-disk-is-its-own-gate`'s reason holds: no request, and no code
an attacker reaches, turns recording on. The developer types the point's name in the viewer. The
index cannot list the points, because a point writes nothing until it is armed.

**The viewer offers only the ceiling.** `GET /api/captures` names the server's `ceiling`, its
`allow` and its `max_window` in seconds, or `null` without `[debug.remote]`, so the dialog offers no
record and no window the server would refuse. *Record everything* arms the scope `everything` with all
of `allow` for all of `max_window`. The server still checks every arm, so the viewer's offer is a
convenience and never the limit.

**A group is armed together.** Arming a group arms each server in it
(`rule:testing/the-project-lists-its-debug-servers`), each under its own ceiling, and a server that
refuses or does not answer is shown as such beside the ones that armed. The group's dialog offers
what every server allows, for the shortest window among them.

**Every arm and every end is logged** as a `Log` record with source `remote`, the key's name, the
capture's id, its scope and what ended it. Every connected viewer shows a banner while any capture on
that server is armed, with who armed it and when it ends.

- **Memory:** with no capture armed, one atomic load per request. An armed capture spends what a
  development request records, for the requests it matches only, inside the index's `index_max`,
  and freed with the request. The armed list is a few entries per server, bounded by the open
  connections that arm them.

**Declined:**
- **Code that turns recording on.** `Core\Debug::recordIfArmed` only answers an armed point. A call
  that armed one would let any request an attacker sends start recording other users' bodies.
- **A capture that survives a restart.** A capture is for a moment, and a persisted one would need
  its own expiry, cleanup and audit across process lives.
- **A capture armed by a header or a query parameter of the request.** That is code an attacker
  reaches, for the same reason as above.
- **A window past `max_window` for one trusted key.** One ceiling per server is one thing to read in
  review, and a longer need is a second arm, logged again.
- **A scope for a signed-in user's id.** The runtime never learns who is signed in, because no
  `Core` class signs a user in, and a call that told it would be code naming the user to record.
  A session id, or a point the program reaches only for that user, records the same requests.
