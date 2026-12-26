A path-bearing capability resolves by one comparison: **canonicalise both sides, then compare whole
components.** Before either, the argument is judged by its text: a Windows alias
(`rule:errors/path-component-refusals`) is refused without a system call, because canonicalizing a
network path opens a connection to its host. Then each `..` is removed by text together with the name
before it. A traversal through `..` does not reach a root it was not already under, a symlink
planted under a granted root does not carry the root's grant to its target, and a sibling directory
whose name merely starts with the root's is not inside it. There is one implementation of this rule in
the tree, and adding a second is how one of the callers ends up accepting a symlink.

The granted roots are canonicalised **once, when the snapshot is built**: a root still spelled the way
the operator typed it is a comparison against the wrong thing, and doing it per call would put a
resolution on the grant side of every check.

A write to a file that does not exist yet cannot be canonicalised, and creating it to find out whether
creating it is allowed is obviously wrong. So the argument canonicalises its **deepest existing
ancestor** and re-appends the remainder, which has no `..` left in it.

**A `..` is removed by text because the file system's own answer tells what exists.** Linux and macOS
follow a `..` through the folder that is there, so `/srv/app/../secret/../app/a.txt` would resolve only
where `/srv/secret` exists. A visitor's path in `Core\IO::within` could then learn the host's folders.
By text the answer is the same either way, and Windows already reads a path like this. The cost is that
a `..` after a link removes the link's name and does not go to the parent of its target. So a door
opens or starts the path that was checked, never the path as written. **Declined:** refusing each path
with a `..`, which breaks the common `../shared/a.txt`, and removing it only where a folder is missing,
which still tells whether a link is there.

A granted root that does not exist yet — a socket nothing has bound — is resolved by that same walk,
so both sides are spelled by one resolution. A root left as typed could not match a canonical
argument wherever a directory above it is a symlink, as `/tmp` and `/var` are on macOS.
