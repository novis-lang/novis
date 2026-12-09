The small-block pool in front of the heap (`crates/nvs-runtime/src/alloc.rs`) keeps each freed block on
a per-thread free list, and the next pointer it stores in a freed block's first word is encoded as
`next ^ key ^ block`, the encoding mimalloc's secure mode uses. The key is per thread, random from the
OS and odd. Every pop decodes the word and checks it before the list follows it: null exactly on the
class's last block, otherwise 16-aligned, at or above 64 KiB and, on a 64-bit target, with its top
eight bits clear. Every push compares the block with its class's head. A failed check writes one line
to standard error, `heap corruption: a freed block was written after it was freed (pool class N)` or
`heap corruption: a block was freed twice (pool class N)`, and aborts, as mimalloc's own error handler
does. `release_cache` checks every block it hands back the same way.

**Why.** The pool sits in front of mimalloc, so mimalloc's secure mode never sees a pooled block's free
list. Without the checks, a use after free that writes a freed small block's first word hands the next
allocation an address the writer chose, and a double free hands one block to two owners: in a server,
two requests. Request isolation outranks latency, and the checks cost one XOR pair and one compare per
pooled allocation and per pooled free, which `an_allocation_round_trip_stays_in_the_pooled_cost_class`
holds under the platform heap's round trip. Because the key is odd, a plain aligned pointer written over
a freed block always decodes misaligned, whatever the key.

**What it guards in a server.** `crates/nvs-cli/tests/release_soak.rs` runs the release `nvs` on every
program the corpus serves, over eight keep-alive connections on four cores, while the cores rest and
hand their pooled blocks back again and again. Every response must equal the first round's, and the
server's standard error must have no `heap corruption` line. The cost-guards job runs it on Linux,
Windows and macOS.

**Memory:** one word per thread for the key, and nothing per request. One OS random call per thread
that ever frees a small block.

**Declined:**
- **Walking the free list on every free.** It catches a block freed twice with other frees between, at
  O(list) per free on the request path. Such a free is caught where its encoding is later followed.
- **A check that reads the memory a decoded pointer names.** It costs a cache miss per pop, and a wrong
  pointer may name memory that is not mapped.
- **A key shared by every thread.** A block is pushed and popped by one thread's cache, so a per-thread
  key costs nothing more, and one leaked key does not decode every thread's lists.
