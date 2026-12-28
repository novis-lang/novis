Writes a value into a cache store under a key.

`put` copies the value into the store. The copy is complete, so a change to your own variable after
the write does not change what is stored. If the key already has a value, the new value replaces it.
The old value then uses no space in the store.

Some values cannot be stored: a function, a `secret` and a `Core\Task\Channel`. An array that contains
one of them cannot be stored either.

You can give the value a lifetime with the `ttl` option, for example `{ ttl: 10m }`. After that time
the key returns `null` again. Without a lifetime the value stays until the store needs the room or
your program removes it.

Every store has a size limit. When a new value does not fit, the store forgets the value written
longest ago. So any key may return `null` at any time, and your program must be able to build the
value again.

Two applications that use the same shared store see each other's values. Start each key with the name
of your application, such as `shop:user:42`, to keep them apart. `Core\Cache::memory()` keeps each
application apart without this.

**The examples below** start with a write and a replacement. The second one gives a value a lifetime.
The third one stores the data of each user under a separate key.
