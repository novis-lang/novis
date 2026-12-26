//! The natural ordering of two `Value`s — what "smaller" means when no
//! comparator was given.
//!
//! Not a domain: [`crate::arr`]'s `sort`/`min`/`max` and [`crate::math`]'s
//! `min`/`max`/`clamp` are the same question asked about a container and about
//! two loose values, and a domain that decided it for itself would make
//! `Math::min($a, $b)` and `Arr::min([$a, $b])` answerable differently. It
//! lives beside [`crate::granularity`] for exactly the reason that module
//! states: more than one domain reaches for it, so no domain owns it.

use nvs_runtime::{Ctx, Decimal, Fault, Tag, ThrownClass, Value};

/// The natural ordering of two values, or a throw for a pair that has none.
///
/// One row per representation, and nothing crosses between rows except the
/// numeric ones:
///
/// * `null` — one value, so always equal.
/// * `bool` — `false` before `true`.
/// * `int`/`uint` — exactly, through `i128`, so no large `uint` is rounded.
/// * `decimal` against anything numeric — exactly, through
///   [`Decimal::compare`] and [`Decimal::compare_f64`]. It orders against the
///   other numeric rows rather than only against its own, because
///   `rule:types/conversion`'s first row
///   makes an `int`/`uint` exact as a `decimal` and `rule:types/decimal`
///   permits the `decimal`/`float` comparison even where their *arithmetic* has no common
///   type. Scale does not enter it: `1.10` and `1.1000` are equal.
/// * `float` against anything numeric — `f64::total_cmp` over an [`ordered`]
///   `NaN`, which is a real total order (unlike `partial_cmp`, which a `NaN`
///   makes intransitive and therefore unusable by any sort at all). Its two
///   visible consequences are that `-0.0` sorts before `0.0` and that a `NaN`
///   sorts below every number rather than throwing.
/// * `string` — **bytewise**, never numerically. See
///   [`crate::arr::nvs_core_arr_sort`], which owns that divergence from PHP.
///
/// * two objects — `rule:classes/comparable`'s `compareTo`, through
///   `nvs_runtime::call_compare_to`, which is the one entry point that knows
///   both conventions a class can carry it under. A class that does not
///   implement `Comparable` falls through to the throw below, which is the
///   same answer the operators give it. Both sides must be objects: a
///   `compareTo` declares its parameter at the class that wrote it, so handing
///   it a scalar is a call the checker never saw. Two objects of different
///   classes throw a `LogicError` before `compareTo` runs ([`one_class`]).
///
/// Anything else — an array, a `bytes`, a class value, an object whose class
/// has no `compareTo`, or two different rows above — is `THROWN`, naming both
/// types and the `member` that asked. A class value's message also says to
/// sort by the name with `as string`. A `bytes` is worth calling out: it shares the
/// `string` heap shape and would order bytewise the same way, but
/// `rule:types/bytes` gives it no ordering and [`Value::as_str_bytes`]
/// deliberately answers `None` for it, so two `bytes` have no natural order
/// here and a sort over them takes `{ comparator: ... }` with
/// `Core\Bytes::compare`. Giving it a row is a one-line change in this
/// function and one row in [`crate::sort`], once a rule says so.
///
/// `ctx` is what the object row needs and no other row touches: a `compareTo`
/// is a call, and a call needs the context it may throw into.
pub(crate) fn compare_values(
    ctx: &mut Ctx,
    left: &Value,
    right: &Value,
    member: &str,
) -> Result<std::cmp::Ordering, Fault> {
    use std::cmp::Ordering;

    if let (Some(Tag::Null), Some(Tag::Null)) = (left.tag(), right.tag()) {
        return Ok(Ordering::Equal);
    }
    if let (Some(a), Some(b)) = (left.as_bool(), right.as_bool()) {
        return Ok(a.cmp(&b));
    }
    if let (Some(a), Some(b)) = (left.as_str_bytes(), right.as_str_bytes()) {
        return Ok(a.cmp(b));
    }
    // Ahead of the block below rather than inside it: a `decimal` is exact and
    // the widening that would put it into `Numeric` is not, so the pair is
    // answered where both sides are still what they are.
    if let Some(a) = left.as_decimal() {
        if let Some(order) = against_decimal(a, right) {
            return Ok(order);
        }
    } else if let Some(b) = right.as_decimal()
        && let Some(order) = against_decimal(b, left)
    {
        return Ok(order.reverse());
    }
    if let (Some(a), Some(b)) = (numeric(left), numeric(right)) {
        return Ok(match (a, b) {
            (Numeric::Integer(a), Numeric::Integer(b)) => a.cmp(&b),
            (Numeric::Integer(a), Numeric::Real(b)) => real(a).total_cmp(&ordered(b)),
            (Numeric::Real(a), Numeric::Integer(b)) => ordered(a).total_cmp(&real(b)),
            (Numeric::Real(a), Numeric::Real(b)) => ordered(a).total_cmp(&ordered(b)),
        });
    }
    // Last, because every row above is a representation this module reads for
    // itself and this one is a call out of it.
    if left.obj_ptr().is_some() && right.obj_ptr().is_some() {
        one_class(*left, *right, member)?;
        if let Some(verdict) = nvs_runtime::call_compare_to(ctx, *left, *right, member)? {
            return sign_of(verdict, member);
        }
    }
    // A class value has no order. The error says to sort by the class name.
    if left.tag() == Some(Tag::Class) || right.tag() == Some(Tag::Class) {
        return Err(Fault::thrown(format!(
            "{member} cannot order a class. To sort classes by name, convert each one \
             with `as string`."
        )));
    }
    Err(Fault::thrown(format!(
        "{member} has no natural order for a `{}` against a `{}`. Only two numbers, two \
         strings, two bools or two nulls have one. Give `Core\\Arr::sort` a `comparator`, or \
         implement `Comparable` in the class of the objects.",
        left.tag().map_or("value", Tag::describe),
        right.tag().map_or("value", Tag::describe)
    )))
}

