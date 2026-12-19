- **A perf record with an empty `impl_hash` never goes stale.** `implFile` returns "" for a feature
  with no anchor, and `collect.ts` then takes every record as current. `Core\Html::parse` and the
  `Core\Test` assertions are among the 342 such records, and why the anchor scan misses them is not
  known. After a change to such a feature, measure it again with `bun nv proofs --record-perf
  --force --only <id>`. See `tools/nv/proofs/roster.ts`, `implFile`.
  `until: gone tools/nv/proofs/collect.ts:!current || r.impl_hash === current`
