Lets a developer read this server's debug records from their own machine.

Each developer runs `nvs debug key` once. It prints a public key such as `ed25519:...`. You add
that key to `keys` with the developer's name. A developer with a listed key connects to the address
in `listen` with TLS 1.3. A connection with a key that is not listed ends before the server reads
a request.
The log names each connection by its key's name.

A developer can turn on recording for a short time. `allow` says what that recording may contain:
`requests`, `headers`, `bodies`, `dumps` and `queries`. The default is `requests` and `queries`.
`max_window` is the longest time recording may stay on. The default is `15m`.

**Good to know:** when you remove a key from the file, the server reads the file again. That
developer's open connections then end at once. A program cannot change any of these settings.
