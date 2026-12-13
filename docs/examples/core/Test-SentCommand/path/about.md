`path()` returns the path of one command that your program ran in a test. You get the command from
`Core\Test::sentCli()`. It lists the commands that ran after the first `Core\Test::answerProcess`
call.

The result is the path exactly as your code passed it to `Core\Process::run` or
`Core\Process::spawn`. It is not changed to a full path. So `git` stays `git`, and `/usr/bin/git`
stays `/usr/bin/git`. This lets a test check which program the code chose to run.

**The examples below** show how to read one path, that a path stays as it was written, and a test
that checks a class runs the program from its setting.
