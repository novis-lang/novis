A registry keeps a log of every change it makes: each publish, retraction and change of owner. An
entry is never changed or removed, so the log only grows.

A checkpoint is the signed summary of the log: the log's name, the number of entries and the root
hash, a SHA-256 hash of all the entries. The `key` of the registry's line under `[registries]` checks
the signature. It is an Ed25519 key, or a pair of an Ed25519 key and an ML-DSA-65 key. ML-DSA-65 is
a signature algorithm that a quantum computer cannot break. `nvs registry key` makes a pair, and both
of its signatures must be correct. It writes the private key to a new file that only you can read.

Every `nvs pkg` command that reads a registry makes three checks. The new log contains the old one.
Each package archive it uses is in the log. Each index file has a valid signature from the last seven
days. A file that fails is not used. A log that fails stops the command with an error.
`nvs pkg fetch --locked` and `nvs pkg vendor --locked` accept an older signature.

**The examples below** read a checkpoint, check its Ed25519 signature, and compute its root hash.
