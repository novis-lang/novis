`nvs test --watch` runs the selected tests, then runs them again each time a file the program
requires changes, until it is interrupted.

The change is found by the same background check that brings an edit to a running `nvs run` or
`nvs serve` (`rule:config/an-edit-reaches-the-next-request-without-a-restart`), so `--watch` adds no
second file watcher and sees exactly the files a compile reads. Every pass recompiles what changed and
runs the whole selection: `--filter`, the tag flags and `--rerun-failed` apply to each pass. A pass
that does not compile prints its diagnostics and waits for the next change. A change that arrives while
a pass's tests run stops that pass at the next test: the tests already started finish and are
reported, every later test is counted as not run, and the next pass starts at once. A test is never
stopped in the middle of its body, because a half-run test leaves what it wrote behind it.

Every pass compiles through one change graph, the one `nvs serve` keeps
(`rule:ide/one-change-graph-answers-every-caller`), so a pass parses only the files whose text moved
and checks those and the files whose read rows moved. Each pass prints `Checked <n> of <m> files.`,
which is that count. The unit of selection is the program: a change to a file the program read
starts a pass of the whole selection, and a change to a file it did not read starts none.

`--watch` runs a program's `#[Test]` methods. It is refused with `--list` and `--update`, which do one
thing and stop, and with a machine format, whose one document per run a consumer reads once. A `.nvst`
tree is not a program and has no require graph to watch, so naming one with `--watch` is refused.

The check is the background check's thread with one more step: it compares the trace of the last
pass's compile (every file read or missed, every `autoload` probe, every listed directory) with the
disk, under the same `[opcache]` `validate`, `revalidate_freq` and `settle`. A folder of programs also
has the folders its files are in listed, so a new file starts a pass. A pass arms the trace of its own
compile as soon as the compile ends, before its first test. A changed trace is reported once, with one
printed line, and disarmed: it sets the flag the runner's queue reads before it starts each test. The
configuration is read once, when the command starts, and is not watched.

- **Memory:** the background check's one thread, between passes the trace of the last compile, and
  the change graph: each file's parse without trivia or syntax index, its checked output and its
  recorded reads, as `nvs serve` keeps them. Each pass's program and tests are released when the
  pass is reported.
- **Latency:** one atomic load per test, to read the stop flag.

**Declined:**
- **Running only the tests a change reaches.** It needs a map from every line to the tests that reach
  it, which only a coverage run builds, and a wrong map skips a test that should have failed. A test
  also reaches files through dispatch, routes and attributes that no file's recorded reads name.
- **Stopping a test in the middle of its body.** What the test wrote stays behind it, and the next
  pass would read it.
- **A watcher of its own over the project folder.** It would see files the program never reads, and
  miss none the background check misses.
