A throw that no `catch` handles ends your program.

The program stops at the line that threw. Everything it printed before that line is still printed.
The exit status is 1. The error output gets a report with the error class, the message, and one line
for each function the throw passed through, innermost first.

On a server, the error ends only its own request, and the server continues. The client gets a response
with the status `500`. The response does not show the error. The report is in the server's log.

There is no global handler that catches everything for you and lets the program carry on. Catch the
error where you can do something about it, or let it end the program.

Two methods let you run your own code before the program exits. The function you give to
`Core\Fatal::onUncaughtThrow` gets the error. The function you give to `Core\Script::onExit` runs at
every ending, normal or not. Neither of them stops the ending, and the exit status is still 1.

**The examples below** show the plain ending first, then each of these two methods.
