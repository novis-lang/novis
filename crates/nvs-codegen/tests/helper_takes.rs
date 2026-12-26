//! What each `nvs_ir::ir::Helper` is listed to do is what its runtime body does.
//!
//! The ownership pass and the debugger's slots read three lists: which
//! arguments a helper takes (`Helper::takes`), whether its result is its
//! argument's own reference (`Helper::returns_its_argument`), and whether it
//! may run a program's code (`Helper::may_run_user_code`). A list that is
//! wrong frees a value twice, leaks one, or lends a slot to a call that writes
//! it. So the test calls every helper of `Helper::ALL` and measures.
//!
//! **How an argument is measured.** The test holds one reference to each
//! argument and passes a second one. After the call it releases the result.
//! Then it reads each count in order, and drops both references before it
//! reads the next one, because an earlier argument may contain a later one. A
//! count of one means that the helper took the passed reference.
//!
//! **What it does not show.** A helper is called with every combination of the
//! kinds of value below, and not with every value. A path that needs another
//! value is not reached. Each helper returns at least once, but for the ones
//! that never do.

mod common;

use std::collections::{BTreeSet, HashMap};

use common::*;
use nvs_ir::ir::Helper;
use nvs_runtime::{Decimal, NvsFn, NvsStr, OwnedValue, Tag, call_unchecked};

/// What a body that a helper may run prints.
const RAN: &[u8] = b"<ran>";

/// Makes the values that only a compiled program can make.
///
/// Both added properties of the error are written, so the index of
/// [`Kind::Int`] names one with a value.
const MAKE: &str = r#"<?nvs
use Notes;

extend RuntimeError as Notes {
    public ?string $first;
    public ?string $second;
}

class Post {
    public const string toString = "a constant";

    public int $n = 1;

    public function toString(): string {
        echo "<ran>";
        return "a post";
    }
}
class Make {
    public static function map(): array<mixed> {
        return ["toString" => Core\Str::repeat("v", 3), "row" => ["k" => Core\Str::repeat("w", 3)]];
    }

    public static function full(): array<mixed> {
        return ["toString" => [9223372036854775807 => Core\Str::repeat("w", 3)]];
    }

    public static function numbers(): array<int> {
        array<int> $numbers = [];
        $numbers[] = 0;
        $numbers[] = 1;
        return $numbers;
    }

    public static function object(): Post {
        return new Post();
    }

    public static function error(): RuntimeError {
        RuntimeError $error = new RuntimeError("replaced");
        $error->first = Core\Str::repeat("f", 3);
        $error->second = Core\Str::repeat("s", 3);
        return $error;
    }

    public static function type(): class<Post> {
        return Post::class as class<Post>;
    }

    public static function callable(): callable {
        string $kept = Core\Str::repeat("c", 3);
        return fn (mixed $given): string => {
            echo "<ran>";
            return $kept;
        };
    }
}
"#;

/// The kinds of value an argument may be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Null,
    Bool,
    Int,
    Uint,
    Float,
    /// A `float` with no fraction, which is also an `int`.
    Whole,
    Decimal,
    /// `"12"`, which is also a number.
    Digits,
    /// The element description of an `array<int>` (`Helper::ToArrayOf`).
    IntElements,
    /// The element description of an `array<float>`.
    FloatElements,
    /// `[0, 1]`. Each key is one of its entries, so it is also a list of cases
    /// that it is keyed by (`Helper::ToEnumKeyed`).
    Numbers,
    /// `"toString"`: the first key of [`Kind::Map`], and the name of a method
    /// and of a constant.
    Str,
    /// `"row"`: the second key of [`Kind::Map`].
    Row,
    /// `"k"`: the key inside the row of [`Kind::Map`].
    Key,
    Bytes,
    Map,
    /// An array whose row takes no append, because its next key is taken.
    Full,
    Callable,
    Object,
    /// A `Throwable` with two added properties (`Helper::AddedSet`).
    Error,
    Class,
}

/// Every kind a helper of one or two arguments is called with.
const EVERY: &[Kind] = &[
    Kind::Null,
    Kind::Bool,
    Kind::Int,
    Kind::Uint,
    Kind::Float,
    Kind::Whole,
    Kind::Decimal,
    Kind::Digits,
    Kind::Str,
    Kind::Bytes,
    Kind::Map,
    Kind::Callable,
    Kind::Object,
    Kind::Class,
];

