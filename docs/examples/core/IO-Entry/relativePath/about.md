Returns the path of a file or folder relative to the folder that `Core\IO::walk` started at.

For the file `photos/2024/beach.jpg`, a walk of `photos` gives `2024/beach.jpg`. For an entry
directly in the start folder, `relativePath()` returns only its name. The path never starts with a
separator, so you can join it to another folder with `Core\Path::join`.

The folder names are separated by `Core\Path::SEPARATOR`. That is `\` on Windows and `/` on other
systems. To show the same text on every system, replace it with `/` using `Core\Str::replace`.

**The examples below** list a folder tree, walk a sub-folder, and copy a tree into a backup folder
with the same folders.
