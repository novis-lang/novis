Returns a public key as bytes, in the format you choose, so you can send it or store it.

There are three formats, and `Core\Crypto\PublicKey::read` accepts the same three:

- `Raw` is only the bytes of the key.
- `Spki` is the format that certificates and `.pem` files use.
- `Jwk` is a JSON Web Key, which is a JSON object.

A browser can read all three.

One key always gives the same bytes in one format. It does not matter which format the key was read
from. A `Jwk` has only the fields that the standard requires, sorted by name. Optional fields, such as
`ext` and `key_ops`, are left out, even when the key was read from a JSON Web Key that had them.

The result is `tainted bytes` (data from outside your program), because somebody else may have made
the key. Some methods accept only plain `bytes`. Before you use such a method, make sure that you
trust the key. Then call `Core\Taint::assertTrustedBytes`.

**Good to know:** an RSA key has no `Raw` format, so `Raw` throws a `LogicError`. Use `Spki` or `Jwk`.
