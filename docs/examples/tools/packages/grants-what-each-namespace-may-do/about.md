The `[grants]` table says which capabilities the code in each namespace may use. A capability is a
right such as `fs.read` or `net.connect`. The table is in the `package.toml` file beside the entry
file of your application.

Each key is a namespace, and each value is a list of capabilities. `'Shop\Catalog'` matches only that
namespace. `'Shop\Catalog\*'` also matches every namespace below it. An empty list gives no
capability.

The check happens when the program compiles. A call compiles only if the calling namespace has the
capability it needs. When several keys match, the longest key wins. A namespace that no key matches
has every capability of the application.

`Core\Env::get` needs `env`. `spawn script`, `Core\Queue::push` and the `upgrade` methods need
`script.spawn`.

Some options need one more capability. For example, `tlsVerify: false` needs `tls.insecure`, and
`connectTo` needs `net.connect_to`. The page of each method says which options these are.

A package lists the capabilities it needs in its own `package.toml`. Your application's `[grants]`
line for the package must list each capability in `required`. Without it, the program does not
compile.

The line may leave out a capability in `optional`. The program then compiles, but a call that needs
the capability throws a `RuntimeError`. The package can test this first: `Core\Cap::has` returns
`false`.

**Good to know:** the table only takes capabilities away. A call also needs the capability in
`nvs.toml`.
