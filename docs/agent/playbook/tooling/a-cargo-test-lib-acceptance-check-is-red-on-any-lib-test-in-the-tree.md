- **A `cargo test --lib` acceptance check is red on any lib test in the tree, not only the ones it
  names.** In `class-query`'s close, five checks went red together on one roster test,
  `added_slot_every_core_class_with_instances_has_a_decision`, because a new `Core` class with
  instances had no added-slot row. The check named none of it. `editor` went red the same way on
  `every_reader_queries_the_one_index`, after a new read method on the index. Read the check log's
  `panicked at` lines first, and run `looper check --name <one>` once the fix lands. See
  `crates/nvs-stdlib/src/added_slot.rs` and `crates/nvs-lsp/tests/index.rs`.
