`nvs debug open` opens the debug viewer in your default browser and signs the browser in. You do
this once in each browser. The browser keeps a cookie for 400 days. With it, the browser is signed
in to every `nvs debug` that you run on this computer.

The command opens the `nvs debug` of the current folder. Its project folder is the current folder,
or a folder that contains it. When only one `nvs debug` runs, the command opens that one. When
several run and none is for this folder, the command prints their project folders. It then exits with
status `1`.

`--new-token` creates a new token, so every browser is signed out. A running `nvs debug` reads the
token when it starts, so the command lists each one that you must restart.

**Good to know:** when no browser can be started, for example over SSH, the command prints the
link. The link contains the token, so do not share it. The command first sends a request to the
address, and it opens the address only when `nvs debug` answers. If it cannot test the address in
`[debug] url`, the error message names that address.

**On Linux**, other user accounts can see the link that a browser is started with. So this link has
a code in place of the token. The code works once, within one minute, and only for your user
account. When `[debug] url` is set or `nvs debug` runs in a container, `nvs debug` cannot see which
user account opens the link. The command then starts no browser. It prints the link with the token.

**The example below** shows the options of the command.
