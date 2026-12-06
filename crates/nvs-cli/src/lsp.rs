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
/// The server starts a second `nvs` process that does the checking. If
/// the checking process crashes, the server starts a new one with your
/// open files, and the editor keeps working. After 10 minutes without
/// work, the server also replaces the checking process. The old process
/// ends, so the system gets all of its memory back.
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
    /// Runs the analysis itself on standard input and output. `nvs lsp`
    /// starts its own analysis process with this flag.
    #[arg(long, hide = true)]
    analysis: bool,
    /// Which analysis process this is, counted from 1 by the `nvs lsp` that
    /// started it. Only that `nvs lsp` passes it.
    #[arg(long, hide = true, requires = "analysis")]
    generation: Option<u64>,
}

impl Args {
    /// Runs `nvs lsp` with the arguments clap parsed.
    pub(crate) fn run(self) -> ExitCode {
        // `stdio` names the transport the client chose and there is no other
        // one to choose, so it selects nothing here.
        let _ = self.stdio;
        // Without `--analysis` this process is the front, which owns the
        // editor's stdio and runs the analysis in a child of this binary
        // (`rule:ide/the-analysis-runs-in-a-child-the-front-replaces`).
        let served = if self.analysis {
            // The data folder's store keeps each file's record, which the
            // server reads back after its long idle freed the analysis state,
            // and which a replacement child reads back at its start.
            let store = crate::cache::from_config(&nvs_config::Config::default())
                .map(|cache| std::sync::Arc::new(cache) as std::sync::Arc<dyn nvs_lsp::Store>);
            nvs_lsp::run_with(store, self.generation)
        } else {
            nvs_lsp::front::run()
        };
        match served {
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
