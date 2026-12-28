Reads a secret out of a cache store, and can fetch it when it is not there.

`Core\Cache\Store::putSecret` encrypts a secret and stores it under a name. `getSecret` reads that
entry and decrypts it. You pass the name and a list of encryption keys, and every key in the list is
tried. So you can add a new key at the front of the list and still read entries that an older key
encrypted.

The result is `null` if there is no entry with that name or its lifetime is over. It is also `null`
if none of your keys can decrypt the entry. None of these is an error. After you replace your keys, your program
fetches the value again.

On a shared store, only the application that wrote a secret can read it. In another application the
result is `null`, even with the same key.

The `fill` option is a function that fetches the value when the result would be `null`. It returns a
`Core\Cache\SecretEntry`, which has the secret and how long it is valid. If several requests need the
value at the same time, one of them runs `fill` and the others wait for it. The `wait` option limits
how long a request waits. After that time, the call throws a `TimeoutError`.

**The examples below** show a read with and without an entry, then a `fill` function, then an access
token that every request needs.
