//! `nvs debug open`: the default browser opens the debug viewer of the working directory's service,
//! and the browser is signed in with no token copied
//! (`rule:testing/the-viewer-shows-the-stream-and-hands-off-every-artifact`).
//!
//! **Which service.** The rows are [`super::list::listed`]'s, and only a checked row is opened, so
//! a project's `nvs.toml` cannot make the command start a browser on an address nobody tested. An
//! unchecked `[debug] url` row is named in the error instead. A row whose project folder is the working directory or contains it, or that
//! the working directory's `[debug] url` names, serves it, and the deepest project wins. With no
//! such row and exactly one service listed, that one opens. Otherwise the command lists them and
//! says to run it in a project's folder.
//!
//! **The browser** gets a link that signs it in. The service sets its cookie on that first visit
//! and redirects to the address alone, so the link stays out of the browser's history bar. No
//! shell reads the URL, and no other account of the computer reads the token ([`Way`]):
//!
//! - **Windows:** `ShellExecuteExW` with the verb `open` and the link with the token. Another
//!   account cannot read a process's arguments there.
//! - **macOS:** `/usr/bin/osascript` reads `open location` with that link from its standard input.
//!   `ps` shows every process's arguments there, and the system gives the browser its link in a
//!   message.
//! - **Linux and the rest:** `xdg-open` with the link as an argument, which every account reads. So
//!   the link has a code of the service ([`super::sign_in`]) and never the token. Where the service
//!   makes no code, no browser is started.
//!
//! Where no browser starts, the link is printed with a note that it contains the token.
//!
//! **`--new-token`** writes a new token into the file the services read
//! ([`nvs_config::viewer::new_token`]), which signs every browser out. A running service read its
//! token when it started, so the command first lists every running service and then says to
//! restart each.
//!
//! **What it spends:** [`super::list::listed`]'s check of each running service, and one process
//! start for the browser.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use super::list::Service;

/// Open the debug viewer in your browser, and sign the browser in.
///
/// It opens the viewer of the `nvs debug` that runs for this folder. The browser stays signed in,
/// so you do this once per browser. One sign-in works for every `nvs debug` you run on this
/// computer.
///
/// The command first sends a request to the viewer, and opens it only when it answers. When several
/// `nvs debug` run and none is for this folder, the command lists them. Run it again in the folder
/// of the project you want.
#[derive(clap::Args)]
pub(crate) struct Args {
    /// Write a new token and sign every browser out. Use this when somebody else may have seen the
    /// link. Restart each running `nvs debug` afterwards, so it uses the new token.
    #[arg(long)]
    new_token: bool,
}

impl Args {
    /// Opens the viewer, or writes a new token, for the run's `--config` list.
    pub(crate) fn run(self, config: &[PathBuf]) -> ExitCode {
        if self.new_token {
            return new_token(config);
        }
        let (services, untested): (Vec<Service>, Vec<Service>) = super::list::listed(config)
            .into_iter()
            .partition(|service| service.checked);
        let here = std::env::current_dir().unwrap_or_default();
        let Some(service) = chosen(&services, &here) else {
            if services.is_empty()
                && let Some(named) = untested.first()
            {
                eprintln!(
                    "error: `[debug] url` names {}, and the viewer there was not tested, so \
                     `nvs debug open` does not open it. The test needs `[debug] token_file`, \
                     and for `https` a valid certificate. An `http` address must be on this \
                     computer.",
                    named.url
                );
            } else if services.is_empty() {
                eprintln!(
                    "error: no `nvs debug` is running for your user account. Start it with \
                     `nvs debug`. In development, `nvs serve` starts it."
                );
            } else {
                eprintln!(
                    "error: several `nvs debug` services are running, and none is for this \
                     folder. Run `nvs debug open` in the folder of one of these projects:"
                );
                for service in &services {
                    let project = service
                        .project
                        .as_deref()
                        .map_or_else(String::new, |path| path.display().to_string());
                    eprintln!("  {project}");
                }
            }
            return ExitCode::FAILURE;
        };
        let bare = service
            .url
            .split_once("?token=")
            .map_or(service.url.as_str(), |(bare, _)| bare);
        let way = Way::of(std::env::consts::OS);
        let link = match way {
            Way::Argument => service.sign_in_link(),
            Way::Shell | Way::Script => Some(service.url.clone()),
        };
        let opened = link.map_or_else(
            || {
                Err(std::io::Error::other(
                    "other user accounts of this computer could read the token",
                ))
            },
            |link| open(way, &link),
        );
        match opened {
            Ok(()) => {
                eprintln!("opened the debug viewer at {bare}");
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("note: no browser could be started: {err}");
                eprintln!("  Open this link. It contains the token, so do not share it.");
                println!("{}", service.url);
                ExitCode::SUCCESS
            }
        }
    }
}

