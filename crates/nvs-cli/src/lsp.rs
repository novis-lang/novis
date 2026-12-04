//! `nvs lsp` — the language server, on standard input and output.
//!
//! The server itself is `nvs_lsp`'s. This module owns only the command's
//! arguments and where a failure is reported.

use std::process::ExitCode;

/// Speak the Language Server Protocol on standard input and output.
///
/// Your editor starts this command. It reads LSP 3.17 messages on standard
/// input and writes the results on standard output. In a terminal it
/// prints nothing and looks like it has stopped. Every editor extension
/// for Novis uses this server.
///
/// The server watches the `.nvs` files of the project. When a file
/// changes, it checks that file and the files that use a changed
/// declaration.
///
/// When you stop working, the server gives memory back. After 30 seconds
/// with no edit, it frees the check results that no open document uses.
/// After 10 minutes, it saves every check result on disk and frees it.
///
/// The command has no settings of its own. The editor sends its settings
/// in `initialize` and in `workspace/didChangeConfiguration`.
///
/// Many editors add `--stdio` to say how they talk to the server. The
/// server accepts it and does nothing with it, because standard input and
/// output is the only way it talks.
// `rule:ide/one-server-two-thin-clients`.
#[derive(clap::Args)]
pub(crate) struct Args {
    /// The server accepts this flag and ignores it.
    #[arg(long)]
    stdio: bool,
}

impl Args {
    /// Runs `nvs lsp` with the arguments clap parsed.
    pub(crate) fn run(self) -> ExitCode {
        // `stdio` names the transport the client chose and there is no other
        // one to choose, so it selects nothing here.
        let _ = self.stdio;
        // The data folder's store keeps each file's record, which the server
        // reads back after its long idle freed the analysis state.
        let store = crate::cache::from_config(&nvs_config::Config::default())
            .map(|cache| std::sync::Arc::new(cache) as std::sync::Arc<dyn nvs_lsp::Store>);
        match nvs_lsp::run_with(store) {
            Ok(()) => ExitCode::SUCCESS,
            // stderr, and never stdout: the writer thread owns stdout and a
            // line printed there would be read as a protocol frame
            // (`rule:ide/stdout-belongs-to-the-protocol`). By the time this is
            // reached the client is usually gone, so this is for the editor's
            // server log rather than for anyone watching.
            Err(err) => {
                eprintln!("error: {err}");
                ExitCode::FAILURE
            }
        }
    }
}
