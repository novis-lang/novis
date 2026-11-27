Reads a text file one line at a time.

`Core\IO::lines` opens the file when you call it. Each step of a `foreach` loop reads one line, so a
file larger than the memory limit can be read. Each line comes without its line break. A line ends
at `\n`, at `\r\n` or at a single `\r`. A line break
at the end of the file does not add an empty last line.

The result can be read only once. After a `break`, a second loop goes on where the first one
stopped. Call `lines` again to start from the first line. The file is closed at its last line or
at an error. After a `break`, it is closed when the program no longer uses the result.

`lines` throws an `IOError` when the file does not exist or cannot be opened. A line that is not
valid UTF-8 text throws an error inside the loop, at that line.

On a server, a program may read only the files in its application folder, except `nvs.toml` and
names that start with `.`. Any other path needs the `fs.read` capability. Without it, `lines`
throws a `RuntimeError`.
