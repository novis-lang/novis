A reload can arrive while the server compiles a program. If no file changed after that compile
started, the reload waits for it. If a file changed, the server stops that compile and starts a new
one.

Memory does not grow with the number of reloads. After many reloads, the server uses the same memory
at rest as after the first reload.

In development mode, the server keeps the check results of each file, so the next reload checks only
the changed files. After 10 minutes with no reload and no request, the server frees these results.
It saves them on disk first, so the next reload reads them back from there.
