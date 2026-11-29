With `[debug] store` on, a running server records its `[[schedule]]` entries and its queues as
snapshots: one `schedule` line and one `queue` line, each with no trace id, which the index keeps
the newest of. `GET /api/schedule` and `GET /api/queues` give them, and the viewer's Schedule page
draws them.

**A `schedule` line lists every entry.** Each entry has its `name`, as the scheduler names it, its
`script`, its `cron` or its `on`, its `timezone` and whether it is `fleet`. It says whether this
server `armed` it, and where it did not, the `reason` is the scheduler's own note, such as a fleet
entry with no shared store for its lease. An armed `cron` entry has `next_us`, asked of the same
cron reading the scheduler uses, from the clock when the line is written. `last` is the entry's
last fire since the server started: when it ended, its `outcome` (`ran`, `failed`, or
`not_started` where the script's configuration did not fold or it did not compile), and what it
threw or why it did not start, at most 4 KiB. The server writes the line at its start, at each
reload that re-arms the roster, and after each fire. Only the core that ticks the roster writes
it, so a process writes one line per event.

**A `queue` line counts each queue.** It names the `[db.<name>]` block the queue tables are in,
and each queue has its `pending` jobs, the `due` ones among them, the `failed` ones waiting for a
retry, its `dead` jobs, and its newest 20 dead-letter jobs, newest first, each with its id, its
script, when it was moved, its attempts and the first line of its error, at most 4 KiB. The queue
worker writes it at most once a minute per connection, and only when a count changed. Any worker of
the connection may count, and the first whose turn finds the minute over does. A count it cannot
read is reported once on standard error, and the worker goes on claiming jobs.

**The Schedule page draws both.** `/schedule` lists every entry with its trigger, its next run and
its last fire, and an entry that is not armed shows its reason. Below, each queue has its counts,
and each queue with dead-letter jobs lists its newest 20. Each new watermark loads both again.

**The index keeps one row per kind.** A `snapshots` row has the newest line of its kind as JSON.
A line older than the row changes nothing, so a spool file read again or out of order never moves
it back. The deletion window leaves the row, because it is the state now and not history. Before
the first snapshot, each endpoint gives `at_us: null` and empty lists.

**What it spends:** nothing while `store` is off. With it on, per process, one entry per
`[[schedule]]` entry and its last fire's message; per arming and per fire, one line. Per minute
and queue connection, where the server keeps debug records, one count query over both queue
tables, and when a count changed, one dead-letter query per queue with dead-letter jobs and one
line. Nothing where no queue is configured. In the index, two rows.

**Declined:**
- **The viewer reading a queue's table directly.** The debug service would need every
  `[db.<name>]` credential. The server writes snapshots instead.
- **A hook in the ticker for the snapshot.** The configuration and the arming already say every
  entry and why one did not arm, and the next minute is asked of the same cron reading, so the
  ticker in `nvs-server` stays as it is.
- **Keeping every snapshot as history.** A snapshot per fire grows with time and says nothing a
  run's own record does not. The runs list keeps each fire.
