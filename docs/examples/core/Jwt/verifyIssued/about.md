Checks a JSON Web Token (JWT) that another service signed, such as a login provider. The result is
the claims of the token, as a type you choose. Claims are the values in a token, such as the id of
the user.

You give four values:

- the token
- the service's public key, or its key set (a list of public keys that the service publishes as JSON)
- the issuer: the name of the service that must have written the token
- the audience: the name of your application, which the token must be for

`verifyIssued` checks the signature first. Then it checks the expiry time (`exp`) and the start time
(`nbf`). Both must be whole numbers of seconds. Last, it checks the issuer (`iss`) and the audience
(`aud`). If one check fails, it throws a `RuntimeError`. It never returns an empty or false value.
Every wrong signature gives the same error message, so the message does not help an attacker.

You write the type of the claims between `<` and `>`, as in
`Core\Jwt::verifyIssued<tainted { sub: string }>(...)`. Here `sub` is the id of the user. The string
properties must have the type `tainted string`, which is for text from outside the program. Such text
needs a check before you use it in HTML or SQL. A valid signature proves who wrote a claim, not that
the claim is safe.

**The examples below** read the claims of a token and show the error for a token of another
application. The last one uses the key set of a login service to find the user of a request.
