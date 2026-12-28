Says what a program is allowed to do. A capability is one permission, such as reading files or
connecting to a host. Each key of this block is one capability.

Some keys have a default, and the default depends on the kind of run. A command-line run, such as
`nvs run`, reads and writes any file. Server work, such as a request, reads only the application
folder. This is the folder of the program file that the server runs, or the `root` of its `[[app]]`
block. A key with no default allows nothing until you write it.

No program can use the folder that `[opcache] file_cache_dir` names, or `cache` and `run` in the data
folder. The data folder is where Novis keeps its own files.

A key you write replaces its default completely. `[]` allows nothing. A list allows only what it
names, such as the folders a program may read or the hosts it may connect to. `true` allows
everything of that kind, such as every folder. Some keys do not accept `true`.

**Good to know:** a program can read its own capabilities, but it cannot change them.