/// Checks that two objects have the same run-time class, which every caller of
/// a `compareTo` asks first.
///
/// `compareTo(self $other)` reads its argument as its own class, so on an
/// object of another class it would read a slot that holds another property.
/// A subclass is another class here, as it is for the operators. It costs one
/// pointer comparison and no memory.
///
/// # Errors
///
/// A `LogicError` naming `member` where the classes differ
/// (`rule:classes/comparable-is-same-class-only`).
pub(crate) fn one_class(left: Value, right: Value, member: &str) -> Result<(), Fault> {
    if crate::instance::is_one_class_pair(left, right) {
        return Ok(());
    }
    Err(Fault::thrown_as(
        ThrownClass::Logic,
        format!(
            "`{member}` compares two objects of different classes. Both objects must have the \
             same class."
        ),
    ))
}

/// A verdict's sign, releasing the verdict itself.
///
/// Every path that produces one — a comparator callable, a compiled `compareTo`,
/// a `Core` class's comparer — hands back a *fresh* reference, so a member
/// answering a heap value would otherwise leak one per comparison.
///
/// # Errors
///
/// [`comparator_sign`]'s, unchanged.
pub(crate) fn sign_of(verdict: Value, member: &str) -> Result<std::cmp::Ordering, Fault> {
    #[expect(
        unsafe_code,
        reason = "the verdict is a fresh value this frame owns and has not \
                  handed anywhere"
    )]
    let verdict = unsafe { nvs_runtime::OwnedValue::from_raw(verdict) };
    let sign = comparator_sign(verdict.get(), member);
    drop(verdict);
    sign
}

/// A comparator's verdict as an [`std::cmp::Ordering`] — negative, zero or
/// positive, exactly `usort`'s contract.
///
/// A `float` verdict is accepted for the same reason `int` is: the contract is
/// about the *sign*, and a comparator written as a subtraction of two floats
/// is the shape PHP code already has. A `NaN` has no sign, so it is a throw
/// rather than a silent `Equal`.
///
/// Here rather than on [`crate::arr`] for this module's own reason: a heap
/// takes a comparator too ([`crate::heap`]), and two domains reading one
/// verdict differently is exactly what a shared home prevents. `member` is the
/// fully-qualified member, since the two spell theirs differently.
pub(crate) fn comparator_sign(verdict: Value, member: &str) -> Result<std::cmp::Ordering, Fault> {
    if let Some(int) = verdict.as_int() {
        return Ok(int.cmp(&0));
    }
    if let Some(uint) = verdict.as_uint() {
        return Ok(uint.cmp(&0));
    }
    if let Some(float) = verdict.as_float() {
        return float.partial_cmp(&0.0).ok_or_else(|| {
            Fault::thrown(format!(
                "{member}'s comparator returned NaN, which has no ordering"
            ))
        });
    }
    Err(Fault::fatal(format!(
        "{member}'s comparator returned tag {}, not a number",
        verdict.tag_byte()
    )))
}

