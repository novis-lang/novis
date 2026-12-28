A request and everything it spawns form one tree, and limits are accounted against the tree's root. An
isolate receives no budget of its own *in addition* to its parent's; it spends the parent's. A request
that spawns fifty isolates does not get fifty times the ceiling, it gets one ceiling to divide, so the
worst case of a process is still in-flight requests times the hard memory limit.

`limits:` at the spawn site sets a **sub-cap**: tighter than what remains, never wider. Child tasks
count against the root's `max_tasks`, child output against its `max_output`, child CPU against its
`cpu_time`. A fork bomb is bounded by arithmetic rather than by a heuristic, and `max_script_depth`
bounds nesting so runaway recursion is diagnosed as such instead of as a memory limit.

**A refresh never widens a spawned script.** The spawn stores on the child what it decided: the
memory ceiling as an absolute balance on the child's thread, the output and CPU ceilings, and the
copied `max_script_depth`, with a spawn-site sub-cap folded in. One function writes that record, and
every re-read of the child's ceilings — `Core\Config::set` and `::restore` among them — ends with the
tighter of what the configuration says and what the record says. So `restore` in a child returns
`Core\Config::get`'s text to the file's value, while the ceiling in force stays the record's.
**What it spends:** four words per context, and one subtraction and four compares per refresh.
Nothing per allocation, and one branch for a context no spawn made. A child on its parent's core
records no CPU ceiling, because the watchdog stops the tree at the root's.

**A child stops itself at the output the tree has left.** The parent may wait in a join and poll
nothing while the child writes, so the root's own reading would stop the tree too late. A served
request, an upgraded connection, a scheduled run and a queued job are children of a host that runs
no program and never polls. Each takes the whole `max_output` (`Ctx::take_tree_output_limit`), and
`Core\Config::set` moves it within `[limits.hard]`, because no program spawned it. Each request of a
connection counts from zero.

The cap attaches as **arithmetic at the allocation that asks**, not as the bound of a mapping. An
isolate that asks for more than its share is refused at the call that asked, with a limit report
naming the directive, and never by a page fault at an address nobody chose
(`rule:errors/on-limit`).

- **Memory:** an isolate adds no ceiling of its own. What it holds is charged to the root, so the
  process's worst case does not change when programs spawn isolates.
- **Descriptors:** the files, sockets, connections, streamed replies and child pipes that programs
  of a served request have open are counted on the root. Its share is a quarter of what the system
  lets the process open, and 4,096 at most. The door that would open one more throws an `IOError`
  (`Ctx::room_for_handle`, `crates/nvs-runtime/src/ctx/limits.rs`). A file that an extension opens is
  in the same count, and the open that passes the share answers the guest with `quota`
  (`WeakSafepointView::claim_handle`). A member that reads an open file through a second descriptor,
  such as `Core\Csv::rows`, takes a place for it (`Ctx::claim_handle`). A CLI program and
  a test have no share, because the process is their own. **What it spends:** one word per tree, two
  words per open thing, and one relaxed load and two adds per open and close.
- **The process's own number:** `nvs serve` raises its soft limit to the hard one at its start, and on
  macOS to 10,240 at most, so many requests together do not meet a soft limit of 1,024. A child of
  `Core\Process` gets the old soft limit back on Linux, because a program that calls `select` breaks
  past 1,024 (`crates/nvs-runtime/src/descriptors.rs`). On macOS a child keeps the raised one.
  **What it spends:** two calls per start of the server, and one per child start on Linux.

**Declined:**
- **A `[limits]` key for the descriptors.** The operator already sets the number that matters, the
  system's own limit for the process, and the share follows it.
- **`LimitNOFILE=` in the generated unit.** It covers only a service that `nvs service install` made, and
  its raised soft limit would reach every child.
- **A budget per isolate on top of its parent's.** Memory would stop being attributable to a request,
  so this is a hole in isolation and not a trade-off.
- **An isolate that outlives its parent.** A job that survives the response needs its own lifetime and
  accounting rules, because nobody's budget is left to spend once the parent is gone. `runAfterResponse`
  is not that case: the connection ends there and the request tree does not
  (`rule:concurrency/after-response-outlives-the-connection`).
