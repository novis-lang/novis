//! Which source files and lines a release build compiles, for a test that scans this crate's text.
//!
//! The scans of `tests/capability.rs` and `tests/allocation_policy.rs` leave out the tests with it.

use std::path::{Path, PathBuf};

/// Every `.rs` file under `dir`, at any depth.
pub(crate) fn sources(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).expect("this crate's own source directory") {
        let path = entry.expect("a readable directory entry").path();
        if path.is_dir() {
            found.extend(sources(&path));
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            found.push(path);
        }
    }
    found
}

/// `line` without the visibility in front of it: `pub`, or `pub(` with whatever scope it names, so a
/// `pub(super) mod tests;` is read as a test module just as a `pub(crate)` one is.
pub(crate) fn without_visibility(line: &str) -> &str {
    if let Some(scoped) = line.strip_prefix("pub(") {
        return scoped.split_once(") ").map_or(line, |(_, rest)| rest);
    }
    line.strip_prefix("pub ").unwrap_or(line)
}

/// The files among `files` that hold a test module declared as `#[cfg(test)]` and then
/// `mod name;`, which only a test build compiles. `a.rs` declares `a/name.rs`, and `lib.rs` or
/// `mod.rs` declares `name.rs` beside it, or `name/mod.rs` in either case. A file such a module
/// declares in turn is still scanned.
///
/// A test module written inline, `#[cfg(test)]` and then `mod tests {`, may declare files of its
/// own with `mod child;`. Each is in `tests/` under the same base, and only a test build compiles
/// it, so it is named too. The scan stops at that module, so every `mod child;` after its first
/// line is inside it.
pub(crate) fn test_module_files(files: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(file).expect("a source file this crate compiled");
        let lines: Vec<&str> = text.lines().collect();
        let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let dir = file.parent().expect("a source file has a directory");
        let base = if stem == "lib" || stem == "mod" {
            dir.to_path_buf()
        } else {
            dir.join(stem)
        };
        let declared = |line: &str| -> Option<String> {
            let line = without_visibility(line.trim());
            line.strip_prefix("mod ")
                .and_then(|n| n.strip_suffix(';'))
                .map(str::to_owned)
        };
        for at in 0..lines.len().saturating_sub(1) {
            if lines[at].trim_start() != "#[cfg(test)]" {
                continue;
            }
            if let Some(name) = declared(lines[at + 1]) {
                found.push(base.join(format!("{name}.rs")));
                found.push(base.join(&name).join("mod.rs"));
                continue;
            }
            let opening = without_visibility(lines[at + 1].trim());
            let Some(inline) = opening
                .strip_prefix("mod ")
                .and_then(|n| n.strip_suffix(" {"))
            else {
                continue;
            };
            for line in &lines[at + 2..] {
                if let Some(child) = declared(line) {
                    found.push(base.join(inline).join(format!("{child}.rs")));
                    found.push(base.join(inline).join(&child).join("mod.rs"));
                }
            }
        }
    }
    found
}

/// The lines of `text` a release build compiles: everything above its inline `#[cfg(test)]`
/// module, with each line's number. A `#[cfg(test)] mod name;` declaration ends nothing, because
/// its module is a file of its own. A comment line is left out, because it names a door without calling one.
pub(crate) fn shipped_lines(text: &str) -> Vec<(usize, &str)> {
    let lines: Vec<&str> = text.lines().collect();
    let end = (0..lines.len())
        .find(|&at| {
            lines[at].trim_start() == "#[cfg(test)]"
                && lines.get(at + 1).is_some_and(|next| {
                    let next = next.trim_start();
                    let next = without_visibility(next);
                    next.starts_with("mod ") && !next.trim_end().ends_with(';')
                })
        })
        .unwrap_or(lines.len());
    lines[..end]
        .iter()
        .enumerate()
        .filter(|(_, line)| !line.trim_start().starts_with("//"))
        .map(|(at, line)| (at + 1, *line))
        .collect()
}
