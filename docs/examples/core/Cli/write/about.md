Writes text to one of the terminal's standard streams.

Every program has two output streams. Standard output carries the result. Standard error carries the
messages meant for the person running the program. `Core\Cli::write` writes to standard output. With
`{ stream: Core\Cli::Stream::Err }`, it writes to standard error. So you can send the result to a file
and still see the progress messages on the screen.

`Core\Cli::write` adds no newline, so several calls can write one line. With `{ newline: true }`, it
adds a newline after the text.

A control character in a `string` can change what the terminal shows. It is replaced by a visible
character that does nothing. `Core\Cli::escape` makes the same replacement. A `Core\Cli\Text` is text
with colors or other styles, and it is written unchanged.

**Good to know:** a program cannot write to standard input, so `Core\Cli::Stream::In` throws an
error. In a web request, standard output is the page. The text is then escaped as HTML, the same as
with `echo`.

**The examples below** build a line from pieces, send progress to standard error, and print a report
whose columns line up.
