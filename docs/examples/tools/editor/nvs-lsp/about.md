`nvs lsp` is the language server that gives an editor its errors, completions and colours for Novis
code.

Your editor starts it. In a terminal it prints nothing and looks like it has stopped.

The server reports the errors that `nvs check` reports. For example, the `[grants]`
table in `package.toml` says what each namespace may use, such as `fs.read`. A call to something its
namespace may not use has error `E0658`.

The server shows the documentation of the name under the cursor and finds where that name is
declared. It completes names and keywords.

It offers quick fixes (edits that repair an error), such as `(int)$x` to `$x as int`. It also
renames, moves, inlines and deletes code. When a route in a file has no path, the server can write
one for it.

When a `.nvs` file of your project changes, the server checks that file and the files that use a
changed declaration. When you stop typing, the server checks the new text.

A second `nvs` process does the checking. If it crashes, the server starts a new one with your open
files. When you replace the `nvs` binary, the server asks the editor to restart it.

**Good to know:** while a file has a syntax error, the server reports only that error.
