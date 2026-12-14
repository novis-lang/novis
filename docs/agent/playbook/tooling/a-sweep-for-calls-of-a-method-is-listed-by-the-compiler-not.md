- **A sweep for the callers of a method is listed by the compiler, not by a grep.** In
  `values-own-their-references`'s stage 5, stage 3 had been ticked as "no production caller left",
  and 22 production calls of `Value::release` and `Value::retain` were still there: on a binding
  named `entry` or `held.value`, and on `args[1]`. Making the method `pub(crate)` first and running
  `cargo check --all-targets --keep-going --message-format short` into a file under `.agent-tmp/`
  named every site as `path:line`, and that file was the writing subagents' brief. See
  `crates/nvs-runtime/src/value.rs`, `release`.
  `until: gone crates/nvs-runtime/src/value.rs:pub(crate) unsafe fn release`
