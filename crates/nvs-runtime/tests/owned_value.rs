//! What an [`OwnedValue`] spends on reference counts: its drop releases once,
//! its clone retains once, and `into_raw` hands the reference on with no step
//! (`rule:security/a-rust-caller-owns-a-value-through-its-handle`).
//!
//! Each case reads `nvs_runtime::budget::refcount_calls()` and `retain_calls()`
//! around the one step it tests. Those counters exist only under
//! `debug_assertions`, so the counting cases do too. None reads a clock
//! (`rule:testing/bench-counters`).

use nvs_runtime::{OwnedValue, Value};

/// A string long enough to be a fresh allocation of its own, never the shared
/// immortal one-byte string `Value::text` gives for a single ASCII byte.
const TEXT: &str = "a handle owns this string";

/// The `(refcount_calls, retain_calls)` deltas of running `step`.
#[cfg(debug_assertions)]
fn steps(step: impl FnOnce()) -> (usize, usize) {
    use nvs_runtime::budget::{refcount_calls, retain_calls};
    let (calls, retains) = (refcount_calls(), retain_calls());
    step();
    (refcount_calls() - calls, retain_calls() - retains)
}

#[test]
fn a_handle_is_sixteen_bytes() {
    assert_eq!(size_of::<OwnedValue>(), 16);
    assert_eq!(size_of::<OwnedValue>(), size_of::<Value>());
    assert_eq!(align_of::<OwnedValue>(), align_of::<Value>());
}

#[cfg(debug_assertions)]
#[test]
fn a_dropped_handle_releases_its_reference_once() {
    let handle = OwnedValue::text(TEXT);
    assert_eq!(
        steps(|| drop(handle)),
        (1, 0),
        "a drop is one release and no retain"
    );
}

#[cfg(debug_assertions)]
#[test]
fn a_cloned_handle_retains_once() {
    let handle = OwnedValue::text(TEXT);
    let mut copy = None;
    assert_eq!(
        steps(|| copy = Some(handle.clone())),
        (1, 1),
        "a clone is one retain"
    );
    assert_eq!(
        steps(|| {
            drop(copy);
            drop(handle);
        }),
        (2, 0),
        "the clone and the original each release once"
    );
}

#[cfg(debug_assertions)]
#[test]
fn into_raw_hands_the_reference_on_without_a_step() {
    let handle = OwnedValue::text(TEXT);
    let mut raw = Value::null();
    assert_eq!(
        steps(|| raw = handle.into_raw()),
        (0, 0),
        "into_raw takes no step"
    );
    #[expect(
        unsafe_code,
        reason = "`raw` owns the one reference `into_raw` handed on, and nothing else releases it"
    )]
    let adopted = unsafe { OwnedValue::from_raw(raw) };
    assert_eq!(
        steps(|| drop(adopted)),
        (1, 0),
        "the adopted reference is released once"
    );
}

#[cfg(debug_assertions)]
#[test]
fn a_scalar_handle_takes_no_step() {
    let scalars = [
        OwnedValue::null(),
        OwnedValue::bool(true),
        OwnedValue::int(-3),
        OwnedValue::uint(7),
        OwnedValue::float(1.5),
    ];
    let mut copies = Vec::with_capacity(scalars.len());
    assert_eq!(
        steps(|| copies.extend(scalars.iter().cloned())),
        (0, 0),
        "a scalar's clone takes no step"
    );
    assert_eq!(
        steps(|| {
            drop(copies);
            drop(scalars);
        }),
        (0, 0),
        "a scalar's drop takes no step"
    );
}

/// `Value::retain` and `Value::release` are `pub(crate)`, so no crate outside
/// the runtime takes a reference step by hand. The compiler proves no caller is
/// left; this case keeps a later edit from widening either signature again.
#[test]
fn value_reference_steps_are_private_to_the_runtime() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/value.rs");
    let source = std::fs::read_to_string(&path).expect("value.rs is readable");
    for name in ["retain", "release"] {
        let needle = format!("unsafe fn {name}(self)");
        let lines: Vec<&str> = source
            .lines()
            .map(str::trim_start)
            .filter(|line| line.contains(&needle))
            .collect();
        assert_eq!(
            lines.len(),
            1,
            "value.rs declares `Value::{name}` once: {lines:?}"
        );
        assert!(
            lines.iter().all(|line| line.starts_with("pub(crate) ")),
            "`Value::{name}` is `pub(crate)`, never `pub`: {lines:?}"
        );
    }
}
