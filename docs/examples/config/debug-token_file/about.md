The file with the token that opens the debug viewer. There is no default.

`nvs debug` always needs a token, on every address. Without this setting, Novis creates one random
token for your user account. Every `nvs debug` you run uses it. `nvs debug open` opens the viewer
in your browser with the token, and the browser keeps it in a cookie. So you sign in once, for every
`nvs debug` on your computer. `nvs debug open --new-token` creates a new token.

Set this when you want to choose the token yourself. The file contains the token on one line. The
token has at least 16 characters. Each character is a letter, a digit, `-`, `_`, `.` or `~`. If the
token is not valid, `nvs debug` stops with an error. If the file does not exist, `nvs debug` prints a
warning and uses the token it created.

`nvs debug` reads this setting when it starts. A program cannot change it.