/// The row that serves `here`: a checked row whose project is `here` or contains it, the deepest
/// one, or a row from the configuration's `[debug] url`. With none, the one row when only one is
/// listed.
fn chosen<'s>(services: &'s [Service], here: &Path) -> Option<&'s Service> {
    let serving = services
        .iter()
        .filter(|service| service.checked)
        .filter_map(|service| match &service.project {
            Some(project) if here.starts_with(project) => {
                Some((project.components().count(), service))
            }
            _ if service.source == "config" => Some((0, service)),
            _ => None,
        })
        .max_by_key(|(depth, _)| *depth)
        .map(|(_, service)| service);
    match (serving, services) {
        (Some(service), _) => Some(service),
        (None, [only]) => Some(only),
        (None, _) => None,
    }
}

/// `--new-token`: lists every running service, writes a new token into the file they read, and
/// says to restart each.
fn new_token(config: &[PathBuf]) -> ExitCode {
    let running = super::list::listed(config);
    let path = match token_file(config) {
        Ok(path) => path,
        Err(code) => return code,
    };
    if let Err(message) = nvs_config::viewer::new_token(&path) {
        eprintln!("error: {message}");
        return ExitCode::FAILURE;
    }
    eprintln!(
        "wrote a new debug viewer token to `{}`. Every browser is signed out.",
        path.display()
    );
    if running.is_empty() {
        return ExitCode::SUCCESS;
    }
    eprintln!("  Restart each running `nvs debug`, so it uses the new token:");
    for service in &running {
        let project = service
            .project
            .as_deref()
            .map_or_else(|| service.url.clone(), |path| path.display().to_string());
        eprintln!("  {project}");
    }
    ExitCode::SUCCESS
}

/// The file the working directory's service reads its token from: `[debug] token_file` when that
/// file exists, or else [`nvs_config::viewer::own_token_file`] of the data folder's.
fn token_file(config: &[PathBuf]) -> Result<PathBuf, ExitCode> {
    let (_, listen, _, _) = super::settings(config)?;
    if let Some(named) = listen.token.filter(|path| path.exists()) {
        return Ok(named);
    }
    let Some(folder) = nvs_config::data::current() else {
        eprintln!("error: `nvs debug open` needs a data folder, and Novis cannot use one");
        return Err(ExitCode::FAILURE);
    };
    let [_, _, own] = folder.viewer_secrets();
    let path = nvs_config::viewer::own_token_file(&own);
    if path == own
        && let Err(unusable) = folder.prepare_spool()
    {
        eprintln!(
            "error: `nvs debug open` cannot use the data folder: {}",
            unusable.reason()
        );
        if let Some(help) = unusable.help() {
            eprintln!("  help: {help}");
        }
        return Err(ExitCode::FAILURE);
    }
    Ok(path)
}

/// How a platform hands a URL to the default browser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// The shell's `open` verb, called directly ([`shell_open`]).
    Shell,
    /// AppleScript's `open location`, on the standard input of `osascript`.
    Script,
    /// The one argument of `xdg-open`, which every account of the computer can read.
    Argument,
}

