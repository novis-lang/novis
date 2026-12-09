`nvs code` prints information about the code of the project you are in, and it can change that code
for you.

`refs`, `calls`, `impls` and `types` show where a name is used, which methods call a method, and
which type a variable has. `unused` lists each declaration that nothing uses, and `delete` deletes one.

`rename` renames a name everywhere. `nvs code rename 'Shop\Cart' 'Shop\Billing\Cart'` moves a class
to another namespace. `rename --from <file>` applies a list of renames in one change. `move` moves a
file or a method. `extract` writes a new variable, method or interface. `inline` replaces a variable
or a call with its value. `signature` changes a method's parameters at every call. `implement` and
`order` write missing methods and sort class members.

Each command that changes files takes `--dry-run` and `--json`. If the new code would not compile,
or a file changes while the command runs, the command changes nothing and prints why. It also
changes nothing if an edit would change a file of a fetched package under `vendor`. Each file is
written whole or not at all, and it keeps its permissions. When project
files have errors, every command prints a warning with their names.

**Good to know:** write the name with its namespace, in single quotes. Without the quotes, the shell
removes the backslashes and the name matches nothing.
