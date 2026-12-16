//! The one way a check reads the classes below a class.
//!
//! A class's own rows never say which classes extend or implement it, so a
//! file whose check reads the classes below a class depends on declarations it
//! never names. Each walk here records that read ([`nvs_hir::Uses::below`],
//! [`nvs_hir::Uses::every_class`]), so a file's stored output is checked
//! again in a graph where that set of classes moved
//! (`rule:ide/one-change-graph-answers-every-caller`). The marks the whole
//! program writes are read through `SignatureTable::marks_read`, which
//! records the same read and which classes below declare the member asked
//! about ([`nvs_hir::Uses::below_member`]).
//!
//! No other module calls `nvs_hir::implementors`, `nvs_hir::descendants` or
//! `nvs_hir::concrete_classes`, and none reads a table's marks directly. The
//! test `downward_reads_go_through_the_recording_walks` below fails on a new
//! one.
//!
//! # What it costs
//!
//! One recorded name per walk, and nothing where the check does not record.

use nvs_hir::{ClassGraph, QName};

use crate::signatures::SignatureTable;

/// Every non-abstract class at or below `target` ([`nvs_hir::implementors`]),
/// recorded as a read of the classes below `target`.
pub(crate) fn implementors(
    target: &QName,
    signatures: &SignatureTable,
    graph: &ClassGraph,
) -> Vec<QName> {
    signatures.record_below(target);
    nvs_hir::implementors(target, graph)
}

/// Every declaration below `target` ([`nvs_hir::hierarchy::descendants`]), recorded as a
/// read of the classes below `target`.
pub(crate) fn descendants(
    target: &QName,
    signatures: &SignatureTable,
    graph: &ClassGraph,
) -> Vec<QName> {
    signatures.record_below(target);
    nvs_hir::hierarchy::descendants(target, graph)
}

/// Every non-abstract class the program declares
/// ([`nvs_hir::concrete_classes`]), recorded as a read of every class.
pub(crate) fn concrete_classes(signatures: &SignatureTable, graph: &ClassGraph) -> Vec<QName> {
    signatures.record_every_class();
    nvs_hir::concrete_classes(graph)
}

/// [`nvs_hir::implementors`] for a table of the whole program, which is built
/// again at the end of every check and kept in no file's output. It records
/// nothing, because no file's stored output holds its answer.
pub(crate) fn implementors_for_program(target: &QName, graph: &ClassGraph) -> Vec<QName> {
    nvs_hir::implementors(target, graph)
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    /// The walks this module wraps.
    const WALKS: [&str; 3] = ["implementors", "descendants", "concrete_classes"];

    /// The lines of `signatures.rs` that may touch `.marks`: the one reader,
    /// the one writer of an entry, and the fold that copies a part's marks.
    const MARKS_ALLOWED: [&str; 4] = [
        "self.marks.get(owner)",
        "self.marks.entry(qname)",
        "in &part.marks",
        "self.marks.insert(",
    ];

    /// Every `.rs` file under `dir`.
    fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("the source folder is readable") {
            let path = entry.expect("a source entry is readable").path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                out.push(path);
            }
        }
    }

    /// Whether `code` calls `walk` other than through this module: a call
    /// whose name is not part of a longer name, not `below::walk` and not the
    /// function's own `fn walk`.
    fn calls_walk(code: &str, walk: &str) -> bool {
        let call = format!("{walk}(");
        code.match_indices(&call).any(|(at, _)| {
            let before = &code[..at];
            let joined = before
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_');
            !joined && !before.ends_with("below::") && !before.ends_with("fn ")
        })
    }

    /// Whether `code`, a line of a `use` of `nvs_hir`, names `walk`.
    fn imports_walk(code: &str, walk: &str) -> bool {
        code.split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .any(|word| word == walk)
    }

    /// A check that reads the classes below a class without recording it
    /// keeps a stale answer in a stored output. So every such read goes
    /// through this module or `SignatureTable::marks_read`.
    #[test]
    fn downward_reads_go_through_the_recording_walks() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        sources(&root, &mut files);
        let mut found = Vec::new();
        for path in files {
            let name = path
                .strip_prefix(&root)
                .expect("under src")
                .to_string_lossy()
                .replace('\\', "/");
            if name == "below.rs" {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("a source file is readable");
            let mut in_hir_use = false;
            for (line, row) in text.lines().enumerate() {
                let code = row.split("//").next().unwrap_or_default();
                let place = format!("{name}:{}", line + 1);
                if code.trim_start().starts_with("use nvs_hir") {
                    in_hir_use = true;
                }
                for walk in WALKS {
                    if calls_walk(code, walk) {
                        found.push(format!("{place}: calls `{walk}`"));
                    }
                    if in_hir_use && imports_walk(code, walk) {
                        found.push(format!("{place}: imports `{walk}`"));
                    }
                }
                if in_hir_use && code.contains(';') {
                    in_hir_use = false;
                }
                let reads_marks = code.match_indices(".marks").any(|(at, field)| {
                    !code[at + field.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_')
                });
                let allowed = name == "signatures.rs"
                    && MARKS_ALLOWED.iter().any(|allowed| code.contains(allowed));
                if reads_marks && !allowed {
                    found.push(format!("{place}: reads `.marks`"));
                }
            }
        }
        assert!(
            found.is_empty(),
            "read the classes below a class through `crate::below`, and marks through \
             `SignatureTable::marks_read`:\n{}",
            found.join("\n")
        );
    }

    #[test]
    fn a_walk_called_directly_is_found_and_a_wrapped_one_is_not() {
        assert!(calls_walk(
            "for c in nvs_hir::implementors(base, g) {",
            "implementors"
        ));
        assert!(calls_walk("let d = descendants(q, g);", "descendants"));
        assert!(!calls_walk(
            "crate::below::implementors(q, s, g)",
            "implementors"
        ));
        assert!(!calls_walk(
            "core_interface_implementors(q)",
            "implementors"
        ));
        assert!(!calls_walk("pub(crate) fn implementors(", "implementors"));
    }
}
