`origins = ["*"]` together with `credentials = true` is refused — at boot as `E0612` naming the
line, in `rule:config/a-duplicate-key-is-an-error-and-so-is-an-unknown-one`'s diagnostic shape,
and at runtime by `Core\Config::set` returning `false` and leaving the value unchanged
(`rule:config/a-refused-set-returns-false`). Refused rather than warned, because the combination
is not risky: it is meaningless. Every browser rejects it, so a deployment that wrote it has an
access-control policy that does not do what it says and no signal that it does not.

`[http.cookies] same_site = "None"` with `secure = false` is refused by the same mechanism for the
same reason — browsers reject the pair, so it is a policy with no meaning rather than a weak one.

`origins = ["null"]` with `credentials = true` is refused by the same mechanism, for a different
reason: browsers accept it. A sandboxed frame on any site sends `Origin: null`, so the pair lets
every site read a signed-in visitor's data. `["null"]` with `credentials = false` opens what `["*"]`
opens and is permitted.

`Core\Config::restore` can still leave a refused pair, because it puts the file's `origins` back
beside a `credentials` the request set. The response then names the origin and allows no credentials
(`nvs_config::http::Inbound::allows_credentials`), so the settings and the answer cannot both be
wrong.

The two mechanisms are held to one implementation of each condition: the guard asserts that boot
and `Core\Config::set` *agree* over a table of moves into and out of each pair, rather than
asserting what either answered on its own.

**Declined:**
- **A `restore` that fails or drops the other key.** `restore` has no result to say so with, and
  removing a key the program did not name changes a setting it still relies on.
- **A warning instead of the refusal.** The configuration has no correct meaning to warn about, and
  a boot warning is read once.
