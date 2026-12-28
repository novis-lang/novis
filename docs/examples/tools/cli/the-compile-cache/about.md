Novis stores compiled code on disk, so a program is not compiled again at every start.

The cache has one entry for each source file. When you change the code of a file or update `nvs`,
Novis makes a new entry and does not use the old one. So you do not need to clear the cache after a
change. After an edit inside one function, only that function is compiled again.

The cache also keeps the errors and warnings of each file. `nvs check`, `nvs run`, `nvs test`,
`nvs serve` and the editor share these. For example, `nvs check` saves its results. If you then start
`nvs run`, it checks only the files that changed after that. The editor saves its results for a file
when you save the file.

`[opcache] file_cache_dir` sets the directory. The default is the `cache` folder in `.nvsdata`, next
to the `nvs` program. `[opcache] file_cache = false` turns the cache off.

**Good to know:** the directory and its parent must belong to the account that runs
`nvs`. No other ordinary account may write to them. If a directory fails this check, `nvs` prints a
warning and compiles the program at every start. After you repair the directory, run
`nvs cache clear`, because another account may have changed files in it.
