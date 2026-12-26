`nvs debug open` opens the debug viewer in your default browser and signs the browser in. You do
this once in each browser. The browser keeps a cookie for 400 days. With it, the browser is signed
in to every `nvs debug` that you run on this computer.

The command opens the service of the current folder. This is a service that `nvs debug list`
tested, whose project folder is the current folder or contains it. When only one service runs, the
command opens that one. When several run and none is for this folder, the command prints their
project folders and exits with status `1`.

`--new-token` creates a new token, so every browser is signed out. A running `nvs debug` reads the
token when it starts, so the command lists each service that you must restart.

**Good to know:** when no browser can be started, for example over SSH, the command prints the
link. The link contains the token, so do not share it. The command opens only an address that was
tested. When `[debug] url` names an address that was not tested, the error message names it.

**On Linux**, other user accounts can see the link that a browser is started with. So this link has
a code in place of the token. The code works once, within one minute, and only for your user
account. When the service cannot check the account, the command starts no browser and prints the
link with the token. This happens when `[debug] url` is set, or when the service runs in a
container.

**The example below** shows the options of the command.