/// The kinds a helper of more arguments is called with, so the calls stay few.
const FEW: &[Kind] = &[
    Kind::Int,
    Kind::Str,
    Kind::Map,
    Kind::Callable,
    Kind::Object,
];

/// Every list of `arity` kinds.
fn combinations(arity: usize) -> Vec<Vec<Kind>> {
    let kinds = if arity > 2 { FEW } else { EVERY };
    let mut lists = vec![Vec::new()];
    for _ in 0..arity {
        lists = lists
            .iter()
            .flat_map(|list| {
                kinds.iter().map(|&kind| {
                    let mut longer = list.clone();
                    longer.push(kind);
                    longer
                })
            })
            .collect();
    }
    lists
}

/// The argument lists of a helper that reads its arguments' types without a
/// check. `None` for every other helper.
fn typed_lists(helper: Helper) -> Option<Vec<Vec<Kind>>> {
    let stored = [
        Kind::Str,
        Kind::Bytes,
        Kind::Map,
        Kind::Callable,
        Kind::Object,
    ];
    let texts = |given: &[Kind]| given.iter().map(|&kind| vec![kind, Kind::Str]).collect();
    Some(match helper {
        Helper::ArrayWriteThrough => stored
            .iter()
            .flat_map(|&value| {
                [
                    vec![Kind::Map, Kind::Row, Kind::Key, value],
                    vec![Kind::Map, Kind::Row, Kind::Null, value],
                    // This one throws.
                    vec![Kind::Full, Kind::Str, Kind::Null, value],
                ]
            })
            .collect(),
        Helper::ArrayInoutWrite => stored
            .iter()
            .flat_map(|&value| {
                [
                    vec![Kind::Map, Kind::Map, Kind::Int, value],
                    // `Full` has no entry `row`, so this one throws.
                    vec![Kind::Full, Kind::Map, Kind::Int, value],
                ]
            })
            .collect(),
        Helper::ArrayStrAppendThrough => vec![
            vec![Kind::Map, Kind::Row, Kind::Key, Kind::Str],
            vec![Kind::Map, Kind::Null, Kind::Str, Kind::Str],
            vec![Kind::Map, Kind::Row, Kind::Str, Kind::Str],
        ],
        Helper::ArrayUnsetThrough => vec![
            vec![Kind::Map, Kind::Row, Kind::Key],
            vec![Kind::Map, Kind::Key, Kind::Row],
        ],
        Helper::CloneOperandNotAnObject => {
            vec![vec![Kind::Str], vec![Kind::Map], vec![Kind::Bytes]]
        }
        Helper::SingleValueMismatch => texts(EVERY),
        // The second text is no encoded class, so the first argument is no
        // string and nothing reads the second one as a class.
        Helper::PropertyPathMismatch | Helper::StringHolesMismatch => {
            texts(&[Kind::Map, Kind::Bytes, Kind::Object])
        }
        _ => return None,
    })
}

/// The argument lists a helper is called with besides [`combinations`], where
/// its `Ok` path needs two values that fit each other.
fn more_lists(helper: Helper) -> Vec<Vec<Kind>> {
    match helper {
        Helper::ToArrayOf | Helper::ToArrayOfOrNull => vec![
            vec![Kind::Numbers, Kind::IntElements],
            // This one gives a new array.
            vec![Kind::Numbers, Kind::FloatElements],
            vec![Kind::Map, Kind::IntElements],
        ],
        Helper::ToEnumKeyed | Helper::ToEnumKeyedOrNull => vec![
            vec![Kind::Numbers, Kind::Numbers],
            vec![Kind::Map, Kind::Numbers],
        ],
        // The report of a replaced error.
        Helper::FinishReplaces => vec![vec![Kind::Error]],
        Helper::AddedHas => vec![vec![Kind::Error, Kind::Int]],
        Helper::AddedGet => vec![
            vec![Kind::Error, Kind::Int, Kind::Null],
            vec![Kind::Error, Kind::Int, Kind::Str],
        ],
        Helper::AddedSet => FEW
            .iter()
            .map(|&value| vec![Kind::Error, Kind::Int, value])
            .collect(),
        _ => Vec::new(),
    }
}

