`nvs check <file>` finds the errors in a program and runs nothing.

It checks the file and every file that the program loads through `require` and `autoload`. With no
error, it prints `no errors` and the exit status is `0`. Otherwise it prints every error, and the
exit status is `1`.

You can also check one class file. The command finds the program that loads it with `autoload` and
uses its `autoload` lines.

`nvs test <folder>` loads all files of the folder together. So a test file without `require` or
`autoload` is checked with the other files of its folder, and their classes are found.

`nvs check <folder>` checks every file in the folder once, even when many programs load it.

Each error has a code, a message, and the file, line and column. A code is a letter and four
digits: `E` for an error, `W` for a warning and `I` for an info. A code never changes.

An info shows a clearer way to write a line. `nvs check --fix` applies it. Warnings and infos do not
change the exit status.

`--autoload-map` prints each `autoload` prefix with its folders and their features.
