//! A running server's own log lines, which reach the debug spool as well as standard error or the
//! log file, so the viewer's Logs page shows them with no `nvs debug --tail`.
//!
//! [`say`] is every line `nvs serve` prints about itself, such as its start, a compile error, a
//! scheduled run or a lease it lost, and [`recorded`] every record it writes to its log file about
//! itself, such as a reload and each key a reload did not apply. Both hand the line to
//! [`nvs_runtime::spool::server_log`] with the part of the server that wrote it. That function keeps
//! the lines written before the server read `[debug] store` in a bounded buffer, and the boot opens
//! it with [`opened`].
//!
//! **What it spends:** what [`nvs_runtime::spool::server_log`] spends: a buffer of at most
//! [`nvs_runtime::spool::SERVER_WAITING_MAX`] lines until the spool opens, then one small file per
//! line where `[debug] store` is on, and nothing where it is off.

use nvs_render::{Level, Record};
use nvs_runtime::spool::{self, LogSource};

/// Prints `line` to standard error as the server always has, and writes it to the spool as the
/// server's own line from `source`. A line that starts `error: `, `warning: ` or `note: ` is at
/// that level, with the prefix left out of the spool's message, and any other line is `info`.
/// Where nobody reads standard error any more, the line is lost there and the server goes on.
pub(crate) fn say(source: LogSource, line: &str) {
    eprintln!("{line}");
    let (level, message) = leveled(line);
    spool::server_log(source, level.name(), message, serde_json::Map::new());
}

/// Writes `record`, which the caller also writes to the server's log file, to the spool as the
/// server's own line from `source`, with its fields.
pub(crate) fn recorded(source: LogSource, record: &Record) {
    let envelope = &record.envelope;
    let message = envelope
        .message
        .as_ref()
        .map(|message| message.as_str().to_owned())
        .unwrap_or_default();
    spool::server_log(
        source,
        envelope.level.name(),
        &message,
        nvs_render::json::fields(&envelope.fields),
    );
}

/// Opens the server's own lines to the spool under the configuration `config`, or stops
/// recording them where its `[debug] store` is off. The boot calls it once it has read the
/// configuration, and each reload calls it with the tree it published.
pub(crate) fn opened(config: &nvs_config::Request) {
    spool::open_server_log(spool::Store::of(config));
}

/// A printed line's level and its message without the level's prefix.
fn leveled(line: &str) -> (Level, &str) {
    [
        ("error: ", Level::Error),
        ("warning: ", Level::Warn),
        ("note: ", Level::Info),
    ]
    .into_iter()
    .find_map(|(prefix, level)| line.strip_prefix(prefix).map(|rest| (level, rest)))
    .unwrap_or((Level::Info, line))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_printed_line_keeps_its_level_without_its_prefix() {
        assert_eq!(
            leveled("warning: a link no row serves"),
            (Level::Warn, "a link no row serves")
        );
        assert_eq!(leveled("error: no mount"), (Level::Error, "no mount"));
        assert_eq!(leveled("read nvs.toml"), (Level::Info, "read nvs.toml"));
    }
}
