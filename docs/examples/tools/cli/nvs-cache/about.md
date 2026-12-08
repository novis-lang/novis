`nvs cache` deletes compiled programs from the compile cache. The compile cache is the folder where
Novis keeps compiled code. It has one entry for each compiled source file.

`nvs cache gc` first deletes the entries that no compiled program uses, such as the code of a file
before you edited it. Then it checks the size of the cache. If the cache is larger than
`[opcache] file_cache_max_size` in `nvs.toml`, it deletes entries until the cache is at 80% of that
size. It deletes the least recently used entries first. `nvs cache clear` deletes every entry. The
next run of a deleted program compiles it again.

Both commands also delete temporary files that are older than one hour. A compile writes such a file
before it saves an entry. A compile that stopped can leave the file behind. A younger temporary file
can belong to a compile that is still running, so neither command deletes it.

Both commands print one line with the number of deleted files and the bytes they used. `--json`
prints the same result as one JSON document.
