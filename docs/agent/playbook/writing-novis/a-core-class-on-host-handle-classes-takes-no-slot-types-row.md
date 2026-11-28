- **A `Core` class on `HOST_HANDLE_CLASSES` takes no `SLOT_TYPES` row, not even `NotReadBack`.**
  In `crates/nvs-stdlib/src/instance.rs`, the host-handle list already keeps it out of every byte format, and
  `instance::tests::every_core_class_with_instances_says_what_its_slots_hold` fails on a class in
  both. In `file-transfer` stage 12, `file-scan`'s `Core\IO\Lines` and `Walk` and the three
  `Core\FileTransfer` walks had both, and the test was first run at the goal's close. Run
  `cargo test --lib -- instance::` once a stage registers a class that holds a handle.
  `until: gone crates/nvs-stdlib/src/instance.rs:every_core_class_with_instances_says_what_its_slots_hold`
