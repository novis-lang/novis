- **A bench measured under load can record `0.0 ns/op` with no error.** In `cold-memory-returns`
  stage 9, `bun nv proofs --record-perf --group 'Core\Task'` appended `0.0` records for two
  members while other sessions used the CPU, and only the calibration's own failure says so. Read
  each printed row before committing `data/perf/members.ndjson`, and measure a `0.0` row again
  with `--force --only <id>` once the load is low. See `tools/nv/proofs/collect.ts`.
