An extension can read files, write files and send HTTP requests only when all of these allow it:

- **The server.** The person who runs it writes `grants` on the extension's `[[extension]]` entry in
  `nvs.toml`. `read` and `write` are lists of folders, and `connect` is a list of hosts. An entry
  without `grants` gives no files and no hosts.
- **The extension.** Its author lists the files and hosts that it needs in the manifest, a description
  inside the `.nvsx` file. `nvs ext inspect` prints this list.
- **The program.** An extension never reaches more than the program that calls it.

A package is a folder of code with its own `package.toml`. When a package calls the extension, it needs a
line in `[grants]`, in the `package.toml` of your application. The line lists `fs.read` for an extension
that reads, and `net.connect` for one that connects. An extension that writes also needs `fs.write`.

**Good to know:** an extension cannot use `..` or a symbolic link to open a file outside a granted
folder. No grant opens the folder where Novis stores compiled code.
