Checks a JSON Web Token (JWT) and returns its claims. A claim is one named value in the token, such as
a user id. You give the token and the secret key that signed it. Your own program or another program
can sign the token.

`verify` checks three things:

- The signature: the token was signed with this key, and nobody changed it.
- The expiry: the token has an `exp` claim, and its time has not passed.
- The start: the time in an optional `nbf` claim is at most 60 seconds in the future.

If one check fails, `verify` throws a `RuntimeError`. It also throws one for some fields in the token's
header (its first part), such as `crit` or `jwk`. The help lists all of them.

The result is an array with the name of each claim as the key. Each value is `tainted`: it came from
outside your program and may not be safe to use in HTML or SQL. A valid signature proves only who
wrote it.

**The examples below** read a token, change a token, and find the user of an API request.