fn make(unit: &nvs_codegen::Unit, ctx: &mut Ctx, kind: Kind) -> OwnedValue {
    let method = match kind {
        Kind::Null => return OwnedValue::null(),
        Kind::Bool => return OwnedValue::bool(true),
        Kind::Int => return OwnedValue::int(1),
        Kind::Uint => return OwnedValue::uint(2),
        Kind::Float => return OwnedValue::float(1.5),
        Kind::Whole => return OwnedValue::float(2.0),
        Kind::Digits => return OwnedValue::text("12"),
        Kind::IntElements => return OwnedValue::uint(Tag::Int as u64),
        Kind::FloatElements => return OwnedValue::uint(Tag::Float as u64),
        Kind::Decimal => return OwnedValue::decimal(Decimal::from_i64(3)),
        Kind::Str => return OwnedValue::text("toString"),
        Kind::Row => return OwnedValue::text("row"),
        Kind::Key => return OwnedValue::text("k"),
        Kind::Bytes => return OwnedValue::bytes(NvsStr::new(b"some bytes")),
        Kind::Map => "map",
        Kind::Numbers => "numbers",
        Kind::Full => "full",
        Kind::Callable => "callable",
        Kind::Object => "object",
        Kind::Error => "error",
        Kind::Class => "type",
    };
    #[expect(unsafe_code, reason = "each method of `Make` has no parameter")]
    // SAFETY: as the reason says, and the result's one reference is the caller's.
    unsafe {
        let value = unit
            .call_static(ctx, "Make", method, &[])
            .expect("the method was compiled")
            .expect("the method ran");
        OwnedValue::from_raw(value)
    }
}

/// `nvs_call_callable` with one argument for the callable, in the signature of
/// a helper with a fixed number of slots.
#[expect(
    unsafe_code,
    reason = "the caller's contract is the helper's, with two slots"
)]
unsafe extern "C" fn call_callable(ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
    // SAFETY: the caller passes two slots.
    unsafe { nvs_runtime::callable::nvs_call_callable(ctx, args, 2, out) }
}

/// `nvs_call_callable_proven`, as [`call_callable`].
#[expect(
    unsafe_code,
    reason = "the caller's contract is the helper's, with two slots"
)]
unsafe extern "C" fn call_proven(ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
    // SAFETY: the caller passes two slots, and the callable takes a `mixed`.
    unsafe { nvs_runtime::callable::nvs_call_callable_proven(ctx, args, 2, out) }
}

/// The function a helper is, and the number of slots it reads.
fn entry(helper: Helper, addresses: &HashMap<&'static str, *const u8>) -> (NvsFn, usize) {
    match helper {
        Helper::CallCallable => return (call_callable, 2),
        Helper::CallCallableProven => return (call_proven, 2),
        _ => {}
    }
    let symbol = nvs_codegen::helper_symbol(helper).expect("every variant has a symbol");
    let arity = nvs_stdlib::arity_of(symbol)
        .unwrap_or_else(|| panic!("`{symbol}` states no number of slots"));
    let address = addresses[symbol];
    #[expect(
        unsafe_code,
        reason = "a symbol with an arity is a helper of `nvs_helper!`"
    )]
    // SAFETY: as the reason says, and each such helper has this signature.
    let function = unsafe { std::mem::transmute::<*const u8, NvsFn>(address) };
    (function, arity)
}

/// What one call did.
struct Measured {
    returned: bool,
    /// The arguments whose passed reference is gone.
    taken: Vec<usize>,
    /// A program's code ran before the call returned.
    ran: bool,
}

