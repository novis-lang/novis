The call a program reaches for first is the safest and fastest way to do the job.

A `Core` member takes the value the program holds and decides itself how much of it to read. No fast path
needs an extra call, a count or a step the caller must remember: a program that hands `Core\Mime::detect`
an upload part reads the part's first bytes, and one that hands `Core\Hash::of` an open file reads it in
pieces, without either program asking for that. A member that needed the caller to read a prefix first,
or to pick a streaming twin, would make the fast and safe path depend on the caller knowing a fact about
the member. That is the defect `rule:http-server/an-upload-is-received-only-through-files` names: an API
whose safe path is selected from a fact the caller cannot see is a defect, whatever the unsafe path costs.

**Where a slower way cannot be removed, it stops at a bound, and its message or its about page names the
direct call.** A random read of an upload part holds the part, so it stops at `[limits] request_body`, and
the error names `saveTo`, a `Core\IO\File` and `readAll({ max })`. The slower way is never the one a
program meets first and never fails silently.

**`Core\Arr::hasKey` compiles to the array read `isset($a[$k])` makes.** It is the one way to test for
a key (`rule:core-api/one-paradigm-per-operation`), so it costs what the operator costs: a call written
with two positional arguments is one `ArrayHasKey` instruction and no `Core` call, and an `int` key on a
list reads its slot with no decimal text and no hash. A key whose value is `null` still gives `true`. A
callable reference and a call with named arguments keep the `Core` call. It is not a cheaper-forms row,
since the written member is the compiled one, so `--no-cheaper-forms` leaves it on. **What it spends:**
nothing per request; one check of the symbol per `Core` call lowered.

Which values a member that reads bytes takes is
`rule:core-api/a-member-takes-the-source-the-program-holds`.

**Declined:**
- **A second member for the fast path**, such as a `detectFile` beside `detect`. It is a twin the caller
  must know about, and one operation is reachable one way (`rule:core-api/one-paradigm-per-operation`). And the member already knows which source it
  was given.
- **A size hint the caller passes.** The caller cannot know the size of an upload before it is read, and
  a member that trusted a hint would read what the hint said.
- **An info that names `isset($a[$k])` where the values cannot be `null`.** The two forms give the same
  answer there and cost the same, and `hasKey` is the clearer one: an info is raised only for the
  clearer form (`rule:expressions/a-cheaper-form-with-the-same-result-is-compiled-or-named`). On an
  array whose values can be `null`, `isset` gives `false` for a key that exists.
