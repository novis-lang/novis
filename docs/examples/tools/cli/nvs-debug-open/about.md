`nvs debug open` opens the debug viewer in your default browser and signs the browser in. You do
this once in each browser. The browser keeps a cookie for 400 days. With it, the browser is signed
in to every `nvs debug` that you run on this computer.

Each running `nvs debug` belongs to one project folder. The command opens the one whose project folder
is the current folder, or a folder that contains the current folder. When only one `nvs debug` runs,
the command opens that one. When several run and none is for this folder, the command prints their
project folders. It then exits with status `1`.

The token is a long random text that signs a browser in. `--new-token` creates a new token, so every
browser is signed out. A running `nvs debug` reads the
token when it starts, so the command lists each one that you must restart.

**Good to know:** when no browser can be started, for example over SSH, the command prints the
link. The link contains the token, so do not share it. The command first sends a request to the
viewer's address. It opens the link only when `nvs debug` answers. If the test of the address in
`[debug] url` does not work, the error message names that address.

**On Linux**, other user accounts can see the link that a browser is started with. So the command
starts your browser with a link that has a code in place of the token. The code works once, within
one minute, and only for your user account. When `[debug] url` is set or `nvs debug` runs in a
container, `nvs debug` cannot check the user account. On Linux, the command then starts no browser.
It prints the link with the token.

**The example below** shows the options of the command.
