Returns the name of the mount that the request came through, or `null` when the mount has no name.

A mount connects an address prefix, such as `/admin`, to a folder with a program. Each mount is one
`[[server.mount]]` block in the server configuration. You give a mount its name in that block:
write `name = "admin"`.

Two mounts can run the same program at two addresses. The program reads `name()` and acts
differently at each one.

A prefix can be a pattern, such as `/{1:lower}`. A pattern serves many folders: `/acme` serves the
folder `Acme`. The part of the folder name that the pattern matched is a capture. The mount name can
contain a capture: `name = "shop_{1:lower}"` gives the name `shop_acme`. A name has only ASCII letters,
digits and `_`, and it does not start with a digit. Two mounts cannot have the same name. The name
is returned exactly as it is written, with its case, so `Shop` and `shop` are two different names.

The string is not tainted. The person who runs the server wrote it, so you can use it like any other
string in your program.

The client chooses the address it sends a request to. The client cannot change the name of the
mount that serves that address.

**The examples below** show one program that acts differently at two mounts, a mount without a name,
and a name that contains a capture from a pattern.
