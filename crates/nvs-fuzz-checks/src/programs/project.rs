//! A generated program as a project of two to five files, and an edit of it.
//!
//! [`Project::fixed`] draws one program (`super::Program`) and splits its
//! declarations over the files. `CBase` is in the first library file and `CMid`,
//! the class below it, is in another file, so a compiled file depends on classes
//! it does not have.
//!
//! **Two entries.** `main.nvs` and `other.nvs` require the same library files,
//! and each has its own functions and script. `other.nvs` also has `CKin`, a
//! class below `CMid`, and sets `CLib::$kin` to an object of it. So a shared
//! file is the same in both programs, while a method in it has an override in
//! only one of them.
//!
//! **The edit** is one of [`Edit`]. A changed function is drawn again from other
//! bytes, and every other text stays the same.
//!
//! **Each entry starts with a tour** ([`tour`]): it calls the function the edit
//! changes, and the methods `CKin` has an override of. A drawn script calls few
//! functions, so without the tour most edits would change no output, and a stale
//! file in the cache would not be noticed.
//!
//! The names of the files, their order and their content depend on the input
//! alone.

use std::fmt::Write as _;

use nvs_diagnostics::{Diagnostics, SourceMap};
use nvs_syntax::ast::StmtKind;

use super::{Draw, Function, Mode, Parts, Program, Redrawn, input};

/// The bytes that choose the edit and the files.
const LAYOUT: usize = 64;

/// The bytes that draw `CKin`, and those that draw a changed function.
const PART: usize = 256;

/// The first statement of an entry that has `CKin`.
const SET_KIN: &str = "CLib::$kin = CKin::cKin();\n";

/// What the edit of a [`Project`] changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Edit {
    /// One function has another body.
    Body,
    /// One function has one more parameter, with a default, and another body.
    /// No file that only calls it changes.
    Signature,
    /// A new file has a class below `CMid`, and `main.nvs` requires it.
    ClassAdded,
    /// The file with that class is gone, and `main.nvs` no longer requires it.
    FileRemoved,
}

/// A generated program of several files.
#[derive(Clone, Debug)]
pub struct Project {
    /// Each file of the program `main.nvs`: its name and its text. `main.nvs` is
    /// the first.
    pub files: Vec<(String, String)>,
    /// What the edit changes.
    pub edit: Edit,
    /// The files after the edit, in the same form.
    pub edited: Vec<(String, String)>,
    /// The files of the program `other.nvs`, which is the first. Every library
    /// file has the same text as in `files`.
    pub other: Vec<(String, String)>,
}

impl Project {
    /// The project of the fixed seed `seed`.
    #[must_use]
    pub fn fixed(seed: u64) -> Self {
        project(&input(seed, LAYOUT + 2 * PART + 2048))
    }
}

/// The project `data` draws.
fn project(data: &[u8]) -> Project {
    let (layout, rest) = data.split_at(data.len().min(LAYOUT));
    let (kin, rest) = rest.split_at(rest.len().min(PART));
    let (redrawn, rest) = rest.split_at(rest.len().min(PART));
    let (first, second) = rest.split_at(rest.len() / 2);
    let mut layout = Draw::new(layout);

    let mut program = Program::new(first);
    program.kin = Some(kin);
    let parts = program.parts();
    let written: Vec<_> = program
        .written
        .iter()
        .filter_map(|function| Some((function, callee(function, &parts)?)))
        .collect();
    let mut edit = [
        Edit::Body,
        Edit::Signature,
        Edit::ClassAdded,
        Edit::FileRemoved,
    ][layout.pick(4)];
    // A parameter with a default cannot follow a variadic one.
    let longer: Vec<_> = written
        .iter()
        .filter(|(function, _)| function.params.iter().all(|of| of.mode != Mode::Variadic))
        .collect();
    if edit == Edit::Signature && longer.is_empty() {
        edit = Edit::Body;
    }
    let (target, callee) = if edit == Edit::Signature {
        longer[layout.pick(longer.len())].clone()
    } else {
        written[layout.pick(written.len())].clone()
    };
    // The other program has no `Fns` of this one.
    let common = tour(written.iter().filter(|(_, callee)| callee.starts_with(KIN)));
    let start = if callee.starts_with(KIN) {
        common.clone()
    } else {
        format!("{common}{}", tour([&(target, callee)]))
    };
    let target = target.name.clone();
    let (other_functions, other_script) =
        program.aside(second, |program| (program.fns(), program.script()));

    let split = Split::draw(&mut layout, &parts.declared);
    let before = split.files(&parts.declared);
    let added = program.kin_text.as_str();
    let main = |library: &Library, functions: &str, kin: Option<&str>| {
        let script = format!("{start}{}", parts.script);
        library.program("main.nvs", split.apart, functions, &script, kin)
    };
    let (files, edited) = match edit {
        Edit::Body | Edit::Signature => {
            let mut again = Program::new(first);
            again.kin = Some(kin);
            again.redrawn = Some(Redrawn {
                name: target,
                longer: edit == Edit::Signature,
                data: redrawn,
            });
            let changed = again.parts();
            assert_eq!(
                changed.script, parts.script,
                "an edit of one function changes no other text"
            );
            (
                main(&before, &parts.functions, None),
                main(&split.files(&changed.declared), &changed.functions, None),
            )
        }
        Edit::ClassAdded => (
            main(&before, &parts.functions, None),
            main(&before, &parts.functions, Some(added)),
        ),
        Edit::FileRemoved => (
            main(&before, &parts.functions, Some(added)),
            main(&before, &parts.functions, None),
        ),
    };
    let other = before.program(
        "other.nvs",
        false,
        &other_functions,
        &format!("{common}{other_script}"),
        Some(added),
    );
    Project {
        files,
        edit,
        edited,
        other,
    }
}

