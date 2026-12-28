Opens a file and returns a handle that reads or writes it a part at a time.

`Core\IO::open` takes the path and a `Core\IO::FileMode`. The mode says what the handle can do:

- `Read` reads a file that must already exist.
- `Write` creates the file, or empties it if it is already there.
- `Append` writes at the end of the file and keeps what it has.
- `ReadWrite` reads and writes, creates the file if it is not there, and keeps what it has.

The result is a `Core\IO\File`. Call `close` when you are done. Handles that are still open at the
end of the program are closed for you.

On a server, one request can have at most 4,096 files, connections and pipes open. The operating
system also has a limit for the whole server. If that limit is below 16,384, one request can have a
quarter of it. Opening one more file throws an `IOError`.

A program you start from the command line may open any file in every mode. On a server, these files
need no capability (a permission in `nvs.toml`):

- In the application folder, `Read` works for every file except `nvs.toml` and names that start with `.`.
- In a folder that `Core\IO::createTemporaryDirectory` made, every mode works.

For any other path, `Read` needs the `fs.read` capability. `Write` and `Append` need `fs.write`, and
`ReadWrite` needs both. Without the capability, `open` throws a `RuntimeError`. When the file cannot be
opened, for example because it does not exist, `open` throws an `IOError`.
