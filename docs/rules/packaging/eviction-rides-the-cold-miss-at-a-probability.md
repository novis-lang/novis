A content-addressed entry never needs invalidating for correctness, only for growth: the key covers
every input to a compile, so changing any of them produces ordinary misses and no invalidation pass
exists. Eviction is therefore purely a size question, and it hangs off the **miss**. Once a compile has
made its last write — already the expensive path, on the compile pool — it rolls once, with a small
configured probability, and on a hit the writer walks the cache directory's total size and, if it is
over the configured cap, deletes oldest-by-`mtime` entries down to a hysteresis floor below the cap, so
a cache hovering at the boundary does not walk on every subsequent miss.

**One roll per compile, after its last write.** A store does not roll. A compile that writes a hundred
files rolls once, and a roll between a compile's entries and the program list that names them would
delete those entries as unnamed. The caller that ends a compile's writes rolls: the compile that wrote
its code, a server once a unit's records and code are written after its swap, and an extension
module's compile.

**A read keeps an entry's place.** A load that verifies an entry whose `mtime` is older than one day
sets it to now, so oldest-by-`mtime` is the order of last use, and an entry read every day is never
evicted before one written yesterday and never read. **Cost:** at most one open and one metadata write
per entry per day.

The probability is `opcache.file_cache_gc_probability` over `opcache.file_cache_gc_divisor`; the cap is
`opcache.file_cache_max_size`. **A warm hit never performs a directory walk, and pays nothing beyond
one `stat` of its file, verify-then-map and that daily move.**

The cache may transiently sit above its cap between the misses that happen to roll a sweep. That is the
accepted trade, bounded by how unlikely a long silent stretch of pure hits is, and correctable at any
time through `rule:packaging/nvs-cache-gc-and-clear-are-the-deterministic-escape`.