/// An object whose class is `CKin` in an entry that has it, and `CMid` elsewhere.
const KIN: &str = "CLib::base(CMid::cOf())->";

/// What a call of `function` has before its name, or `None` for a method of an
/// object the tour does not make.
fn callee(function: &Function, parts: &Parts) -> Option<String> {
    let header = format!("function {}(", function.name);
    if parts.functions.contains(&header) {
        return Some("Fns::".to_owned());
    }
    let (_, text) = statements(&parts.declared)
        .into_iter()
        .rfind(|(_, text)| text.contains(&header))?;
    let mut words = text.split_whitespace();
    words.find(|word| ["class", "enum"].contains(word))?;
    // A backed enum has its `:` right after the name.
    let owner = words.next()?.split(':').next()?;
    if owner == "EHome" {
        // The method is one of the enum declared inside it.
        return None;
    }
    if text.contains(&format!("static {header}")) {
        return Some(format!("{owner}::"));
    }
    match owner {
        "CBase" | "CMid" | "CLow" => Some(KIN.to_owned()),
        "CHook" => Some("CHook::cOf()->".to_owned()),
        _ => None,
    }
}

/// Statements that call each function with constants, and print each result and
/// each error. The first line prints what the methods of `CBase` and `CShape`
/// read from the class of their object.
fn tour<'a>(calls: impl IntoIterator<Item = &'a (&'a Function, String)>) -> String {
    let mut text = String::from("echo (CLib::base(CMid::cOf()) as string), \"\\n\";\n");
    for (function, callee) in calls {
        let mut before = String::new();
        let mut args = Vec::new();
        if function.recursive {
            args.push("2".to_owned());
        }
        for param in &function.params {
            match param.mode {
                Mode::Plain => args.push(param.ty.constant().to_owned()),
                Mode::Inout => {
                    let (ty, name) = (param.ty, &param.name);
                    let _ = writeln!(before, "{} $t{name} = {};", ty.name(), ty.constant());
                    args.push(format!("inout $t{name}"));
                }
                Mode::Default | Mode::Variadic => {}
            }
        }
        let call = format!("{callee}{}({})", function.name, args.join(", "));
        let shown = function.returns.shown(&call);
        let _ = writeln!(
            text,
            "try {{\n{before}echo {shown}, \"\\n\";\n}} catch (Throwable $e) {{ echo $e->message, \"\\n\"; }}"
        );
    }
    text
}

/// Which file has each declaration.
struct Split {
    /// For each declaration in order, the number of its file. 0 is the entry.
    places: Vec<usize>,
    /// For each library file but the last, whether it requires the next one, and
    /// the entry does not.
    chained: Vec<bool>,
    /// Whether the class `Fns` of `main.nvs` has a file of its own.
    apart: bool,
}

/// The library files of a project, and what each entry repeats.
struct Library {
    /// The `use` lines, which every file has.
    uses: String,
    /// The `autoload` lines and the declarations the entry has.
    entry: String,
    /// Each library file: its name and its text.
    files: Vec<(String, String)>,
    /// The files the entry requires.
    required: Vec<String>,
}

/// The top-level statements of `declared`, each with the text before it.
fn statements(declared: &str) -> Vec<(StmtKind, String)> {
    let mut map = SourceMap::new();
    let id = map.add("declared.nvs", declared.to_owned());
    let mut diags = Diagnostics::new();
    let parsed = nvs_syntax::parse_file(map.file(id), &mut diags);
    assert!(!diags.has_errors(), "a declaration does not parse");
    let mut from = "<?nvs".len();
    parsed
        .into_iter()
        .map(|stmt| {
            let to = stmt.span.end as usize;
            let text = declared[from..to].trim().to_owned();
            from = to;
            (stmt.kind, text)
        })
        .collect()
}

/// Whether a statement declares a name, and so can be in any file.
const fn declares(kind: &StmtKind) -> bool {
    matches!(
        kind,
        StmtKind::ClassDecl(_)
            | StmtKind::InterfaceDecl(_)
            | StmtKind::EnumDecl(_)
            | StmtKind::ExtendDecl(_)
            | StmtKind::TypeAliasDecl(_)
            | StmtKind::AttributeDecl(_)
    )
}

