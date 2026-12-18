`nvs code` prints information about your project's code and can change it.

`refs` shows where a name is used, and `calls` shows which methods call a method. `reach` lists
every route and test that can run a method. `impls` lists the classes that extend or implement a
type. `types` shows the type of each variable in a file. `unused` lists what nothing uses.

`rename` changes a name everywhere it is used, and can move a class to another namespace. It also
changes a route path that follows the folder's `routePath` pattern, and the old URL then redirects
to the new one. `fill-paths` writes a `path` for each `#[Core\Route]` that has none. Other commands move code,
change the parameters of a method, or delete code.

If the new code would not compile, or a file changes while the command runs, nothing changes. Each
file is written whole or not at all.

`nvs code` saves an index of every name in the data folder. When it cannot write there, it uses
your cache folder.

**Good to know:** write the name with its namespace, in single quotes. Without the quotes, the shell
removes the backslashes and the name matches nothing.
