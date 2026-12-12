`nvs code` prints information about your project's code and can change it.

`refs` shows where a name is used, and `calls` shows which methods call a method. `impls` lists the
classes that extend or implement a type. `types` shows the type of each variable in a file. `unused`
lists what nothing uses.

`rename` changes a name everywhere it is used, and can move a class to another namespace. Other
commands move a file or a method, change a method's parameters at every call, or delete code.

If the new code would not compile, a command changes nothing and prints why. When a file changes
while the command runs, it also changes nothing. Each file is written whole or not at all.

`nvs code` saves an index of the project, a list of every name and where it is used. It keeps it in
the data folder, where Novis keeps its files. When that folder cannot be written, it uses your cache
folder and prints one line with both folders.

**Good to know:** write the name with its namespace, in single quotes. Without the quotes, the shell
removes the backslashes and the name matches nothing.
