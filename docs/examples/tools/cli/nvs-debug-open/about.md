`nvs debug open` opens the debug viewer in your default browser and signs the browser in. A
cookie keeps the browser signed in for 400 days, in every `nvs debug` on this computer.

Each running `nvs debug` belongs to one project folder. The command looks for an `nvs debug` of the
current folder, or of a folder above it. When only one `nvs debug` runs, the command opens that one.
When several run and none is for this folder, the command prints their project folders. It exits
with status `1`.

When no browser can be started, for example over SSH, the command prints the link. Do not share it. It
contains the token, a long random text that signs a browser in.

If somebody else has seen your link, run `nvs debug open --new-token`. It signs every
browser out. Then restart each `nvs debug` that the command lists.

**Good to know:** on Linux, other user accounts can see the link that a browser is started with. So the
command uses a code in place of the token. The code works once, within one minute, and only for your
user account.
