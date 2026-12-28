Runs another program, waits until it ends, and returns its exit code and everything it printed.
The printed output is `tainted bytes`, because another program wrote it and it can be anything. Use
`as string` for text.

You give the name or the path of the program and an array of arguments, one in each element. A name
such as `git` is looked up in the folders of `PATH`. The program is started directly, never through
a shell. So a space or a `;` in an argument is only text, and it cannot start a second command.

On the command line, `run` can start any program by default. On a server, your Novis program needs the
capability `process.exec`. A capability is a permission in `nvs.toml`. It must name the program or its
folder. Otherwise `run` throws a `RuntimeError`. For a `.bat`, `.cmd` or `.ps1` file, `run` always
throws a `RuntimeError`. For a program that cannot be started, for example because it is missing, it
throws an `IOError`.

**The examples below** run a program and read its output, show a program that is not allowed, and
check whether a tool succeeded.
