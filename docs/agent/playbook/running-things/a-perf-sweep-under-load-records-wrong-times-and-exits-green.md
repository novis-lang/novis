- **A `--record-perf` sweep on a busy machine records wrong times, and only a bench that measured
  nothing fails.** In `generated-programs-agree`'s close, another program used 7 cores. 55 of 59
  figures were appended, some 10 times off, and a second sweep began with `unit = 21.4 ns`, which every
  `ratio` divides by. Read the `unit =` line first: 2 to 5 ns is normal on the 16-core Windows machine.
  Wait until the CPU is quiet, discard a skewed sweep with `git checkout -- data/perf/members.ndjson`,
  and record again. The counts are right under any load. See `tools/nv/proofs/perf.ts`.
