`nvs check <file>` finds the errors in a program and runs nothing.

It checks the file and every file that the program loads through `require` and `autoload`. When
there is no error, it prints `no errors` and the exit status is `0`. When there are errors, it
prints every one of them and the exit status is `1`. Nothing runs, so the command is safe to use
from an editor, a commit hook or a build server.

You can also check one class file that a program loads through `autoload`. The command finds that
program in the project folder and uses its `autoload` lines.

`nvs check <folder>` checks every file in the folder once, even when many programs load it.

`nvs check` saves its results on disk. A second check uses them for each file that did not change.
So it checks only the files that your changes can affect.

Each error has a code, a message, and the file, line and column. A code is `E` and four digits for
an error, and `W` for a warning. A code never changes, so you can search for it.

`--autoload-map` prints each `autoload` prefix with its folders and their features.
