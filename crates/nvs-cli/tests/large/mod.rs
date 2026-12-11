//! The large program every count test measures with: `tests/fixtures/large/`'s template, copied K
//! times under the namespaces `Shop1` to `ShopK`, beside an entry script that reaches every class
//! and runs none of them. Each class of copy `k` names its counterpart in copy `k + 1` through the
//! template's `Onward`, and copy K names copy 1, so a file of any copy reaches the whole program.
//! The template folder is the one home of the program; this module only copies it
//! (`tests/fixtures/large/README.md`).

#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

/// The copies a test takes: enough that a count which grows with the program shows it, and few
/// enough that a debug build checks the program in seconds.
pub(crate) const COPIES: usize = 20;

/// The template's folder.
fn template() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/large/Shop")
}

/// Every template file, as its file name and its text, in name order.
pub(crate) fn files() -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = fs::read_dir(template())
        .expect("the large template's folder is read")
        .map(|entry| {
            let path = entry.expect("the template's entry is read").path();
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .expect("a template file has a UTF-8 name")
                .to_owned();
            let text = fs::read_to_string(&path).expect("a template file is UTF-8");
            (name, text)
        })
        .collect();
    files.sort();
    files
}

/// The text of template file `name` as copy `k` of a [`COPIES`]-copy program has it.
pub(crate) fn copied(name: &str, k: usize) -> String {
    let text = fs::read_to_string(template().join(name)).expect("the template file is read");
    copy(&text, k, COPIES)
}

/// `text` as copy `k` of a program of `copies` copies has it: every `Shop` is `Shop{k}`, and every
/// `Onward` is the next copy's name, `Shop1` for the last copy.
fn copy(text: &str, k: usize, copies: usize) -> String {
    text.replace("Shop", &format!("Shop{k}"))
        .replace("Onward", &format!("Shop{}", k % copies + 1))
}

/// The entry script of a program of `copies` copies: an autoload root per copy, and one method
/// nothing calls that names each copy's `Hub`, so the check reaches every class and the run
/// prints `ready` alone.
pub(crate) fn entry(copies: usize) -> String {
    let mut text = String::from("<?nvs\n");
    for k in 1..=copies {
        text.push_str(&format!(
            "autoload('./Shop{k}', {{ prefix: 'Shop{k}', code: true, routes: true, commands: true }});\n"
        ));
    }
    text.push_str(
        "\nclass Reach\n{\n    public static function all(): int\n    {\n        int $sum = 0;\n",
    );
    for k in 1..=copies {
        text.push_str(&format!("        $sum = $sum + Shop{k}\\Hub::reach();\n"));
    }
    text.push_str("        return $sum;\n    }\n}\n\necho \"ready\\n\";\n");
    text
}

/// Writes a program of `copies` copies into `dir`, with its entry script as `app.nvs`, and returns
/// the number of source files it has.
pub(crate) fn write(dir: &Path, copies: usize) -> usize {
    let files = files();
    for k in 1..=copies {
        let folder = dir.join(format!("Shop{k}"));
        fs::create_dir_all(&folder).expect("the copy's folder is made");
        for (name, text) in &files {
            fs::write(folder.join(name), copy(text, k, copies))
                .expect("the copy's file is written");
        }
    }
    fs::write(dir.join("app.nvs"), entry(copies)).expect("the entry script is written");
    files.len() * copies + 1
}
