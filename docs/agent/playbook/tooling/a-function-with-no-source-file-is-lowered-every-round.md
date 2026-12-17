- **A function with no source file is lowered on every round, so "has no stub" does not mean
  "its file moved".** The synthesized constructors (`Throwable::constructor` and the `Core`
  exceptions') and the script frame have no `stmt_spans` and never get a stub. In
  `edit-served-in-200ms` stage 6, a guess of the files placed anew counted their group, and every
  exception class was built anew on every body edit: 917 of 2567 classes, with every test green.
  A per-file guess takes `file_of(..)?` and leaves `None` out. Count with the `described` work
  kind before you time anything. See `crates/nvs-cli/src/cache/per_file.rs`.
