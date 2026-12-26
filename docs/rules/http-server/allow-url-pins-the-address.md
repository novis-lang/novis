```
Core\Http::allowUrl(tainted string $url): Core\Http\Target
```

The launderer parses the URL, refuses a scheme outside the grant, resolves the host, checks every
resolved address against `rule:security/net-address-policy` — one denied refuses the host — and
answers a `Target` carrying **the URL and every address that was approved**
(`rule:http-server/an-outbound-call-tries-every-approved-address`). It throws, naming which check
failed, rather than returning a falsy value. The text is judged before the deployment is asked,
so a refusal on the URL itself never depends on a grant.

The roster the scheme is checked against is four: `http` and `https` for a request, `ws` and `wss` for the
row that opens a socket (`rule:http-server/an-outbound-socket-is-opened-like-an-outbound-call`). The
launderer admits all four and pins them identically, because what it approves is a host and its addresses
rather than an intention; which of the four a given row serves is the row's own refusal, so a URL laundered
for one use cannot be spent on the other.

The `Target` return is the load-bearing part. A launderer answering a plain `string` would leave a
gap between the check and the connection in which a second DNS resolution could return a
different address — the classic rebinding attack. Because every `Core\Http\Client` member
connects to an address inside the `Target`, there is no second resolution to poison. That is why
this is the one launderer in `rule:security/launderers-are-sink-named`'s roster whose output is a
value, and why `Target` has no members: a program that could read the approved addresses back out
could rebuild a request around an address that was never approved.

**A `Target` holds addresses and no grant.** It crosses into a child isolate as a copy, and that child may
have been started with fewer grants. So each member that takes one asks `net.connect` about its host
again, and looks up no name (`rule:security/no-runtime-grant`). It costs one parse of the URL and one
branch per call. `crates/nvs-cli/tests/handle_grants.rs` runs it. The addresses are not judged again,
because the child's table is its parent's: a child runs under its parent's configuration, and a
`grants:` list names capabilities, which `net.internal` is not.

A plain `string` URL — the form kept for a URL the program itself authored — passes the same four
questions at the member that connects, so there is one implementation of the policy and not two,
and it lives in the capability rather than the client
(`rule:security/the-policy-lives-in-the-capability`).
