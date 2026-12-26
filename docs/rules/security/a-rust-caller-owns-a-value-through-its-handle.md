Rust outside `nvs-runtime` holds a value's reference in a handle whose drop releases it, never in a
bare `Value`. That handle is an `nvs_runtime::OwnedValue` for a value whose kind is not known there,
and an `NvsStr`, `NvsArray` or `NvsObj` for one whose kind is. A helper that releases twice frees memory another request may already
own, and one that misses a release on an early return leaks for the life of the worker, so a
reference step written by hand outside the runtime is request isolation resting on every future edit
of every way out of a scope. The handle makes both mistakes fail to compile instead.

`OwnedValue` lives in `crates/nvs-runtime/src/value.rs`, which owns its surface. It is
`#[repr(transparent)]` over `Value`, so it is 16 bytes, and it is neither `Copy` nor a bitwise
`Clone`:

- **Its drop releases** through the one release path, `crate::release::release_value`. A scalar's
  drop takes no step.
- **Its clone retains once.**
- **What owns nothing or owns a fresh reference is safe to make:** `null`, `bool`, `int`, `uint`,
  `float`, `decimal`, `text(&str)`, `bytes(NvsStr)`, and `From<NvsArray>` and `From<NvsObj>`, which move the
  typed handle's one reference. `str(NvsStr)` makes text from bytes with no check, so `clippy.toml`
  holds it to the audit it holds `Value::str` to (`rule:types/string-is-utf8`). That is why there is
  no `From<NvsStr>`.
- **`unsafe fn from_raw(Value)` is the one adoption point.** Its obligation is the one
  `Value::release` states: the caller owns exactly this reference.
- **`unsafe fn retained(Value)` replaces `Value::retain`.** Its obligation is the one `Value::retain`
  states: the value is live. The retain stays an `unsafe` block, and its release becomes the drop.
- **`into_raw(self) -> Value` is safe**, because a reference handed on can leak and never be released
  twice. A helper body returns `Ok(handle.into_raw())`.
- **`get(&self) -> Value` gives a borrowed copy** for a call that borrows. Code outside the runtime
  cannot release that copy, because `Value::release` and `Value::retain` are private to
  `nvs-runtime`.

**A safe function may take a borrowed `Value`.** `value_to_string`, `call_method` and the other
readers of the runtime are safe functions, and none of them can check that the value is live. The
*Ownership* section of `Value` is the promise they rest on: a copy is read only while somebody holds
the reference it was copied from. The reason of each `unsafe` block in such a function names that
section. A function that takes a reference over says so in its doc comment, and its caller passes
`into_raw()` and never `get()`. What it costs is that the compiler does not find a copy that is read
too late.

**A converted site takes the same steps at the same point.** Where a hand release came before the end
of its scope, the converted code writes `drop(handle)` there, so no value is held longer than before.
`crates/nvs-stdlib/tests/reference_steps.rs` pins the retains and releases of a list of members, on
the normal path and on a throw path, with `nvs_runtime::budget::refcount_calls` and `retain_calls`,
which compile to nothing in a release build. The drop and the clone inline to the same
`release_value` and `retain` calls, so the release binary's work is unchanged. A site that cannot keep
its count stays hand-written, and its comment gives the reason.

- **Memory:** nothing per request and nothing per task. The handle is the value's own 16 bytes.

**What stays by hand.** The counting inside `crates/nvs-runtime/src` is the audited core: the
primitives compiled code calls (`rule:errors/helper-abi`), the release paths themselves, and the object
and array internals, all under Miri and ASAN. The runtime's unit tests may keep the raw calls. The
other adoption points are typed and already audited: `NvsArray::from_raw`, `NvsObj::from_raw`, a class
descriptor's liveness and a slot read. Outside the runtime no site stayed hand-written: `Value::retain`
and `Value::release` are `pub(crate)`, so no other crate can take a reference step except through a
handle. `crates/nvs-runtime/tests/owned_value.rs` fails if either signature is widened again.

**The helper ABI does not change.** `nvs_helper!` still writes a `Value` through `out`, so no compiled
code, symbol or codegen path moves.

**Declined:**
- **A new implementation language for Novis.** It buys this guarantee and costs every line of the
  runtime and the standard library.
- **`HelperResult` over `OwnedValue`.** It touches every `nvs_helper!` body and saves no step.
- **Making `Value` non-`Copy`.** Compiled code and every interchange with it move a `Value` by the
  word, and the standard library would be rewritten for the guarantee the handle already gives at the
  boundary.
- **A runtime wrapper that checks liveness on every call.** It costs a check on the request path for
  a fault the build can rule out.
- **`unsafe` on each function that reads a borrowed `Value`.** It puts a block at every call, and no
  block compares anything.
- **A borrowed handle type at every call.** It changes the signature of every reader and every helper
  for the promise the *Ownership* section already states.
