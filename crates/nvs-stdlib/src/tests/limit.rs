//! How far a member goes past the memory limit of its request, for the tests of a member whose
//! memory grows with its input.

use std::sync::Arc;

use nvs_config::Snapshot;
use nvs_runtime::{Ctx, Helper, OwnedValue, Value};

/// The most bytes a call of `helper` with `args` holds past its memory limit, over limits from 1
/// to 16 MiB. The arguments are the test's own and count against no limit.
pub(crate) fn most_past_the_limit(helper: Helper, args: &[Value]) -> usize {
    most_past_the_limit_in(|ctx| called(helper, ctx, args))
}

/// [`most_past_the_limit`] under the configuration `config`, for a member that needs a grant.
pub(crate) fn most_past_the_limit_under(
    config: &Arc<Snapshot>,
    helper: Helper,
    args: &[Value],
) -> usize {
    most_past_each_limit(Some(config), |ctx| called(helper, ctx, args))
}

/// Calls `helper`, and frees what it returns.
fn called(helper: Helper, ctx: &mut Ctx, args: &[Value]) {
    if let Ok(answer) = nvs_runtime::call(helper, ctx, args) {
        #[expect(unsafe_code, reason = "the call gave this test the one reference")]
        drop(unsafe { OwnedValue::from_raw(answer) });
    }
}

/// [`most_past_the_limit`] of `work`, for a function that is no member.
pub(crate) fn most_past_the_limit_in(work: impl Fn(&mut Ctx)) -> usize {
    most_past_each_limit(None, work)
}

/// The largest limit of the search, in MiB. A test that runs under Miri has an input there that is
/// smaller than every limit, so more than one limit would run the same code again.
const LIMITS: usize = if cfg!(miri) { 1 } else { 16 };

/// [`most_past_the_limit_in`] under the configuration `config`, where there is one.
pub(crate) fn most_past_each_limit(
    config: Option<&Arc<Snapshot>>,
    work: impl Fn(&mut Ctx),
) -> usize {
    let mut most = 0;
    for limit in (1..=LIMITS).map(|step| step << 20) {
        let mut ctx = Ctx::buffered();
        // The configuration sets limits of its own, so the test's limit comes after it.
        if let Some(config) = config {
            ctx.set_config(Arc::clone(config));
        }
        ctx.set_memory_limit(limit);
        work(&mut ctx);
        most = most.max(ctx.memory_peak().saturating_sub(limit));
    }
    most
}