impl Way {
    /// The way of the platform `os`.
    fn of(os: &str) -> Self {
        match os {
            "windows" => Self::Shell,
            "macos" => Self::Script,
            _ => Self::Argument,
        }
    }
}

/// Starts the default browser on `url`.
fn open(way: Way, url: &str) -> std::io::Result<()> {
    match way {
        Way::Shell => shell_open(url),
        Way::Script => run("/usr/bin/osascript", None, &script(url)),
        Way::Argument => run("xdg-open", Some(url), ""),
    }
}

/// The AppleScript that opens `url`, as one string of the script.
fn script(url: &str) -> String {
    let url = url.replace('\\', "\\\\").replace('"', "\\\"");
    format!("open location \"{url}\"\n")
}

/// Runs `program` with `argument` and `input` on its standard input, and waits for its end.
fn run(program: &str, argument: Option<&str>, input: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    use std::process::Stdio;

    let mut child = std::process::Command::new(program)
        .args(argument)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // Dropping the pipe ends the input. A program that did not read it says so with its status.
    if let Some(mut pipe) = child.stdin.take() {
        drop(pipe.write_all(input.as_bytes()));
    }
    let status = child.wait()?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "`{program}` ended with {status}"
        )))
    }
}

/// `ShellExecuteExW` with the verb `open` on `url`: the default browser, with no command line
/// parsed by a shell. A failure is returned, and Windows shows no dialog for it, because a dialog
/// would wait for a click.
#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "`ShellExecuteExW` reads the null-terminated strings and the struct this function owns \
              for the length of the call, and no process handle is asked for; the call is unsafe \
              only because it is `extern`"
)]
fn shell_open(url: &str) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt as _;
    use windows_sys::Win32::UI::Shell::{
        SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW,
    };

    let wide = |text: &str| -> Vec<u16> {
        std::ffi::OsStr::new(text)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    };
    let verb = wide("open");
    let file = wide(url);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: u32::try_from(size_of::<SHELLEXECUTEINFOW>()).unwrap_or(u32::MAX),
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: verb.as_ptr(),
        lpFile: file.as_ptr(),
        // `SW_SHOWNORMAL`.
        nShow: 1,
        ..Default::default()
    };
    // SAFETY: every pointer in `info` is to a buffer above that outlives the call.
    if unsafe { ShellExecuteExW(&raw mut info) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(windows))]
fn shell_open(_url: &str) -> std::io::Result<()> {
    Err(std::io::Error::other(
        "this platform has no shell `open` verb",
    ))
}

#[cfg(test)]
mod tests {
    use super::{Way, script};

    #[test]
    fn a_link_with_the_token_is_an_argument_on_no_platform() {
        assert_eq!(Way::of("windows"), Way::Shell);
        assert_eq!(Way::of("macos"), Way::Script);
        assert_eq!(Way::of("linux"), Way::Argument, "the link has a code");
        assert_eq!(Way::of("freebsd"), Way::Argument, "the link has a code");
    }

    #[cfg(windows)]
    #[test]
    fn a_link_that_windows_cannot_open_is_an_error() {
        let scratch = nvs_repo::scratch("shell-open");
        let missing = scratch.join("missing.txt");
        let opened = super::shell_open(missing.to_str().expect("a UTF-8 path"));
        assert_eq!(
            opened.map_err(|error| error.kind()),
            Err(std::io::ErrorKind::NotFound)
        );
    }

    #[test]
    fn a_url_cannot_end_the_string_of_the_script() {
        assert_eq!(
            script("http://127.0.0.1:8137/?token=a"),
            "open location \"http://127.0.0.1:8137/?token=a\"\n"
        );
        assert_eq!(script("a\"b\\"), "open location \"a\\\"b\\\\\"\n");
    }
}
