Names a place in your code where a developer can start recording requests from the debug viewer.

`Core\Debug::recordIfArmed` takes a point name, such as `checkout`. Until a developer starts a
capture for that name in the viewer, the call does nothing and returns `false`. While the capture
runs, the call returns `true` and the server records the rest of this request. The capture
stops on its own after the time the developer chose.

The call never starts recording by itself. `[debug] store`, the setting that records every request,
does not change the result either.

**Good to know:** the point name must be written in your code. A value from the request is tainted:
it came from outside the program. A tainted name does not compile. So a request cannot choose which
point it reaches.

**The examples below** show a point at the top of a checkout, a log line written only when a request
is recorded, and a point name built from a constant.
