//! What one instruction costs in bytes. A block's list holds every
//! instruction inline, so each byte here is copied at every growth of the list.

use nvs_ir::ir::{Inst, Site};

#[test]
fn an_instruction_costs_a_bounded_number_of_bytes() {
    assert_eq!(size_of::<Option<Site>>(), 16);
    assert!(
        size_of::<Inst>() <= 144,
        "an instruction is {} bytes",
        size_of::<Inst>()
    );
}
