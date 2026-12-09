When `nvs` dies of a fault, it first writes a report to standard error: the signal or exception and
the fault address, the faulting thread's id and name, the version and the main module's load address,
and up to 64 return addresses. Then the process ends exactly as it would have without the report, with
the same exit status, signal and core dump. `crates/nvs-runtime/src/crash.rs` is the mechanism, and
its module doc shows the report's lines.

**Why.** A server that dies of a heap corruption or a fault in native code left nothing behind but an
exit status, and the request that caused it cannot be told apart from the thousands around it. The
allocator's pool stops on a corrupted free list and mimalloc stops on its own checks; each of those
stops is a `SIGABRT` on Unix, so each leaves a stack.

**It writes only what a signal handler may.** Every line is formatted on the stack and written with one
raw `write` or `WriteFile`. The stack is raw addresses: turning one into a file and line reads files
and allocates, and the fault may have happened inside the allocator. The release profile keeps line
tables, so `addr2line -e nvs <address - load address>` names the line afterwards. The walk is the
unwinder `std` already links (`_Unwind_Backtrace`, primed once at install; `RtlCaptureStackBackTrace`
on Windows), because a release build on x86_64 Linux and on Windows keeps no frame pointers.

**It ends the process as before.** On Unix it handles `SIGSEGV`, `SIGBUS`, `SIGILL`, `SIGFPE` and
`SIGABRT`, then calls the handler that was there before (such as `std`'s stack-overflow message) or
restores the default action and raises the signal again. A handler installed later, such as
wasmtime's for a guest's trap, runs first and passes on only a fault that is not its own, so an
expected trap writes nothing. A second fault while a report is being written takes the default action
at once. On Windows it is an unhandled-exception filter for an access violation, an illegal
instruction, an integer division by zero and a stack overflow, and it then calls the filter it
replaced or continues the search. `std::process::abort` on Windows is a fast fail that runs no
handler, so an abort there writes only the line its caller wrote.

**Memory:** a few statics, one stack walk at install, and a 64 KiB alternate signal stack for the
installing thread if it has none. `std` gives every thread it starts one already, so `nvs` allocates
none. Nothing per request and nothing on the request path.

**Declined:**
- **Symbolizing in the handler.** It reads the binary's debug sections and allocates, neither of which
  is safe in a signal handler or after a heap corruption.
- **A vectored exception handler on Windows.** It runs on every first-chance exception, including one a
  handler further up the stack would handle, so it would report, or end, a program that was going on.
- **A frame-pointer walk.** It needs no unwinder state, but a release build on x86_64 Linux and on
  Windows keeps no frame pointers, and forcing them costs every function on the request path a register.
