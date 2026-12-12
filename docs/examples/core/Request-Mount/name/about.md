Returns the name of the mount that the request came through, or `null` when the mount has no name.

A mount connects an address prefix, such as `/admin`, to a folder with a program. Each mount is one
`[[server.mount]]` block in the server configuration, and `name = "admin"` gives it a name. When
two mounts serve one program, `Core\Request::mount()->name()` tells the program which one it is.

One block can serve many folders with a pattern, such as `scan = "*/public/index.nvs"`. The
folder name that `*` matches, such as `Acme`, is a capture. In the block's `prefix` and `name`,
`{1:lower}` is the first capture in lower case. So `name = "shop_{1:lower}"` gives `shop_acme`.

A name has only ASCII letters, digits and `_`, and does not start with a digit. Upper and lower case
are different, so `Shop` and `shop` are two names.

The person who runs the server writes the name, and a client cannot change it. So the string is not
tainted. Tainted is the type for data from outside the program.

**The examples below** show two mounts, a mount without a name, and a capture.
