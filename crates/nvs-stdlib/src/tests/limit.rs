//! How far a member goes past the memory limit of its request, for the tests of a member whose
//! memory grows with its input.

use nvs_runtime::{Ctx, Helper, OwnedValue, Value};

/// The most bytes a call of `helper` with `args` holds past its memory limit, over limits from 1
/// to 16 MiB. The arguments are the test's own and count against no limit.
pub(crate) fn most_past_the_limit(helper: Helper, args: &[Value]) -> usize {
    let mut most = 0;
    for limit in (1..=16).map(|step: usize| step << 20) {
        let mut ctx = Ctx::buffered();
        ctx.set_memory_limit(limit);
        if let Ok(answer) = nvs_runtime::call(helper, &mut ctx, args) {
            #[expect(unsafe_code, reason = "the call gave this test the one reference")]
            drop(unsafe { OwnedValue::from_raw(answer) });
        }
        most = most.max(ctx.memory_peak().saturating_sub(limit));
    }
    most
}
