//! How many host bytes one unit of wasmtime's hostcall fuel may stand for when a result is lifted
//! into [`Val`]s.
//!
//! wasmtime counts one [`Val`] per entry of a list or field of a record, and the bytes of each
//! name and text. The host takes more. Each list and record is collected into a `Vec` that starts
//! with room for four and doubles, a field also has the `String` of its name, and the old block of
//! a `Vec` that grows exists until its entries have moved. [`bytes_per_fuel`] bounds that ratio
//! from the type of the result, so the fuel of a call can be divided by it
//! (`rule:packaging/a-guest-runs-under-the-requests-budget`).
//!
//! **Only what a list repeats counts.** A record, an option or a name outside every list exists
//! once per call, which is a few hundred bytes. So a result with no list has the ratio 1, and a
//! long text is still bounded by all that the request has left.
//!
//! **A text in UTF-16 takes more than it is counted as, also outside a list.** wasmtime counts two
//! bytes per unit. The host's text has up to three, and it grows by doubling. So [`WIDE_TEXT`] is
//! the least ratio of an extension with such texts, for what its imports take too.
//!
//! Only the types that the loader accepts in a result are read: a list, a record, a tuple, a
//! variant, an option, a result and the scalars.

use wasmtime::component::types::ComponentFunc;
use wasmtime::component::{Type, Val};

/// The least room a `Vec` of values makes when it grows from nothing.
const FIRST_ROOM: usize = 4;

/// The most host bytes one unit of fuel stands for in a text that is not UTF-8. A text that grows
/// has its old and its new block at once, at most three times its bytes. A unit of UTF-16 is
/// counted as two bytes and gives three, so the ratio is 4.5.
pub(crate) const WIDE_TEXT: usize = 5;

/// The most host bytes one unit of fuel stands for in the results of `func`.
pub(crate) fn bytes_per_fuel(func: &ComponentFunc) -> usize {
    func.results().map(|ty| of(&ty)).max().unwrap_or(1)
}

/// [`bytes_per_fuel`] for one type outside every list.
fn of(ty: &Type) -> usize {
    match ty {
        Type::List(list) => repeated(&list.ty()),
        Type::Record(record) => most(record.fields().map(|field| field.ty)),
        Type::Tuple(tuple) => most(tuple.types()),
        Type::Variant(variant) => most(variant.cases().filter_map(|case| case.ty)),
        Type::Option(option) => of(&option.ty()),
        Type::Result(result) => most(result.ok().into_iter().chain(result.err())),
        _ => 1,
    }
}

fn most(types: impl Iterator<Item = Type>) -> usize {
    types.map(|ty| of(&ty)).max().unwrap_or(1)
}

/// The least whole ratio that covers a list of `item`. A list of one entry has room for
/// [`FIRST_ROOM`], and a longer one takes at most three times its entries while it grows.
fn repeated(item: &Type) -> usize {
    let entry = size_of::<Val>();
    // A list inside `item` needs its own ratio, whatever stands beside it.
    let mut ratio = of(item).max(FIRST_ROOM);
    while entry * FIRST_ROOM + uncounted(item, ratio) > entry * ratio {
        ratio += 1;
    }
    ratio
}

/// The most host bytes that one value of `ty` takes past `ratio` times its fuel, without its own
/// slot, which whatever contains it counts. It is 0 for a list and a text, because `ratio` is at
/// least the ratio of each.
fn uncounted(ty: &Type, ratio: usize) -> usize {
    let entry = size_of::<Val>();
    let over = |host: usize, fuel: usize| host.saturating_sub(fuel.saturating_mul(ratio));
    match ty {
        Type::Record(record) => {
            let (mut count, mut names, mut inner) = (0, 0, 0);
            for field in record.fields() {
                count += 1;
                names += field.name.len();
                inner += uncounted(&field.ty, ratio);
            }
            let host = room_of(count) * size_of::<(String, Val)>() + names;
            over(host, count * entry + names) + inner
        }
        Type::Tuple(tuple) => {
            let (mut count, mut inner) = (0, 0);
            for ty in tuple.types() {
                count += 1;
                inner += uncounted(&ty, ratio);
            }
            over(room_of(count) * entry, count * entry) + inner
        }
        // The box of a payload and the name of a case are counted at their size.
        Type::Variant(variant) => variant
            .cases()
            .filter_map(|case| case.ty)
            .map(|ty| uncounted(&ty, ratio))
            .max()
            .unwrap_or(0),
        Type::Option(option) => uncounted(&option.ty(), ratio),
        Type::Result(result) => result
            .ok()
            .into_iter()
            .chain(result.err())
            .map(|ty| uncounted(&ty, ratio))
            .max()
            .unwrap_or(0),
        _ => 0,
    }
}

/// The room of a `Vec` that grew one entry at a time to `count`.
fn room_of(count: usize) -> usize {
    match count {
        0 => 0,
        count => count
            .checked_next_power_of_two()
            .unwrap_or(count)
            .max(FIRST_ROOM),
    }
}

#[cfg(test)]
mod tests {
    use wasmtime::component::types::ComponentItem;
    use wasmtime::component::{Component, Val};
    use wasmtime::{Config, Engine};

    /// The ratio of a function that returns the WAT type `ty`.
    fn ratio(ty: &str) -> usize {
        let engine = Engine::new(Config::new().wasm_component_model(true)).expect("it starts");
        let wat = format!(
            r#"(component
  (type $point' (record (field "x" s64) (field "y" s64)))
  (import "point" (type $point (eq $point')))
  (type $one' (record (field "x" s64)))
  (import "one" (type $one (eq $one')))
  (import "get" (func (result {ty}))))"#
        );
        let bytes = wat::parse_str(&wat).expect("the component parses");
        let component = Component::new(&engine, bytes).expect("the component compiles");
        let ty = component.component_type();
        let func = ty.imports(&engine).find_map(|(_, import)| match import.ty {
            ComponentItem::ComponentFunc(func) => Some(func),
            _ => None,
        });
        super::bytes_per_fuel(&func.expect("it imports one function"))
    }

    /// A text and a value outside every list keep all the fuel of the call.
    #[test]
    fn a_result_with_no_list_is_counted_at_its_size() {
        for ty in ["s64", "string", "$point", "(option $point)"] {
            assert_eq!(ratio(ty), 1, "{ty}");
        }
    }

    /// The ratio of a list covers the most that its entries take: four slots for a list of one
    /// entry, and for a record its four slots with names beside them.
    #[test]
    fn a_list_is_counted_at_the_room_its_entries_take() {
        let entry = size_of::<Val>();
        let field = size_of::<(String, Val)>();
        assert_eq!(ratio("(list s64)"), 4);
        assert_eq!(ratio("(list string)"), 4);
        assert_eq!(ratio("(list (list u8))"), 4);
        let of_record = |count: usize| {
            let (host, fuel) = (4 * entry + 4 * field + count, entry + count * entry + count);
            host.div_ceil(fuel)
        };
        assert_eq!(ratio("(list $one)"), of_record(1));
        assert_eq!(ratio("(list $point)"), of_record(2).max(4));
        assert_eq!(ratio("(option (list $one))"), of_record(1));
    }
}
