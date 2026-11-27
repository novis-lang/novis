Returns the name of a file or folder that `Core\IO::walk` found, without the folders above it.

The name is the last part of `relativePath()`. For `2024/beach.jpg`, the name is `beach.jpg`. For a
folder, it is the folder's own name, such as `2024`. The name never contains a separator, which is
the `/` or `\` between folder names.

Use the name to check a file's extension, or to find a file with a known name anywhere in a tree.
Use `path()` to open the file, because the name alone does not say which folder it is in.

**The examples below** print the names in a photo folder, compare a name with its relative path,
and stop the walk at the first file with a given name.
