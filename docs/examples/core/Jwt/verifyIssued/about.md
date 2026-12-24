Checks a JSON Web Token (JWT) that another service signed, such as a login provider. It returns
the claims (the values in the token). You choose the type of the result.

You give four values:

- the token
- the service's public key, or its key set (a list of its public keys)
- the issuer: the service that must have written the token
- the audience: your application, which the token must be for

`verifyIssued` checks the signature first. Then it checks the expiry time (`exp`) and the start time
(`nbf`), which must be whole numbers of seconds. Last, it checks the issuer (`iss`) and the audience
(`aud`). If one check fails, it throws a `RuntimeError`.

You write the type of the claims between `<` and `>`, as in
`Core\Jwt::verifyIssued<tainted { sub: string }>(...)`. Here `sub` is the id of the user. The string
properties must be `tainted`. This type is for text from outside the program. A valid signature proves
who wrote a claim. Check the claim before you use it in HTML or SQL.

**The examples below** read the claims of a token, show an error, and find the user of a request.