fn measure(unit: &nvs_codegen::Unit, helper: Helper, function: NvsFn, kinds: &[Kind]) -> Measured {
    let mut ctx = Ctx::buffered();
    unit.install_in(&mut ctx);
    let held: Vec<OwnedValue> = kinds
        .iter()
        .map(|&kind| make(unit, &mut ctx, kind))
        .collect();
    let counted: Vec<bool> = held
        .iter()
        .map(|value| value.get().refcount() == Some(1))
        .collect();
    for (kind, counted) in kinds.iter().zip(&counted) {
        let has_a_count = matches!(
            kind,
            Kind::Bytes
                | Kind::Map
                | Kind::Full
                | Kind::Numbers
                | Kind::Callable
                | Kind::Object
                | Kind::Error
        );
        assert!(
            *counted || !has_a_count,
            "the count of {kind:?} is not measured"
        );
    }
    let passed: Vec<Value> = held.iter().map(|value| value.clone().into_raw()).collect();
    let _ = ctx.take_buffered_output();

    #[expect(
        unsafe_code,
        reason = "the list has the helper's number of slots, each value is live, and each \
                  passed reference is given up"
    )]
    // SAFETY: as the reason says. A helper that reads a type without a check
    // gets its list from `typed_lists`.
    let result = unsafe { call_unchecked(function, &mut ctx, &passed) };

    let output = ctx.take_buffered_output().unwrap_or_default();
    let ran = output.windows(RAN.len()).any(|bytes| bytes == RAN);
    let returned = result.is_ok();
    drop(ctx.take_thrown());
    // A result that is the argument's own reference is released with it below.
    // An entry read by key is borrowed from its array.
    let borrowed = matches!(
        helper,
        Helper::ValueIndexGet | Helper::ValueIndexOptionalGet
    );
    if let Ok(value) = result
        && !borrowed
        && !(helper.returns_its_argument()
            && value.tag() == passed[0].tag()
            && value.bits() == passed[0].bits())
    {
        #[expect(unsafe_code, reason = "the call's result owns one reference")]
        // SAFETY: as the reason says.
        drop(unsafe { OwnedValue::from_raw(value) });
    }

    let mut taken = Vec::new();
    for (at, owned) in held.into_iter().enumerate() {
        if !counted[at] {
            continue;
        }
        match owned.get().refcount() {
            Some(1) => taken.push(at),
            Some(2) => {
                #[expect(unsafe_code, reason = "the count says that this reference is left")]
                // SAFETY: as the reason says.
                drop(unsafe { OwnedValue::from_raw(passed[at]) });
            }
            other => panic!(
                "{helper:?} on {kinds:?} leaves argument {at} with the count {other:?}, \
                 where 2 is a borrow and 1 is a take"
            ),
        }
    }
    Measured {
        returned,
        taken,
        ran,
    }
}

#[test]
fn every_helper_does_what_its_lists_say() {
    let unit = compile(MAKE).expect("the fixture compiles");
    let addresses: HashMap<_, _> = nvs_runtime::symbols().into_iter().collect();
    let mut wrong = Vec::new();
    let mut never_returned = Vec::new();
    let mut never_ran = Vec::new();
    for &helper in Helper::ALL {
        let (function, arity) = entry(helper, &addresses);
        let mut lists = typed_lists(helper).unwrap_or_else(|| combinations(arity));
        lists.extend(more_lists(helper));
        let (mut taken, mut returned, mut ran) = (BTreeSet::new(), false, false);
        for kinds in &lists {
            assert_eq!(kinds.len(), arity, "the argument list of {helper:?}");
            let one = measure(&unit, helper, function, kinds);
            taken.extend(one.taken);
            returned |= one.returned;
            ran |= one.ran;
        }
        let listed: BTreeSet<usize> = helper.takes().iter().copied().collect();
        if taken != listed {
            wrong.push(format!(
                "{helper:?} takes {taken:?}, and is listed with {listed:?}"
            ));
        }
        if ran && !helper.may_run_user_code() {
            wrong.push(format!(
                "{helper:?} runs a program's code, and is listed not to"
            ));
        }
        if !ran && helper.may_run_user_code() {
            never_ran.push(helper);
        }
        if !returned {
            never_returned.push(helper);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    // Listed as running code, and no call here shows it.
    assert_eq!(
        never_ran,
        [Helper::Exit, Helper::FinishReplaces],
        "no call ran a program's code"
    );
    // The helpers that never return `Ok`.
    let by_design = [
        Helper::TypeCheckFailed,
        Helper::CovariantRejected,
        Helper::Exit,
        Helper::SingleValueMismatch,
        Helper::PropertyPathMismatch,
        Helper::StringHolesMismatch,
        Helper::CloneOperandNotAnObject,
    ];
    assert_eq!(never_returned, by_design, "no call returned");
}
