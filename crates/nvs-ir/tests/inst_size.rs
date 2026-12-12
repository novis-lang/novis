//! What one instruction costs in bytes. A block's list holds every
//! instruction inline, so each byte here is copied at every growth of the list.

use nvs_ir::ids::{Args, IdGen};
use nvs_ir::ir::{Inst, Site};

#[test]
fn an_instruction_costs_a_bounded_number_of_bytes() {
    assert_eq!(size_of::<Option<Site>>(), 16);
    assert!(
        size_of::<Inst>() <= 144,
        "an instruction is {} bytes",
        size_of::<Inst>()
    );
    assert_eq!(size_of::<Args>(), 32);
}

/// A call's arguments stay in order across the move from inline room to the
/// heap, and an insert or a truncate keeps the rest.
#[test]
fn an_argument_list_keeps_its_order_past_its_inline_room() {
    let mut ids = IdGen::new();
    let values: Vec<_> = (0..10).map(|_| ids.next_value()).collect();
    let mut args = Args::new();
    for (i, value) in values.iter().enumerate() {
        args.push(*value);
        assert_eq!(args.as_slice(), &values[..=i]);
    }
    let mut short: Args = values[..3].iter().copied().collect();
    short.insert(1, values[9]);
    assert_eq!(
        short.as_slice(),
        [values[0], values[9], values[1], values[2]]
    );
    args.truncate(2);
    assert_eq!(args, values[..2].to_vec());
    assert_eq!(args.into_iter().collect::<Vec<_>>(), values[..2]);
}
