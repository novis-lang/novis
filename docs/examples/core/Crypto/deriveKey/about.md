Turns a password into a key with a slow calculation.

A password is short and people reuse it, so do not use it as a key directly. This method calculates a
key of 32 bytes from it. The calculation repeats many times, so an attacker needs a long time to guess
passwords.

You give it three things: the password, a salt, and how many rounds to run. A salt is random bytes that
make the key different for each password, even when two people choose the same one. It has at least 16
bytes. Make a new one for each password with `Core\Random::bytes(16)`. The salt is not a secret.

The number of rounds is between 100,000 and 2,000,000. Use 600,000 or more for a new key. Store the
salt and the number of rounds, because you need both to make the same key again.

The same password, salt and number of rounds always give the same key.

**Good to know:** use this method for a value that a person typed. For a value that is already
random, such as a shared secret, use `Core\Crypto::expandKey`.
