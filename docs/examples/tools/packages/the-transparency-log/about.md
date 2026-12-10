A registry keeps a log of every publish, retraction and change of owner. An entry is never changed
or removed.

A checkpoint is the signed summary of the log: its name, its number of entries and its root hash.
The root hash is one SHA-256 hash of all the entries. Each registry under `[registries]` has a `key`
setting, which checks the signature. It is an Ed25519 key, or an Ed25519 key together with an
ML-DSA-65 key, which a quantum computer cannot break. With two keys, both signatures must be correct.
`nvs registry key` makes both keys. It writes the private keys to a new file that only you can read.

Every `nvs pkg` command that reads a registry checks three things. The new log has every entry of
the old one. Each package archive it uses is in the log. Each index file has a valid signature
made in the last seven days. A log that fails these checks stops the command with an error. `nvs pkg fetch --locked`
and `nvs pkg vendor --locked` accept an older signature.

**The examples below** read a checkpoint, check its Ed25519 signature, and compute its root hash.
