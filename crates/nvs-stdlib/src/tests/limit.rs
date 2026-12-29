//! How far a member goes past the memory limit of its request, for the tests of a member whose
//! memory grows with its input.

use std::sync::Arc;

use nvs_config::Snapshot;
use nvs_runtime::{Ctx, Helper, OwnedValue, Value, budget};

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
    let (mut most, mut step) = (0, 1);
    while step <= LIMITS {
        let limit = step << 20;
        let mut ctx = Ctx::buffered();
        // The configuration sets limits of its own, so the test's limit comes after it.
        if let Some(config) = config {
            ctx.set_config(Arc::clone(config));
        }
        ctx.set_memory_limit(limit);
        work(&mut ctx);
        most = most.max(ctx.memory_peak().saturating_sub(limit));
        step = if budget::SANITIZER {
            (step + 1).max(next_other_run(&ctx, limit).div_ceil(1 << 20))
        } else {
            step + 1
        };
    }
    most
}

/// The smallest limit under which the work may run other code than it did under `limit`, in
/// bytes. A sanitizer build tries only those limits: it is there for the code of each refusal, and
/// every other test build measures the bytes at each limit.
///
/// Work that stayed under `limit` until its first refusal takes the same way to the same refusal
/// under each limit that does not afford the refused bytes. Work that was refused nothing runs
/// again at twice the limit, because the refusal of a context it made itself is not seen here.
fn next_other_run(ctx: &Ctx, limit: usize) -> usize {
    if ctx.memory_peak() > limit {
        return limit;
    }
    let state = budget::thread_state();
    if !state.refused {
        return limit * 2;
    }
    let base = budget::live_bytes() - ctx.memory_used().cast_signed();
    usize::try_from(state.refused_at - base).unwrap_or(0)
}
