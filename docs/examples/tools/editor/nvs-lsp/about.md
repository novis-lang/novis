`nvs lsp` is the language server that gives an editor its errors, completions and colours for Novis
code.

Your editor starts it. In a terminal it prints nothing and looks like it has stopped.

The server reports the errors that `nvs check` reports. It shows the documentation of the name
under the cursor and finds where that name is declared. It completes methods, constants, enum
cases, keywords and variables.

It offers quick fixes (edits that repair an error), such as `(int)$x` to `$x as int`. It also
renames, moves, inlines and deletes code.

When a `.nvs` file of your project changes, the server checks that file and the files that use a
changed declaration. When you type, it stops its work on the old text and checks the new text.

The server starts a second `nvs` process that does the checking. If the checking process crashes,
the server starts a new one with your open files. After 10 minutes
without work, the server also replaces the checking process. The old process ends, so the system
gets all of its memory back. When you replace the `nvs` binary, the server asks the editor to
restart it.

**Good to know:** while a file has a syntax error, the server reports only that error.
