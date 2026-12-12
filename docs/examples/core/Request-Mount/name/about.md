Returns the name of the mount that the request came through, or `null` when the mount has no name.

You give a mount its name in the server configuration. Write `name = "admin"` in its
`[[server.mount]]` block.

One program can then serve two addresses and act differently at each one. A mount with a pattern
can put its captures into the name, such as `name = "shop_{1:lower}"`. A name has only ASCII letters,
digits and `_`, and it does not start with a digit. Two mounts cannot have the same name. The name
is returned exactly as it is written, with its case, so `Shop` and `shop` are two different names.

The string is not tainted. The person who runs the server wrote it, so you can use it like any other
string in your program.

**In plain words:** the address is a door, and the name is a label that the owner put on it. The
client picks a door, but the client cannot change the label.

**The examples below** show one program that acts differently at two doors, a mount without a name,
and a name that contains a capture from a pattern.
