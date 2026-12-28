`Core\Session::getSecret($key, $keys)` reads a secret from the session, for example an access token
of the user. `$key` is the name that `Core\Session::setShortLivedSecret()` or
`Core\Session::setLongLivedSecret()` saved the secret under.

`$keys` is a list of encryption keys. The secret is saved encrypted, and `getSecret()` tries every
encryption key in the list. So you can add a new one at the front and still read older secrets.

The result is `tainted` (it can be text from outside your program). It is `null` when nothing is
saved under `$key`, or when no encryption key can decrypt the secret. `Core\Session::get()` returns
`null` for a secret.

A short-lived secret is deleted when the visitor closes the browser or is inactive for
`[session] short_lived`. A long-lived secret is kept after the browser closes.

`getSecret()` throws a `LogicError` outside a request. It also throws one when `$keys` is empty or
has a key that is not 32 bytes long. If the session store (the server's session data) cannot be
opened, it throws a `RuntimeError`. If it cannot be reached, it throws an `IOError`.

**The examples below** read secrets, change encryption keys, and use a token on a page.
