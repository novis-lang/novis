Sets the size limit and the wait time of the memory cache, the one `Core\Cache::memory` uses.

The memory cache is one store in this server process. Every core of the server uses the same store.
`max_size` is how much memory all its values may use together. The default is `32M`. Each value counts
with its key and about 430 bytes more. When a new value does not fit, the value written longest ago is
forgotten.

`fill_wait` is the longest time a request waits for a secret that another request is fetching. Two
requests may need the same secret when the cache does not have it. Then one request fetches it, and the
other waits for the result. The default is `5s`. After that time, the waiting request gets a
`TimeoutError`.

**Good to know:** only the person who runs the server may set these two values. A `fill_wait` of zero is
not allowed, and the server does not start with one.
