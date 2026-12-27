A task's stack is 1 MiB of **reserved** address space with a guard page. Reserved is not committed:
a page a task never touches is never resident on any of the three platforms, so a shallow handler
costs the handful of pages its frames actually wrote. A hundred thousand concurrent tasks is 100 GiB
of address space — unremarkable in a 64-bit process — against a resident cost measured in what the
handlers touched.

The reservation is charged to the request that owns the task, and it is the *reservation* that enters
a worker's admission arithmetic, because address space is the resource an admission decision can count
ahead of time. Resident growth is bounded by the recursion limit that already bounds how deep a task
may go (`rule:concurrency/a-tasks-recursion-limit-comes-from-its-own-stack`).

Stacks are pooled per worker. A stack is an `mmap` or `VirtualAlloc` pair, which is the wrong thing
to do per request on a hot path, so a freed stack goes back to the pool and is handed to the next
task. The pool never holds more stacks than the worker has had tasks in flight at once. A serving
core also keeps at most its share of the server's idle stacks, which is `[server] max_in_flight` or 910
per role, whichever is less, divided by the worker count and rounded up. It is read each time a stack
comes back, so a reload moves it. A stack freed past that is handed back to the operating system, so one
burst does not leave its stacks resident for the life of the worker. That is the O(in-flight) shape
`rule:programs/memory-priority` asks for.

**The idle stacks of all cores fit in the engine's memory reserve.** An idle stack keeps its pages while
its core stays busy, and no balance counts them. So a client could open 10,000 connections, close them, and
then fill the heap up to the server's limit, and a container's limit counts both. 910 stacks per role take
half of the reserve at 36 KiB each. A program's usual stack takes 24 KiB of that. What deep calls left on
the stacks of one pool may take the other 12 KiB per stack of its cap. A stack past that gives its pages
back as it returns to the pool, with one system call, and the next deep call on it pays the page faults
again. Until then the pages count again for the next program on the stack
(`rule:http-server/admission-is-arithmetic-not-a-number`). A host that answers
no memory budget keeps the share of `max_in_flight` alone. A core whose tasks in flight fall and rise by
more than its share pays a `munmap` and an `mmap` for each stack past it: security wins over that latency.

A worker keeps **one pool per role**: the server's own work, such as the accept loop and a
connection, takes from one, and compiled Novis code, an isolate's task and every task beneath it,
from the other. A pooled stack keeps the pages its deepest task touched, so one pool let a connection
keep the pages a program grew. Each pool has the cap above, so a serving core holds up to twice its
share idle, which is one connection stack and one program stack per request in flight.

**An idle core gives the pages back.** When a core is about to wait with nothing ready and has taken
no stack for a whole second, each idle stack returned since the last trim gives back all but its top
8 KiB, through `madvise(MADV_DONTNEED)` on Unix and `DiscardVirtualMemory` on Windows. The stack
keeps its mapping and its place in the pool. A trim never runs when a usual stack comes back, which would
be a system call per request, and never while the core keeps taking stacks. It costs one system call
per idle stack on Unix and a few on Windows, once per quiet period, and up to two wakes of a quiet
core. A trim is not a scrubbing guarantee, and on macOS the old bytes may stay: Novis code cannot
read them because the language is memory-safe.

A scheduler that is not a serving core, such as `nvs run`'s or a queue worker's, has no admission
number and keeps its high-water mark. Its tasks are already bounded by `max_tasks` per program, and
`nvs run`'s scheduler ends with its one program, so a second compiled-in number would bound nothing
the work does not.

**The stacks never take every mapping of the process.** Linux limits how many mappings a process has,
`vm.max_map_count`, and a stack takes two. An idle connection is a task, so connections alone could take
them all, and the allocator would then fail and end the process. So the process counts its stacks, and a
fresh one is refused where they would pass a share of the limit: 13 sixteenths for the server's own tasks,
14 for compiled code. The last eighth is for the allocator, threads and compiled units. A refused task ends
as a limit (`rule:errors/on-limit`), and a refused connection closes. Each core counts what it refused,
and its accept loop writes one warning a minute that names the sysctl. At the stock 65,530 mappings that is
26,617 connections and 28,665 stacks in all. Raising the sysctl raises both, from the next start on. It
costs one atomic add per fresh reservation, and nothing for a pooled stack. Windows and macOS limit no such
count.

No parse recurses natively by its input's depth. What is left of a task's stack depends on how deep the
program already is and on the build's frame sizes, so the task's stack cannot promise room for such a
parse. `Core\Json`'s reader is a loop whose depth is a counter, so every decode runs on the task's own
stack. `Core\Json::decodeEach` suspends in the middle of a document, so its read runs in a coroutine
with a stack of its own, 256 KiB reserved per walk in flight and freed with the walk. Code on it never
calls compiled Novis code, whose recursion limit is armed for the task's stack.

- **Memory:** each task in flight reserves 1 MiB of address space, charged to its request, and keeps
  resident only the pages its frames touched. So a request whose memory limit is 256 MB runs at most
  about 250 tasks at once. A server also holds up to 910 idle stacks per role between tasks, about
  64 MiB, with all but 8 KiB of each given back once the core is idle.

**Declined:**
- **Counting the idle stacks toward the server's limit.** A shed would then close connections for bytes that
  freeing a stack gives back, so it would need a way to empty the pools of other cores first.
- **Emptying the pools once the server's memory is full.** Nothing counts the idle stacks, so the
  container's limit may be passed before the server's own is.
- **One share for connections and programs.** Idle connections would take every stack, and a request on one
  of them would get none for its program.
- **One stack per request, shared by its connection and its program.** A request can outlive its
  connection: the server still watches its wall time after the peer is gone, so the program needs a
  task, and a stack, of its own.
