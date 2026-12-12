//! A function's blocks share one list of instructions (`nvs_ir::ir::InstList`).
//! An edit through `Function` keeps every block's own range, packs blocks that
//! were built one list each, and never changes a clone of the function.

use nvs_ir::ids::IdGen;
use nvs_ir::ir::{BasicBlock, Function, Inst, InstKind, ParamChecks, Terminator};
use nvs_ir::ty::Ty;

fn int(ids: &mut IdGen, n: i64) -> Inst {
    Inst {
        result: Some(ids.next_value()),
        ty: Some(Ty::Int),
        kind: InstKind::ConstInt(n),
        on_error: None,
        raise_site: None,
    }
}

/// A function of three blocks, each built as its own list, the way a
/// synthesized function is: `[1, 2]`, `[]` and `[3]`.
fn three_blocks() -> Function {
    let mut ids = IdGen::new();
    let lists = [
        vec![int(&mut ids, 1), int(&mut ids, 2)],
        vec![],
        vec![int(&mut ids, 3)],
    ];
    let blocks: Vec<BasicBlock> = lists
        .into_iter()
        .map(|insts| BasicBlock {
            id: ids.next_block(),
            insts: insts.into(),
            term: Terminator::Return(None),
        })
        .collect();
    Function {
        name: "f".to_owned(),
        params: Vec::new(),
        ret: Ty::Void,
        entry: blocks[0].id,
        blocks,
        stmt_spans: Vec::new(),
        edge_spans: Vec::new(),
        debug_slots: None,
        debug_returns_secret: false,
        debug_catches: Vec::new(),
        param_checks: ParamChecks::default(),
        own_entry_loops: Vec::new(),
        form_candidates: Vec::new(),
        form_infos: Vec::new(),
        stub: None,
    }
}

fn numbers(f: &Function) -> Vec<Vec<i64>> {
    f.blocks
        .iter()
        .map(|block| {
            block
                .insts
                .iter()
                .map(|inst| match inst.kind {
                    InstKind::ConstInt(n) => n,
                    _ => panic!("the fixture holds only integers"),
                })
                .collect()
        })
        .collect()
}

#[test]
fn a_rewrite_keeps_each_block_its_own_instructions() {
    let mut f = three_blocks();
    let mut ids = IdGen::new();
    f.rewrite_insts(2, |b, old, insts| {
        for inst in old {
            insts.push(inst);
        }
        insts.push(int(&mut ids, 10 * (i64::try_from(b).unwrap() + 1)));
    });
    assert_eq!(numbers(&f), [vec![1, 2, 10], vec![20], vec![3, 30]]);
    f.retain_insts(|inst| !matches!(inst.kind, InstKind::ConstInt(20)));
    assert_eq!(numbers(&f), [vec![1, 2, 10], vec![], vec![3, 30]]);
}

#[test]
fn an_edit_of_a_clone_leaves_the_function_as_it_was() {
    let mut f = three_blocks();
    // The first edit packs the three lists into one.
    f.edit_inst((2, 0), |inst| inst.kind = InstKind::ConstInt(4));
    let original = f.clone();
    f.edit_inst((0, 1), |inst| inst.kind = InstKind::ConstInt(5));
    f.edit_insts(|_, insts| {
        for inst in insts {
            if let InstKind::ConstInt(n) = &mut inst.kind {
                *n += 100;
            }
        }
    });
    assert_eq!(numbers(&f), [vec![101, 105], vec![], vec![104]]);
    assert_eq!(numbers(&original), [vec![1, 2], vec![], vec![4]]);
}
