`nvs check <file>` finds the errors in a program and runs nothing.

It checks the file and every file that the program loads through `require` and `autoload`. With no
error, it prints `no errors` and the exit status is `0`. Otherwise it prints every error, and the
exit status is `1`.

You can also check one class file that a program loads through `autoload`. The command finds that
program in the project folder and uses its `autoload` lines.

`nvs check <folder>` checks every file in the folder once, even when many programs load it.

Each error has a code, a message, and the file, line and column. A code is a letter and four
digits: `E` for an error, `W` for a warning and `I` for an info. A code never changes, so you can
search for it.

An info shows a clearer way to write a line, and gives it as a fix. `nvs check --fix` applies the
fix. Warnings and infos are printed, and they do not change the exit status.

`--autoload-map` prints each `autoload` prefix with its folders and their features.
