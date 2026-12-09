`nvs code` prints information about your project's code and can change it.

`refs`, `calls`, `impls` and `types` show where a name is used, which methods call a method, and
which type a variable has. `unused` lists each declaration that nothing uses, and `delete` deletes one.

`rename` renames a name everywhere. `nvs code rename 'Shop\Cart' 'Shop\Billing\Cart'` moves a class
to another namespace. `rename --from <file>` applies a list of renames in one change. `move` moves a
file or a method. `extract` writes a new variable, method or interface. `inline` replaces a variable
or a call with its value. `signature` changes a method's parameters at every call. `implement` and
`order` write missing methods and sort class members.

Each command that changes files takes `--dry-run` and `--json`. If the new code would not compile,
or a file changes while it runs, the command changes nothing and prints why. It does the same for an
edit to a package in `vendor/`. Each file is written whole or not at all. Every command warns you
about project files with errors.

**Good to know:** write the name with its namespace, in single quotes. Without the quotes, the shell
removes the backslashes and the name matches nothing.
