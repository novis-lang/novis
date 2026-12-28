The server saves the compiled code on disk. In development mode, a new start with no changed file
uses that code and compiles nothing.

When it has no work, the server gives memory back to the system. After 30 seconds with no request,
each worker thread returns the memory that it no longer uses.

After 10 minutes with no request, the server closes every connection it kept open for reuse, such
as a database connection. The next request opens a new connection.

In development mode, the server also unloads each program that no request used in those 10
minutes. An unloaded program has no compiled code in memory. In production, the server unloads a
program after one hour with no request. The next request to an unloaded program compiles it again
and reuses the code saved on disk. That one request is slower. A program that a `[[schedule]]`
entry names is never unloaded, so each scheduled run starts on time.

On Linux and macOS, the system limits how many files and connections a process may have open. The
soft limit is the one in use, and the hard limit is the highest value it may get. When the server
starts, it raises its soft limit to the hard limit. On macOS, it raises the soft limit to 10,240 at
most.

Memory does not grow with the number of requests, reloads or scheduled jobs. After many of them,
the server uses the same memory at rest as after the first one.
