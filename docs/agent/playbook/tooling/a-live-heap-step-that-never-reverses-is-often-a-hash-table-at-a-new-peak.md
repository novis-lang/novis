- **A live-heap step that never comes back is often a hash table at a new peak, not a leak.** In
  `cold-memory-returns` stage 8, `rest-serve` stepped once by 544 bytes and once by 2826. The
  `serve-mem --blocks` diff showed one block freed and one twice its size made: notify's watch
  table and the compiler's paths table had rehashed. A table keeps its room after a remove, so
  the resting heap held the most entries ever loaded at once. Shrink it at the long idle. Also,
  size the live-block table for a compile's peak: 2^23 slots missed 21 million blocks, and every
  diff of that run was wrong. See `crates/nvs-runtime/src/blocks.rs`.
