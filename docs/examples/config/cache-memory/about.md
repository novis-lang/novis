Sets the size limit and the wait time of the memory cache, the one `Core\Cache::memory` uses.

The memory cache is one store in this server process. Every core of the server uses the same store.
`max_size` is how much memory all its values may use together. The default is `32M`. Each entry
uses the size of its value, the size of its key and about 430 bytes more. When a new value does not fit, the value written longest ago is
forgotten.

`fill_wait` is for `getSecret`, the method that reads an encrypted value, such as an access token. The
method can also fetch a secret that is not in the cache. When two requests need the same missing secret,
one request fetches it and the other waits. `fill_wait` is the longest time it waits. The default is `5s`. After that time, the waiting request gets a
`TimeoutError`.

**Good to know:** only the person who runs the server may set these two values. A `fill_wait` of zero is
not allowed, and the server does not start with one.
