Creates a `Core\Passkey\Credential` from the four values that you saved with the account.

When a user registers a passkey, `Core\Passkey::verifyRegistration` returns a `Core\Passkey\Credential`.
Save its `id()`, `publicKey()`, `algorithm()` and `signCount()`. When the user signs in, pass the four
saved values to `of`. Then pass the passkey to `Core\Passkey::verifySignIn`. After each sign-in, save
the new `signCount()`.

`of` checks the values. If a check fails, it throws a `LogicError`:

- The public key must be a COSE key of the algorithm that you pass, with at most 65,536 bytes. COSE
  is the binary format in which `publicKey()` returns the key.
- An ES256 key must be a point on the P-256 curve. An Ed25519 key must be 32 bytes.
- The id must be from 1 to 1023 bytes, and the sign counter from 0 to 4294967295.

The checks cannot find a wrong value that has the right form, such as the public key of another user.

The passkey contains no secret, so you can save it like any other value.

**The examples below** create a passkey from its four values, save one as text and read it back,
and show the errors for values that do not fit together.
