`Core\Jwt` verifies a token another party issued against a key it **finds** by `kid`, never one it tries,
and answers the claims as a `tainted` shape.

`Jwt::verifyIssued<T>` is the roster's reading half for a token this program did not sign. The algorithm
comes from the key — HS256 under a shared key, and ES256, EdDSA, RS256 or PS256 from a pair or public
key's kind — so the header's `alg` is read only to be compared, as `Core\Jwt` already does.
`rule:security/algorithm-comes-from-the-key` is the rule; what this adds is what happens either side of
the signature check.

**A key is found, never tried.** `kid` is a lookup into the `Jwt\KeySet` and selects nothing else, and a
token carrying no `kid` verifies only against a set holding exactly one key. There is no try-every-key
loop, so a token costs at most one signature check however large the set is — a bound that matters
because the token's sender chooses the `kid` and RSA verification is the dearest operation in the
roster.

**The header policy is deliberately looser than `rule:security/jwe-compact-subset`'s.** `jku`, `x5u`,
`x5c`, `jwk`, `crit`, `b64`, `zip` and `cty` are refused — a key or a fetch the token brings, an
extension, an unencoded or compressed payload, a nested token — and **every other member is ignored**,
because an issuer sends hints such as `x5t` and a verifier refusing them refuses real ID tokens. A JWE
header member we refuse is one we would have had to act on; a JWS header member we ignore cannot select
anything, the key having already decided the algorithm. The token is length-capped before it is parsed.

**The clock and the claims are reached only under a signature that held.** `exp` is required and `nbf` is
checked when present, and either one that is not a whole number of seconds is refused. Both are under a
`leeway` that is `60s` by default and a `LogicError` when negative or above `5m`, because a leeway large
enough to matter is an expiry policy the caller did not mean to write. `iss` equals the issuer asked for; `aud` is the audience asked for or a list holding it, and
a list of more than one requires `azp` equal to that audience, which is OpenID Connect's own rule and
stops a token minted for another client being replayed at this one. A `nonce` asked for is compared in
constant time and an absent one is refused; `typ` is compared case-insensitively with any `application/`
prefix removed; `maximumAge` requires an `auth_time` no older than `maximumAge + leeway`.

**The order is shape, header policy, key, signature, then the clock and the claims**, and policy and
authenticity are the one `RuntimeError` sentence. Expiry keeps its own message, because only the holder
of a genuinely signed token ever sees it, and a claims refusal names the claim for the same reason.

**The claims come back as a shape, not as flattened text.** `T` is held to
`rule:security/derived-codec-qualifiers` at the call site exactly as `Core\Request::jsonAs<T>`'s is — an
inline shape must be `tainted {…}`, a class must declare `tainted` on every text field reachable from
it, and anything else is a diagnostic naming the field. That is how
`rule:security/verification-does-not-launder` is kept here: by the type, rather than by refusing every
structured claim. `Jwt::verify` is untouched and keeps its `array<tainted string>` answer.

**`Jwt\KeySet::read` skips what it has no use for and refuses what is wrong.** It skips a key marked
`use: enc` and a key whose `alg` or kind is off the roster, because a real JWKS carries keys for purposes
we do not serve and refusing the set over one of them makes every rotation an outage. It refuses the
whole document for a private member (`d`, `p`, `q`, `dp`, `dq`, `qi`, `k`), an RSA key under 2048 bits,
two keys under one `kid`, an `alg` its kind cannot carry, more than 16 keys, a body that is not JSON, and
an RSA key carrying no `alg` when no `rsaScheme` was named. Fetching, caching and discovering a key set
are a flow and therefore a package, not `Core` (`rule:security/protocol-admission-test`).

**Structured claims are signed only under a key pair**, by a member whose key parameter is a
`Crypto\KeyPair` alone, so a token this program signs under a shared key still carries only what
`Jwt::verify` reads back. `signObject` is a second member rather than a union arm on `sign` because a
shape may not be a union member and the only union that admits both a shape and an object also admits
an `int`. The split keeps `sign`'s `array<string>` claims typed, and it makes structured claims under a
shared key a type mismatch the compiler reports rather than a runtime `LogicError`. Both members write
their header canonically, sorted with no whitespace, so an RS256 or EdDSA token is reproducible byte for
byte and the frozen vector set can hold it. `embedKey` writes the pair's public half as RFC 7638's JWK
under `jwk`, which is what a DPoP proof carries. A token is base64url segments and dots, so it carries
no claim's `tainted` into any sink: both members answer a plain `string` from tainted claims.

- **Memory:** a `Jwt\KeySet` holds at most 16 public keys for as long as the program holds it, and a
  verification costs at most one signature check. Nothing is held between calls.

**Declined:**
- **Trying every key in a `Jwt\KeySet`.** It would let a token with no `kid` verify against a large set,
  and it makes verification cost linear in a number the token's sender influences. A single-key set for
  a token with no `kid` gives the same guarantee without the loop.
- **The JWS JSON serialization, and a detached or unencoded payload.** `b64` is refused in a header for
  that reason, and compact serialization is the one form read.
- **JWE-encrypted ID tokens.** They are rare and opt-in at every provider, and they need RSA-OAEP
  (`rule:core-classes/crypto-interop-tier`).
