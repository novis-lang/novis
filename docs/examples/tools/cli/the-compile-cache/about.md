Novis stores compiled code on disk, so a program is not compiled again at every start.

The cache has one entry for each source file. The name of an entry is made from the code of the
file's functions and the `nvs` program. A changed function gives a new name, so you never clear the
cache. After an edit inside one function, only that function is compiled again.

The cache also keeps the errors and warnings of each file. `nvs check`, `nvs run`, `nvs test`,
`nvs serve` and the editor share these. For example, `nvs run` after `nvs check` checks no file that
did not change. The editor saves them when you save a file.

`[opcache] file_cache_dir` sets the directory. The default is the `cache` folder in `.nvsdata`, next
to the `nvs` program. `[opcache] file_cache = false` turns the cache off.

**Good to know:** the directory and its parent must belong to the account that runs
`nvs`. No other ordinary account may write to them. If a directory fails this check, `nvs` prints a
warning and compiles the program at every start. After you repair the directory, run
`nvs cache clear`, because another account may have changed files in it.
