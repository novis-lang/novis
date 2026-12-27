An allocation that would carry a request past `[limits] memory` is refused **before** the block is
taken, and the refusal is a complete no-op. A published flag bounds a *loop* of allocations, because
there is a next one to stop; it cannot bound a single allocation, because there is none. So the
ceiling is asked twice: once behind every growing allocation, where crossing it raises the memory bit
in the word compiled code polls, and once in front of a value allocation, where the size is known and
the caller is ours.

**The cycle collector runs before the ceiling, because a refusal is final and the collector never runs
for it.** A capped request arms a collect threshold an eighth of its limit below the ceiling. A growing
allocation that passes it raises the collect bit alone, and the next poll collects while the request
is still under its ceiling. Collecting only at a crossing left it to luck: a growth through the global
allocator crossed first, and a value allocation made before the next poll was refused in front of bytes
the collector would have freed, so a program whose live data fits was stopped. The compare behind each
growing allocation reads the collect threshold in place of the ceiling, which it never exceeds, so it
is still one compare and a request far below its limit pays nothing more. The ask moves the threshold
up to the ceiling, and the collect moves it back to a sixteenth of the limit above what the collect
left, never under the eighth. What it spends: latency only, and only near the limit. A request that
stays under seven eighths of its limit makes no extra collect, and above that it makes at most one per
sixteenth of its limit that its balance grows. Memory: nothing. Security: unchanged, because the
ceiling, the refusal and the overshoot bound are the same numbers. `crates/nvs-runtime/src/budget.rs`
§ *Collecting before the ceiling* is the code's home.

**The refusal is not in the global allocator.** A null there reaches a `Vec`'s or `Box`'s own path
and `handle_alloc_error`, which aborts the process and every request on it — worse than the breach.
It sits one level up, in the allocators that make a Novis `string`, `array` or object.

**A request body kept in memory asks before each growth of its buffer.** `[limits] request_body`
bounds one body, and the memory limit may have less room than that. So `Core\Request::body`, the form
fields of a multipart body, `Core\Request\Part::readAll` and the held start of a part or a body stream
ask for the whole new block, and the old block still counts while the bytes move. A refusal is the
memory `FATAL` and no error of the body. The cost is one compare per piece from the wire.

**An array the input decides to build is refused in front of its header.** A query string's or a
form's bracket names open one array per `[]`, so their count is the input's. `NvsArray::try_new` asks
the ceiling for the header, and the parse asks for the write that places it, before it makes either.
A refusal ends the parse with a `FATAL`, and `Core\Request`'s readers report it as the request's
memory error. So a name of any depth stops at the ceiling inside one parse, and no nesting or count
limit exists beside it. `NvsArray::new` stays for arrays whose count the runtime chooses.

**A parser that builds from input asks in front of each step it takes.** `Core\Csv::parse` and
`::rows` ask for a field's place in its record, for each entry and string of a row, and for each
chunk of a field that has not ended. `Core\Json::decode`, `::isValid`, `::decodeAs` and
`Core\Request::json` ask for each array they open, for each element's or key's place in front of it,
and for each string. `Core\Xml::parse` and `Core\Xml\Reader::read` ask for each node and each
attribute with its text, and for the doubling of an element's attributes or children before it is made.
`Core\Zip` asks for each entry of the directory, and `Core\Zip::read` for each growth of the entry it
holds and for the copy it returns. `Core\Html::parse` and `::sanitize` ask
for each node's room in the arena, for each doubling of the arena or of an element's children or
attributes, and for each string they copy. A refusal ends the parse with the memory
`FATAL`, so an upload
of any size stops at the ceiling inside the parse and never after it. Each ask is the size of its step
and never zero. The budget's ceiling sits below `[limits] memory` by the limit handler's reserve, and
in that band only a recorded refusal ends the request, so an ask of nothing would report a refused
allocation of `0` bytes. The cost is a few thread-local reads per field, beside the allocations each
field already makes.

**A whole source is read by one reader.** `read_bounded` in `crates/nvs-stdlib/src/byte_source.rs`
asks the ceiling before each growth of its buffer, stops at `[limits] max_output`, and asks for the
copy its caller makes. `Core\IO::read`, `::readText`, `::lines`, `::stdin` and `Core\Storage::get`
read through it. `read_up_to` beside it reads a part of an open file for `Core\IO\File::read`,
`::readBytes` and every member that takes a file as its source. It asks for the whole new block, and
sizes the second one from the file, so the bytes move once. Any other `read_to_end` or
`read_to_string` in `nvs-stdlib` sits behind a `take` whose piece was asked first, and `no_member_reads_a_whole_source_outside_the_bounded_reader` fails on
one that does not. A stored object of any size stops at the ceiling inside the read. The cost is one
compare per growth.

