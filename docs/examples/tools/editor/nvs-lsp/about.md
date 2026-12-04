`nvs lsp` is the language server that gives an editor its errors, completions and colours for Novis
code.

Your editor starts it. In a terminal it prints nothing and looks like it has stopped. It takes no
arguments.

The server reports the errors that `nvs check` reports. It shows the documentation of the name
under the cursor and finds where that name is declared. It completes methods, constants, enum
cases, keywords and variables, and it gives the outline of a file.

It offers quick fixes (edits that repair an error). One fix rewrites `(int)$x` to `$x as int`. It
also renames, moves, inlines and deletes code. If the new code would not compile, it changes
nothing.

The server watches the `.nvs` files of your project. When a file changes, the server checks that
file and the files that use a changed declaration. When the server starts on a project that did not
change, it checks no file.

When you type, the server stops its work on the old text and checks the new text.

When you stop working, the server gives memory back.

**Good to know:** while a file has a syntax error, the server reports only that error.
