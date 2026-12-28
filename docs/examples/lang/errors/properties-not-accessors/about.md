You read a caught error through its properties. There are no accessor methods.

`getMessage()`, `getPrevious()`, `getTrace()`, `getFile()`, `getLine()` and `getCode()` do not
exist. Write `$e->message` instead.

Every error has the same four properties. `message` is the text it was created with. `previous` is
the error that caused it, or `null`. `backtrace` lists the function that threw the error, then the
function that called it, and so on, with one line for each. `location` is the file and the line of the
`throw`. A `ParseError` also has `issues`, one entry for each problem the parser found. Each entry has a
`path` and a `message`. Every `message` is a `tainted string`, because it can contain text from
outside your program.

**Good to know:** an error has no error code. Its class tells you what kind of problem it is.

**The examples below** show where a throw came from and the list of problems in a parse error. One
builds a log line out of a caught error. The last one shows the error for `getMessage()`.
