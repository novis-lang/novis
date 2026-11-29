# The debug viewer's demo

`bun nv viewer --demo` opens the debug viewer on weeks of recorded requests, with every kind of record
a server writes, so a developer can try each page of the viewer without building up history first.

```sh
bun nv viewer --demo               # three weeks of history, and the viewer opened in the browser
bun nv viewer --demo --weeks 6     # from 1 to 12 weeks
bun nv viewer --demo --no-open     # print the link, open nothing
```

It runs until Ctrl+C, and prints three things: the viewer's link, the shop's address, and the
`bun nv viewer --dev --debug <url>` line that serves the viewer's source over the same data, rebuilt
on each save.

## What it does

1. Builds the `debug_demo` example of `nvs-cli` (`crates/nvs-cli/examples/debug_demo.rs`).
2. Copies `app/` to `.cache/nv-demo/app/`, deleting the previous run's folder first, so a request
   that writes never touches this folder and every run starts from the weeks before now. It copies
   the newest built `nvs` and `debug_demo` to `.cache/nv-demo/bin/` and runs those copies, so
   `cargo build` can replace the files in `target/` while the demo runs, on Windows too.
3. Runs `debug_demo`, which writes the history into the copy's data folder,
   `.cache/nv-demo/data/debug/spool/`, as the spool files a server writes.
4. Serves the copy with the newest built `nvs`, in development with `[debug] store` on and
   `[debug] index_age` a day past the history. The server starts `nvs debug`, which reads the
   history into its index.
5. Runs `debug_demo --follow`, which writes one more request every few seconds, so the stream and
   the error count move while the viewer is open.

The requests you send to the shop at `http://127.0.0.1:8150/` are recorded as well, and *Replay* on
a recorded request sends it to the shop again. `POST /orders` with `product=3` throws, because that
product is sold out, and `/login` takes `admin@example.com` with the password `shop-admin`. The
shop's `[queue]` block is commented out, because a queue needs `nvs queue migrate` before the server
starts. A live order therefore pushes no job, and the receipt runs in the viewer come from the
history.

## What the history contains

The history is the same on every run, and only its times follow the clock. It has a busy weekday
curve, quieter weekends, a day with a bad deploy that makes orders fail, and a slow week for the
report's queries. Across it, it holds:

- **every record kind**: requests, events, dumps, logs, body parts, lost records, profiles,
  coverage, copy counts, runs, mail and test results;
- **every event kind**: call, gc, spawn, query, http, cache, session, file, mail and queue;
- **every run kind and outcome**: the schedule's nightly cleanup, the queue's receipt job and the
  import command, each ok, failed and cancelled, and `nvs test` runs of `app/tests/CartTest.nvs`
  with passed, failed, skipped and flaky tests and the output each command printed;
- **every body form**: text, binary, chunked, cut, withheld and unread;
- **every copy reason**, each cache tier, an exception with a cause chain and one whose stack was
  cut, and each record kind that can be elided, elided;
- **a capture every third day**: the developer `ana` connects to the remote debug service at
  14:00, arms the point `checkout` that `Shop\Checkout::place` names with
  `Core\Debug::recordIfArmed`, places three orders, and disconnects once the 15 minutes end. Each
  order in the window names the capture, and the server's `remote` log lines name `ana`. On some
  other days a scanner presents a key that nobody listed.

`debug_demo` fails when its history misses a kind, and its matches name every variant of the
spool's enums, so a kind added to the spool does not build until the demo writes it.

## The app

`app/` is a small shop, written for this demo alone. It is not under `apps/`, so no app test runs
it. Every file and line a record names is found in the app's own text by `Sites::read` in
`debug_demo.rs`. The source view, the editor links and the coverage heatmap therefore open real
code. When a change to the app moves or removes a line that a needle finds, `debug_demo` stops and
names the file and the needle.
