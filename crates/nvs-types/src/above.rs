//! The one way a check reads the classes above a class.
//!
//! A class's header names only its direct parents, so an answer about every
//! class above it, such as whether it implements `Throwable`, depends on the
//! headers of classes the file never names. Each walk here records the header
//! of every class it visits ([`SignatureTable::record_class`]), so a file's
//! stored output is checked again when a class on the walked path changes its
//! parents (`rule:ide/one-change-graph-answers-every-caller`). A walk that
//! stops at its answer records the path it took, which is all the answer read.
//! `nvs_hir`'s walk reads the graph's own map and records nothing by itself,
//! so the visit here is the one place a walk records. A direct read of the
//! graph, such as `graph.get`, records the class it reads by itself.
//!
//! No other module calls `nvs_hir`'s `implements_interface`,
//! `implements_interface_named` or `find_in_ancestors`, except the few lines
//! the test `upward_reads_go_through_the_recording_walks` in `crate::below`
//! keeps, each with its reason. That test fails on a new one.
//!
//! # What it costs
//!
//! One recorded name per class visited, and nothing where the check does not
//! record.

use nvs_hir::{ClassGraph, QName};

use crate::signatures::SignatureTable;

/// Whether `qname` is `target` or has it among its ancestors
/// ([`nvs_hir::hierarchy::implements_interface`]), recorded as a read of the
/// header of each class the walk visits.
pub(crate) fn implements_interface(
    qname: &QName,
    target: &QName,
    signatures: &SignatureTable,
    graph: &ClassGraph,
) -> bool {
    implements_interface_named(qname, target.as_str(), signatures, graph)
}

/// [`implements_interface`] for a target written as text.
pub(crate) fn implements_interface_named(
    qname: &QName,
    target: &str,
    signatures: &SignatureTable,
    graph: &ClassGraph,
) -> bool {
    if qname.as_str() == target {
        return true;
    }
    find_in_ancestors(qname, signatures, graph, |class| {
        (class.as_str() == target).then_some(())
    })
    .is_some()
}

/// The first answer `visit` gives for `start` or one of its ancestors
/// ([`nvs_hir::find_in_ancestors`]), recorded as a read of the header of each
/// class the walk visits.
pub(crate) fn find_in_ancestors<'a, T>(
    start: &'a QName,
    signatures: &SignatureTable,
    graph: &'a ClassGraph,
    mut visit: impl FnMut(&'a QName) -> Option<T>,
) -> Option<T> {
    nvs_hir::find_in_ancestors(start, graph, |class| {
        signatures.record_class(class);
        visit(class)
    })
}
