The script that Novis runs when a request fails, or when a program started with `nvs run` fails.

A program can register its own handler for a failure. If that handler works, Novis does not run this
script. The script runs when the program has no handler, or when its handler fails. It also runs
after an internal error. On a server, it also runs when a request's program does not compile. It
gets a report of the failure as its argument.

Because it runs when the request is already out of room, it is not funded by that request. It gets a
small allotment of its own, sized once per worker, and the two keys beside it say how large.

Naming it is the operator's alone: a program able to choose who reports its failure could choose
somebody who reports nothing.

The example prints what is on duty in this checkout and shows both halves of that split.
