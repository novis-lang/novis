Opens a file and returns a handle that reads or writes it a part at a time.

The `Core\IO::FileMode` says what the handle can do:

- `Read` reads a file that must already exist.
- `Write` creates the file, or empties it if it is already there.
- `Append` writes at the end of the file and keeps what it has.
- `ReadWrite` reads and writes, creates a missing file, and keeps what the file has.

The result is a `Core\IO\File`. Call `close` when you are done.

On a server, one request can have at most 4,096 files, connections and pipes open. If the server may
open fewer than 16,384, the limit is a quarter of that. One more throws an `IOError`.

A program on the command line may open any file. On a server, these files need no capability (a
permission in `nvs.toml`):

- `Read` in the application folder, except `nvs.toml` and names that start with `.`
- every mode in a folder that `Core\IO::createTemporaryDirectory` made

Any other path needs `fs.read` to read and `fs.write` to write. Without it, `open` throws a
`RuntimeError`. A missing file throws an `IOError`.