**An error message is held to 8 KiB, and a quoted argument to 64 bytes.** Every `Fault` is made
through its constructors in `crates/nvs-runtime/src/abi.rs`, because its message is a type only that
module builds. Each constructor cuts a message past `MESSAGE_BYTES` on a character boundary and adds
`…`, so what an exception object, a log line and a `FATAL` report copy is bounded in one place. The
clip cannot bound the *build* of a message: `format!` has already copied the argument, and its buffer
doubles as it grows, so an 8 MiB argument holds up to 32 MiB inside one call. So a member that puts
a caller's text in a message writes it through `quoted`, which writes its first 64 bytes, and `{:?}`
of `quoted` writes them escaped. The JSON key written twice, the header name and value, the redirect
URL and the cookie's name, value, path and domain are quoted. A member that forgets `quoted` still
keeps 8 KiB of it, and `no-probe-overshoot` and the debug backstop in `abi.rs` catch its build. The
cost is one length compare per fault. A message past 8 KiB loses its tail, which may shorten a long
`Core\Test` comparison. Declined: constructors that take only `format_args!`. That is a change at
about 1,500 sites, and a wrapper that passes a built `String` would need a second door.

**A read that is not a byte source asks for its piece before it holds it.** The HTTP client's
buffered body asks for each 8 KiB pull, under its own reply ceiling. A shared store's bulk reply,
which `Core\Cache` and `Core\Session` both read, asks for its length once the reply ceiling has
passed it. The session file store's query gives a record only when it fits the request's headroom,
and asks for the length of one that does not. The memory cache tier asks for an entry's length
before it copies the entry. A refusal records the breach, so each ends with the memory `FATAL`.
The cost is one compare per pull, per reply or per hit.

**A primitive that carries no `ctx` refuses by returning a degenerate value, and acquires no status
channel to say so.** `nvs_str_append` answers its target unchanged, which exactly balances the one
reference it consumes; `nvs_str_concat` and `nvs_str_concat_n` answer the immortal empty string,
whose release is already a no-op; `nvs_array_set` and `nvs_array_set_index` answer their array
unchanged, having released the key and value they were handed. This is sound because **the request is
already dead**: the refusal is recorded and the memory bit published before the value is returned, so
the program runs only to its next poll, and in that window it can build wrong values and compare them
and do nothing else. It can write no output, reach no `Core` member and touch nothing durable,
because each of those passes `run_helper`, which asks the ceiling ahead of the body and reports the
breach instead of running it.

**A degenerate value has the type the operation promised.** Compiled code reads a value, an array's
element and a property by the declared type with no check of the tag, and it does so before the next
poll. So the empty string for a longer one is sound, and an `array<int>` given as an `array<string>` is
a wild pointer. A helper with no value of the right type returns a `FATAL`: `$x as array<T>` and
`$x as ?array<T>` both do where the ceiling refuses the converted copy. It costs nothing.

**Complete no-op means the refused write does none of the work of the write.** In particular it does
not separate a shared array: `foreach` walks the snapshot it started on, and a refused write that
separated without writing — or wrote into the shared original — is the one way a refusal reaches a
live cursor's entry expectation. It also holds no partial allocation and leaves no half-grown buffer.

The refusal is sticky for the rest of the request: a request refused once is over, and nothing it
does afterwards brings it back under a ceiling it never held the bytes against. Objects are outside
the pre-check by design — an object's allocation is sized by its class, so no program drives one
unbounded — and they stay bounded by the published flag.

**After a refusal no array of the request grows.** An array asks for the difference between its new
store and its old one, so one that was refused its whole room could still afford each small growth.
It would copy its entries until both stores together passed the ceiling. So `affords_store` in
`crates/nvs-runtime/src/budget.rs` refuses every growth and every copy of a refused request. A write
into room that is there still stores. The cost is one thread-local read per growth, and no memory.

**A map asks for the buckets of its index and not for the keys they have room for.** The index has a
power of two of buckets, so it can be more than twice the size its keys need. `index_growth` in
`crates/nvs-runtime/src/array.rs` asks for the table the index allocates, less the one it replaces. A
map that becomes a list asks for that list first, also where a member changes its subject in place.

The check is one load from the counter struct the allocation has already looked up, and one compare,
per growing allocation, in front of a heap round
trip that costs far more; a request whose `memory` is `false` arms zero and stops at the first compare.

**Declined:**
- **A status return on the primitives that carry no `ctx`.** It would put a new argument and a new
  return on the hottest primitives in the language and change every call site the compiler emits, for
  a signal nothing can act on: the request is already over, and the degenerate value has the same
  observable outcome.
