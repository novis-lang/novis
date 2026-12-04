- **Split the resting private bytes by region before you change how the allocator collects.** In
  `cold-memory-returns` stage 8, a second forced `mi_collect` and `MIMALLOC_PURGE_DELAY=0` each
  cost a 30-minute `rest-serve` run and changed nothing. The `committed:` line each rest prints
  on Windows showed 84 to 165 MB in mimalloc's arenas over a 3.9 MB live heap, with stacks
  steady. Also, a rest read right after `idle 1` can come before the compile check's pass: wait
  until `heap 1`'s `rests` moves. See `tools/nv/cmd/serve-mem.ts`.
