`deadline` covers the **whole call**: the connection, every redirect hop, every retry attempt and
every backoff between them. A single stated number is what a caller can reason about.

Two consequences are rules of their own. The deadline is never extended: when it would expire
during a backoff, the call throws immediately rather than sleeping and then failing, and a
`Retry-After` the server sent is clamped to the remaining deadline. And the total elapsed time of
a retried call does not exceed its deadline plus one connection timeout, which is the bound a
test asserts.

The lookup of a host name is inside the bound, for the first host and for each hop. Every member that
takes a time limit and connects to a name works this way, and the lookup ends at the earlier of that
limit and the request's wall deadline. `Core\Http::allowUrl` has no option, so its lookup ends at
`[http.client] deadline`. An `[ldap.<name>]` block and `[cache.shared]` give the lookup their
`timeout`, and each connection after it has that `timeout` for itself. A lookup that runs out of time
throws `TimeoutError`, unless the member words its own error for a server it cannot reach.

The redirect chain and every retry attempt share this one bound with the pinning rule they run
under: a hop is re-checked and re-pinned, a retry reuses the pinned address, and neither buys
itself more time (`rule:http-server/redirects-are-off-and-every-hop-is-re-pinned`).

**Declined:**
- **A per-attempt timeout.** It is what most HTTP clients offer, and three attempts at a "5-second
  timeout" is a fifteen-second call made by a caller who reasoned about five.
