//! The program a `programs` input draws, and the check of one program's text.
//!
//! ```text
//! cargo run --example generated -- <input>               # prints the program
//! cargo run --example generated -- --check <file.nvs>    # runs the check over a text
//! ```
//!
//! A search saves the bytes of a failing input. The first form gives the program
//! they draw, and the second says whether a shorter text still fails, with the
//! panic of `nvs_fuzz_checks::agrees`.
#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "a command-line tool, whose output is its result"
)]

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [flag, path] if flag == "--check" => {
            nvs_fuzz_checks::agrees(&std::fs::read_to_string(path).expect("a readable program"));
            println!("one result");
        }
        [path] => print!(
            "{}",
            nvs_fuzz_checks::program(&std::fs::read(path).expect("a readable input"))
        ),
        _ => {
            eprintln!("usage: generated <input> | generated --check <file.nvs>");
            std::process::exit(2);
        }
    }
}