impl Split {
    /// Draws a place for each declaration of `declared`.
    fn draw(layout: &mut Draw<'_>, declared: &str) -> Self {
        let apart = layout.pick(2) == 1;
        // With the entry, `Fns` and `CKin`, a project has at most five files.
        let count = 1 + layout.pick(2);
        let places = statements(declared)
            .iter()
            .filter(|(kind, _)| declares(kind))
            .map(|(_, text)| {
                let place = layout.pick(count + 1);
                if text.contains("abstract class CBase ") {
                    1
                } else if text.contains("class CMid ") && place == 1 {
                    if count == 2 { 2 } else { 0 }
                } else {
                    place
                }
            })
            .collect();
        let chained = (1..count).map(|_| layout.pick(2) == 1).collect();
        Self {
            places,
            chained,
            apart,
        }
    }

    /// The files `declared` gives. An edit keeps the number and the order of the
    /// declarations, so each stays in its file.
    fn files(&self, declared: &str) -> Library {
        let mut uses = String::new();
        let mut texts = vec![String::new(); self.chained.len() + 2];
        let mut places = self.places.iter();
        for (kind, text) in statements(declared) {
            if matches!(kind, StmtKind::UseDecl(_)) {
                let _ = writeln!(uses, "{text}");
                continue;
            }
            let place = if declares(&kind) {
                *places.next().expect("the split has every declaration")
            } else {
                0
            };
            let _ = writeln!(texts[place], "{text}\n");
        }
        let entry = texts.remove(0);
        let name = |at: usize| format!("lib{at}.nvs");
        let mut required = vec![name(0)];
        let mut files = Vec::new();
        for (at, text) in texts.into_iter().enumerate() {
            let next = match self.chained.get(at) {
                Some(true) => requires(&[name(at + 1)]),
                Some(false) => {
                    required.push(name(at + 1));
                    String::new()
                }
                None => String::new(),
            };
            files.push((name(at), format!("<?nvs\n{uses}{next}\n{text}")));
        }
        Library {
            uses,
            entry,
            files,
            required,
        }
    }
}

/// One `require` line for each of `files`.
fn requires(files: &[String]) -> String {
    files.iter().fold(String::new(), |mut lines, file| {
        let _ = writeln!(lines, "require './{file}';");
        lines
    })
}

impl Library {
    /// The files of the program whose entry is `name`, the entry first.
    ///
    /// `functions` is in a file of its own where `apart`, and so is `kin`, the
    /// class `CKin`, where the program has it.
    fn program(
        &self,
        name: &str,
        apart: bool,
        functions: &str,
        script: &str,
        kin: Option<&str>,
    ) -> Vec<(String, String)> {
        let mut required = self.required.clone();
        let mut own = Vec::new();
        for (file, text) in [("fns.nvs", apart.then_some(functions)), ("kin.nvs", kin)] {
            if let Some(text) = text {
                required.push(file.to_owned());
                own.push((file.to_owned(), format!("<?nvs\n{}\n{text}", self.uses)));
            }
        }
        let functions = if apart { "" } else { functions };
        let set = if kin.is_some() { SET_KIN } else { "" };
        let entry = format!(
            "<?nvs\n{}{}\n{}{functions}\n{set}{script}",
            self.uses,
            requires(&required),
            self.entry,
        );
        let mut files = vec![(name.to_owned(), entry)];
        files.extend(self.files.iter().cloned());
        files.extend(own);
        files
    }
}

#[cfg(test)]
mod tests {
    use super::{Edit, Project};

    /// How many seeds `nvs-cli`'s `generated_projects` test runs.
    const RUN: u64 = 12;

    /// The seeds that are run draw every edit, and each edit changes the files it
    /// says and no other.
    #[test]
    #[cfg_attr(miri, ignore = "parses many whole programs, which Miri takes long for")]
    fn a_generated_project_has_two_to_five_files_and_one_edit() {
        let mut edits = std::collections::BTreeSet::new();
        for seed in 0..64 {
            let project = Project::fixed(seed);
            if seed < RUN {
                edits.insert(project.edit);
            }
            for files in [&project.files, &project.edited, &project.other] {
                assert!((2..=5).contains(&files.len()), "seed {seed}");
            }
            let changed: Vec<_> = project
                .files
                .iter()
                .filter(|file| !project.edited.contains(file))
                .map(|(name, _)| name.as_str())
                .collect();
            match project.edit {
                Edit::Body => assert_eq!(changed.len(), 1, "seed {seed}: {changed:?}"),
                // An interface and the class below it repeat the signature.
                Edit::Signature => assert!(!changed.is_empty(), "seed {seed}"),
                Edit::ClassAdded => assert_eq!(changed, ["main.nvs"], "seed {seed}"),
                Edit::FileRemoved => {
                    assert_eq!(changed, ["main.nvs", "kin.nvs"], "seed {seed}");
                }
            }
            let shared = project
                .other
                .iter()
                .filter(|file| project.files.contains(file))
                .count();
            assert!(shared > 0, "seed {seed} shares no file");
        }
        assert_eq!(edits.len(), 4, "{edits:?}");
    }
}
