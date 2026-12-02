The VS Code extension is what you install to write Novis in VS Code.

It colours a `.nvs` file when the file opens. It then starts `nvs lsp` and shows what that server
returns: errors, completions, documentation and the place where a name is declared. You install it
from the VS Code Marketplace or from Open VSX. Its id is `novis-lang.nvs` in both.

The extension uses the colours of your theme. `nvs.path` is the path to the `nvs`
binary. When it is empty, the extension finds `nvs` on `PATH`. When `nvs.lsp.enable` is `false`, no
server runs and the file has only its basic colours. The command **Novis: Restart Language Server**
stops the server and starts it again.

In the file list, a file with one class shows `C` beside its name, and a file with routes shows `R`.

**Good to know:** the editor blurs a value that is written to a `secret` variable. Put the cursor
in the value to read it. The blur updates after each answer from the server. Search results, the diff view and a copy show the real text.
`nvs.secrets.redact` turns the blur off.
