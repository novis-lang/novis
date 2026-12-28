The `[grants]` table says which capabilities the code in each namespace may use. A capability is a
right such as `fs.read` or `net.connect`. The table is in the `package.toml` file beside the entry
file of your application.

Each key is a namespace, and each value is a list of capabilities. `'Shop\Catalog'` matches only that
namespace. `'Shop\Catalog\*'` also matches every namespace below it. An empty list gives no
capability.

The check happens when the program compiles. A call compiles only if the calling namespace has the
capability it needs. The two exceptions are explained below. When several keys match, the longest key
wins. A namespace that no key matches has every capability of the application.

`Core\Env::get` needs `env`. `spawn script`, `Core\Queue::push` and methods such as
`Core\Socket::upgrade` need `script.spawn`.

Some options need one more capability. For example, `tlsVerify: false` needs `tls.insecure`, and
`connectTo` needs `net.connect_to`. The page of each method says which options these are.

The first exception is SQLite. `Core\Db::open` compiles without `fs.write`, but opens a SQLite file
read-only.

A package lists the capabilities it needs in its own `package.toml`. The block `[capabilities]`
there has two keys, `required` and `optional`. In your application, the `[grants]` table needs a
line for the namespace of the package. This line must list each capability that is in `required`.
Without it, the program does not compile.

The second exception is a capability in `optional`. The program compiles when your line does not list
it. A call that needs it then throws a `RuntimeError`, and `Core\Cap::has` returns `false`.

**Good to know:** `[grants]` only takes capabilities away. The `[capabilities]` block of `nvs.toml`, or
its defaults, must allow the capability too.