/// A `decimal` against any other number, or `None` for a value that is not
/// one — in which case the pair has no numeric order and
/// [`compare_values`]'s throw is the answer.
///
/// Every row is exact: `rule:types/conversion` makes an `int`/`uint` exact as a
/// `decimal`, and [`Decimal::compare_f64`] reads the `float` at the value it
/// prints as rather than widening either side.
fn against_decimal(left: Decimal, right: &Value) -> Option<std::cmp::Ordering> {
    use std::cmp::Ordering;

    if let Some(other) = right.as_decimal() {
        return Some(left.compare(other));
    }
    if let Some(int) = right.as_int() {
        return Some(left.compare(Decimal::from_i64(int)));
    }
    if let Some(uint) = right.as_uint() {
        return Some(left.compare(Decimal::from_u64(uint)));
    }
    let float = right.as_float()?;
    // The `float` row's own reading of a `NaN`, so a sort over a mixed array
    // stays total whichever pair it happens to ask about: [`ordered`] puts a
    // `NaN` below every number, and this puts the `decimal` above it.
    Some(left.compare_f64(float).unwrap_or({
        if float.is_nan() || float.is_sign_negative() {
            Ordering::Greater
        } else {
            Ordering::Less
        }
    }))
}

/// One value's numeric content, or `None` for a value that has none.
#[derive(Clone, Copy)]
enum Numeric {
    /// An `int` or a `uint`, widened so the two compare exactly.
    Integer(i128),
    /// A `float`.
    Real(f64),
}

fn numeric(value: &Value) -> Option<Numeric> {
    if let Some(int) = value.as_int() {
        return Some(Numeric::Integer(i128::from(int)));
    }
    if let Some(uint) = value.as_uint() {
        return Some(Numeric::Integer(i128::from(uint)));
    }
    value.as_float().map(Numeric::Real)
}

/// An exact integer as the `f64` it is compared against.
#[expect(
    clippy::cast_precision_loss,
    reason = "an integer past 2^53 loses low bits on the way to `f64`, which \
              is the same rounding `rule:types/arithmetic`'s int-to-float widening \
              already allows; the alternative is a mixed int/float array \
              having no order at all"
)]
fn real(value: i128) -> f64 {
    value as f64
}

/// A `float` as this ordering reads it: every `NaN` is one `NaN`, and every
/// other value is itself.
///
/// `f64::total_cmp` places a `NaN` by its sign bit, and that bit is not a
/// fact about the value — the same expression produces a negative `NaN` where
/// the hardware's default one is negative and a positive `NaN` where it is
/// not, so an ordering that read it would answer `Math::min($nan, 1.0)` with
/// the `NaN` on one machine and with `1.0` on the next. One end is chosen here
/// instead, for every `NaN` and on every platform, and it is the low end: a
/// `NaN` that reached a fold is answered back by `min` and dropped by `max`,
/// which is the pair that keeps it visible where it entered.
pub(crate) fn ordered(value: f64) -> f64 {
    if value.is_nan() {
        BELOW_EVERY_NUMBER
    } else {
        value
    }
}

