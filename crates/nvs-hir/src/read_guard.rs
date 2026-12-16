//! The detector behind the tests that every read of a table a file's check
//! reads records it (`nvs_hir::uses`). `nvs_hir`'s test covers its own
//! tables, and `nvs_types` includes this file by its path for a test over
//! that crate's tables. It reads each table's source text, so a new accessor
//! that records nothing fails the test before any check keeps a stale answer.

use std::path::Path;

/// One table the test covers: the file under `src/` that declares it, its
/// name, the lines that open each `impl` block of it, and whether a method of
/// any visibility is a read. A method a sibling module may call is a read as
/// much as a public one.
pub(crate) struct Guarded {
    pub file: &'static str,
    pub table: &'static str,
    pub heads: &'static [&'static str],
    pub every_method: bool,
}

/// Each method of the `impl` blocks of `text` that open with one of `heads`:
/// its name, whether it is public, and whether its body records a read. A
/// body records when it calls `record_read`, makes one of the calls
/// `through` names, or calls a method of the same table that records.
pub(crate) fn reads(text: &str, heads: &[&str], through: &[&str]) -> Vec<(String, bool, bool)> {
    let mut fns: Vec<(String, bool, String)> = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        if !inside {
            inside = heads.contains(&line);
            continue;
        }
        if line == "}" {
            inside = false;
            continue;
        }
        let head = ["    pub fn ", "    pub(crate) fn "]
            .iter()
            .find_map(|prefix| line.strip_prefix(prefix))
            .map(|rest| (rest, true))
            .or_else(|| line.strip_prefix("    fn ").map(|rest| (rest, false)));
        if let Some((rest, public)) = head {
            let name: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            fns.push((name, public, String::new()));
        } else if let Some((_, _, body)) = fns.last_mut() {
            body.push_str(line.split("//").next().unwrap_or_default());
            body.push('\n');
        }
    }
    let mut records: Vec<bool> = fns
        .iter()
        .map(|(_, _, body)| {
            body.contains("record_read(") || through.iter().any(|call| body.contains(call))
        })
        .collect();
    loop {
        let mut grew = false;
        for (at, (_, _, body)) in fns.iter().enumerate() {
            if records[at] {
                continue;
            }
            let calls = fns.iter().zip(&records).any(|((name, _, _), on)| {
                *on && (body.contains(&format!("self.{name}("))
                    || body.contains(&format!("Self::{name}(")))
            });
            if calls {
                records[at] = true;
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    fns.into_iter()
        .zip(records)
        .map(|((name, public, _), on)| (name, public, on))
        .collect()
}

/// What is wrong with the tables `guarded` under `root`: each read that
/// records nothing and is not on `unrecorded` with its reason, each listed
/// method that records after all, and each listed method that is gone.
pub(crate) fn failures(
    root: &Path,
    guarded: &[Guarded],
    through: &[&str],
    unrecorded: &[(&str, &str, &str)],
) -> Vec<String> {
    let mut found = Vec::new();
    let mut allowed = Vec::new();
    for table in guarded {
        let text =
            std::fs::read_to_string(root.join(table.file)).expect("a source file is readable");
        let read = reads(&text, table.heads, through);
        assert!(
            !read.is_empty(),
            "`impl {}` is in {}",
            table.table,
            table.file
        );
        for (name, public, records) in read {
            let listed = unrecorded
                .iter()
                .any(|(owner, kept, _)| *owner == table.table && *kept == name);
            if listed {
                allowed.push((table.table, name.clone()));
            }
            if (public || table.every_method) && !records && !listed {
                found.push(format!(
                    "{}: `{}::{name}` records no read",
                    table.file, table.table
                ));
            }
            if listed && records {
                found.push(format!(
                    "{}: `{}::{name}` records, so it leaves `UNRECORDED`",
                    table.file, table.table
                ));
            }
        }
    }
    for (table, name, _) in unrecorded {
        if !allowed
            .iter()
            .any(|(owner, kept)| owner == table && kept == name)
        {
            found.push(format!("`{table}::{name}` is on `UNRECORDED` and is gone"));
        }
    }
    found
}
