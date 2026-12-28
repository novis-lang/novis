Checks a JSON Web Token (JWT) that your own program signed with `Core\Jwt::sign`, and returns its
claims. A claim is one named value in the token, such as a user id. You give the token and the same
secret key that signed it.

`verify` checks three things. First, the signature: the token must be signed with this key, and
nobody may have changed it. Second, the expiry: the token must have an `exp` claim, and its time must
not have passed. Third, the start: the time in an `nbf` claim, if there is one, may be at most 60
seconds in the future. The 60 seconds are allowed because two clocks can differ.
If one check fails, `verify` throws a `RuntimeError`. It never returns an empty or false value. A
token whose header (its first part) has `crit`, `jku` or `jwk` also throws a `RuntimeError`.

The result is an array of strings, with the name of each claim as the key. It also has `exp`, the
time the token expires, and `iat`, the time it was signed. These two are strings of digits, such as
`"1767225600"`. A claim that is a number or a boolean becomes a string too. If a claim is `null`, an array or an
object, `verify` throws a `RuntimeError`. Each value is `tainted`, because it came from outside your
program. A valid signature proves who wrote a claim, not that it is safe to use in HTML or SQL.

**The examples below** read the claims of a token, show that a changed token throws an error, and
find the user of an API request.