/// The one `NaN` [`ordered`] compares with: a quiet `NaN` with its sign bit
/// set, which `f64::total_cmp` ranks below `-INFINITY`.
const BELOW_EVERY_NUMBER: f64 = f64::from_bits(0xFFF8_0000_0000_0000);

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::Cell;

    use nvs_runtime::{ClassId, ClassTable, MethodRow, NvsObj, OutputSink, OwnedValue};

    use super::*;

    thread_local! {
        /// How many times [`counted`] ran on this thread.
        static RUNS: Cell<usize> = const { Cell::new(0) };
    }

    /// A `compareTo` that counts its runs and returns `0`.
    #[expect(
        unsafe_code,
        reason = "`call_method` passes exactly the receiver and one argument, \
                  each retained for this callee to release, and the result \
                  pointer is one value wide"
    )]
    unsafe extern "C" fn counted(_ctx: *mut Ctx, args: *const Value, out: *mut Value) -> i32 {
        unsafe {
            for slot in 0..2 {
                drop(OwnedValue::from_raw(*args.add(slot)));
            }
            out.write(Value::int(0));
        }
        RUNS.with(|runs| runs.set(runs.get() + 1));
        nvs_runtime::OK
    }

    /// Three classes whose `compareTo` is [`counted`]. `SalePrice` extends
    /// `Price`, and `Label` is unrelated.
    pub(crate) struct Ordered {
        table: ClassTable,
        pub(crate) price: ClassId,
        pub(crate) sale: ClassId,
        pub(crate) label: ClassId,
    }

    impl Ordered {
        pub(crate) fn new() -> Self {
            RUNS.with(|runs| runs.set(0));
            let mut table = ClassTable::new();
            let price = table.define("Price", &["cents"], &[]);
            let sale = table.define("SalePrice", &["cents"], &[price]);
            let label = table.define("Label", &["size"], &[]);
            for id in [price, sale, label] {
                #[expect(
                    unsafe_code,
                    reason = "each row's address is a function of this test that reads the slots \
                              the row declares, or one nothing here calls"
                )]
                unsafe {
                    table.set_methods(
                        id,
                        vec![MethodRow {
                            name: "compareTo".into(),
                            code: (counted as *const ()).cast(),
                            arity: 1,
                            param_tags: u64::from(nvs_runtime::CALLABLE_PARAM_TAG_ANY),
                            param_names: Default::default(),
                            param_types: Default::default(),
                            public: true,
                            protected: false,
                            native: false,
                            param_classes: Default::default(),
                            param_checks: Default::default(),
                            is_static: false,
                            by_reference: false,
                            declaring: None,
                        }],
                    );
                }
            }
            Self {
                table,
                price,
                sale,
                label,
            }
        }

        /// A new object of `class`, which the caller drops before `self`.
        pub(crate) fn object(&self, class: ClassId) -> OwnedValue {
            #[expect(
                unsafe_code,
                reason = "every test drops its objects before the table, so the \
                          descriptor outlives each of them"
            )]
            let object = unsafe { NvsObj::new(self.table.desc(class)) };
            object.set_field(0, Value::int(1));
            OwnedValue::from(object)
        }

        /// How many times a `compareTo` ran since [`Ordered::new`].
        pub(crate) fn runs() -> usize {
            RUNS.with(Cell::get)
        }
    }

    /// Asserts that `result` is the `LogicError` of [`one_class`] for `member`.
    pub(crate) fn assert_refused<T: std::fmt::Debug>(result: Result<T, Fault>, member: &str) {
        let Err(Fault::Thrown(class, message)) = result else {
            panic!("two objects of different classes must throw");
        };
        assert_eq!(class, ThrownClass::Logic);
        assert_eq!(
            message.into_owned(),
            format!(
                "`{member}` compares two objects of different classes. Both objects must have \
                 the same class."
            )
        );
    }

    /// Compares both directions of a pair for every kind of member that reads
    /// the natural order, and then one same-class pair, which must run.
    fn refuses(classes: &Ordered, left: ClassId, right: ClassId) {
        let mut ctx = Ctx::new(OutputSink::Sink);
        let (a, b) = (classes.object(left), classes.object(right));
        for member in [r"Core\Arr::sort", r"Core\Arr::min", r"Core\Heap::push"] {
            assert_refused(compare_values(&mut ctx, &a.get(), &b.get(), member), member);
            assert_refused(compare_values(&mut ctx, &b.get(), &a.get(), member), member);
        }
        assert_eq!(Ordered::runs(), 0, "no `compareTo` ran");
        let twin = classes.object(left);
        let same = compare_values(&mut ctx, &a.get(), &twin.get(), r"Core\Arr::sort");
        assert!(matches!(same, Ok(std::cmp::Ordering::Equal)));
        assert_eq!(Ordered::runs(), 1, "one class runs its `compareTo`");
    }

    // covers: Core\Arr::sort, Core\Arr::min, Core\Heap::push
    #[test]
    fn one_class_order_compare_values_throws_for_two_classes() {
        let classes = Ordered::new();
        refuses(&classes, classes.price, classes.label);
    }

    // covers: Core\Arr::sort, Core\Arr::min, Core\Heap::push
    #[test]
    fn one_class_order_compare_values_throws_for_a_class_and_its_subclass() {
        let classes = Ordered::new();
        refuses(&classes, classes.price, classes.sale);
    }
}
