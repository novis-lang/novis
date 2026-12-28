Checks that a file name stays inside one folder, and returns its full path.

`Core\IO::within($base, $path)` joins `$path` to the folder `$base` and resolves the result. It
removes every `..` together with the name before it, and then follows every symbolic link. If the
final path is inside `$base`, the method returns it. If it is outside, the method throws a
`RuntimeError`. The file itself does not need to exist yet, so you can check a name before you
create the file.

Use it for a file name that comes from a form or a URL. A name like
`../../config.toml` then cannot reach a file outside the folder. The returned path is safe to
pass to `Core\IO::readText`, `Core\IO::write` and the other file methods.

`within` throws an `IOError` when `$base` does not exist. A `$path` with more than 98,301 bytes
throws a `RuntimeError`, because no system can open such a path.

A program you start from the command line may read any path. On a server, a program may read only
the files in its application folder, except `nvs.toml` and names that start with `.`. It may also read
a folder that `Core\IO::createTemporaryDirectory` made. Any other path needs the `fs.read` capability
(a permission in `nvs.toml`). This is true for `$base` and for the joined path.

**In plain words:** it checks that a name stays inside one folder. A name that leads out of the
folder throws an error.
