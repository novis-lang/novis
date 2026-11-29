A request the server refused is recorded with its cause, one of nine names on its `request` line's
`refused` field: `csrf`, `origin`, `body_limit`, `not_found`, `host`, `capacity`, `method`,
`malformed` and `capability`. The request list filters by it (`refused=<cause>` or `refused=any`),
search finds it with the `refused:` term, and a refused row shows its cause beside its path.

**The door names the causes it decides, on the answer it writes.** Each refusal the door writes
without running a program carries its cause as a response extension
(`nvs_server::Reply::refused`), and the one place that writes the `request` line
(`rule:testing/the-debug-stream-reaches-the-service-through-the-disk`) reads it there: the CSRF
check's `403`, a CORS preflight the policy refused, a body over its cap, no mount, a `Host` the
server does not answer for (`400`, or a development server's `421`), `max_in_flight` and
`max_open` (`503`), a verb outside the eight methods (`501`), and a head it could not read or a
path with a dot segment (`400`). A refusal the door leaves on the request's carrier for a
dispatching program (`rule:routing/a-gate-answers-around-every-handler`) is read off the
carrier as the program ends, so the program's own answer to it is still recorded as refused.

**A capability is the one cause a program reaches.** An uncaught `RuntimeError` whose message is
a denial `nvs_runtime::capability` wrote (`rule:security/denial-is-a-runtime-error`) names
`capability`. The class is not enough, because a denial has no class of its own, so the module
that writes the sentence is the one that recognises it. A caught denial is not a refusal: the
program degraded, and its answer is its own.

**What it spends:** one short name per refused request on the line and in the index, and one
entry per refused request in the partial `requests_refused` index. Nothing for a request that was
not refused.

**Declined:**
- **`access` and `rate_limit` causes.** No door check refuses by an access table, and
  `Core\RateLimit` returns a decision the program answers itself, so the `429` is the program's
  own response. A cause the door never decides would be a filter that always lists nothing.
- **`taint`.** A tainted value reaching a sink is a compile error, so no served request is
  refused for it.
- **Reading the cause off the status.** A program answers `403`, `404` and `413` itself too, so a
  status names no cause.
