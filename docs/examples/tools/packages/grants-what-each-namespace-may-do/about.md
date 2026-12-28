The `[grants]` table says which capabilities the code in each namespace may use. A capability is a
right such as `fs.read` or `net.connect`. The table is in the `package.toml` file beside the entry
file of your application, or in a folder above it.

Each key is a namespace, and each value is a list of capabilities. `'Shop\Catalog'` matches only that
namespace. `'Shop\Catalog\*'` also matches every namespace below it. An empty list gives no
capability. When several keys match, the longest key wins. A namespace that no key matches has every
capability of the application.

The check happens when the program compiles. A call that needs a missing capability is the error
`E0658`.

A package lists the capabilities it needs in its own `package.toml`. Your line for the package must list
each one in `required`. The program also compiles when your line leaves out one in `optional`. A call
that needs it then throws a `RuntimeError`, and `Core\Cap::has` returns `false`.

**Good to know:** `[grants]` only takes capabilities away. The `[capabilities]` block of `nvs.toml`, or
its defaults, must allow the capability too. Without `fs.write`, `Core\Db::open` compiles but opens a
SQLite file read-only.
