//! `rule:config/cache-shared-is-the-grant-over-the-configured-store`'s boot half: what a
//! configuration already says about the coherent tier before any request asks for it.
//!
//! The first question is a *pair* rather than a value: `[cache.shared] url` names a store and a
//! `cache.shared` grant — the global one or any `[[app]]`'s own — says who may reach one, and a
//! tree holding the first without the second describes a store nothing can open. Neither key is
//! wrong on its own, so this is
//! [`W1008`](nvs_diagnostics::code::W_STORE_CONFIGURED_UNGRANTED) and never a refusal — the code's
//! own doc is the home of that reasoning.
//!
//! The second is about the same key alone, and it is a refusal: a `unix:` store on a build with no
//! `AF_UNIX` transport names something this binary cannot open at all, which is
//! [`E0635`](nvs_diagnostics::code::E_NO_UNIX_TRANSPORT). Two functions rather than one pass,
//! because [`validate`] returns and [`advise`] does not — the difference `resolve`'s two call sites
//! are written around.
//!
//! The third is about a tier that dials nothing and lands here for the same reason: `[cache.memory]
//! fill_wait` bounds how long a caller waits for the one filler in this process
//! (`rule:concurrency/a-secret-fill-runs-once-per-process`), and a wait of nothing or an unbounded
//! one is [`E0642`](nvs_diagnostics::code::E_FILL_WAIT_NOT_A_WAIT). A value that is not a duration at
//! all is [`mod@crate::value`]'s `E0601`, which writes that sentence once for every key that takes a
//! measurement, so this module only asks what the quantity *is*.
//!
//! The fourth is how the store is reached: one on another machine with no TLS or no password is
//! [`W1041`](nvs_diagnostics::code::W_SHARED_STORE_EXPOSED), which [`advise_exposed`] raises.
//!
//! **Here rather than in [`mod@crate::capability`]**, which is the pure decision procedure: it
//! answers a grant question and reports nothing, and a pass that builds diagnostics would be a
//! second thing that module does. **Here rather than in [`mod@crate::cache`]**, which holds the
//! unit-key formula and reads no `Config` at all. What this module is for is the `[cache]` block as
//! a *boot* reads it — which store an operator named, whether anything may reach it, and what the
//! memory tier's own key says — so the next question about that block lands here too.
//!
//! Cost: a few `Option` reads over the merged tree and at most one duration parse, at boot, and
//! nothing per request.

use std::collections::BTreeMap;

use nvs_diagnostics::{Diagnostic, code};

use crate::capability::Cap;
use crate::resolve::{Origin, origin_note};
use crate::tree::{Config, Setting};
use crate::value::{Quantity, Unit};

/// The scheme a `[cache.shared] url` spells a Unix-domain socket with —
/// `rule:config/unix-scheme-in-a-url-and-a-bare-path-in-a-host`, whose other half is the bare
/// absolute path `[db.<name>] host` takes.
///
/// Here rather than beside the client that dials one, because the spelling belongs to the key and
/// the key belongs to this crate: `crate::store` decides what may be written and
/// `nvs_stdlib::cache` reads what was.
pub const UNIX_SCHEME: &str = "unix:";

/// The store `[cache.shared] url` names, or `None` for a tree that configured none.
///
/// An empty value is `None` on purpose: `url = ""` is how a later file turns an inherited store
/// back off, and a tree with no coherent tier has neither question below to answer.
fn configured(config: &Config) -> Option<&str> {
    config
        .cache
        .as_ref()?
        .shared
        .as_ref()?
        .url
        .as_deref()
        .filter(|url| !url.is_empty())
}

/// Every refusal the `[cache]` block earns before a request asks for a tier.
///
/// Asked of the merged tree for [`advise`]'s reason. The address question is answered first: a tree
/// that names a store this binary cannot open describes a deployment that would run believing it
/// has a coherent tier, and the memory tier's own key is a smaller wrong than that.
///
/// # Errors
///
/// `E0635` for a `[cache.shared] url` this build has no transport for, then `E0601` for a
/// `[cache.memory] fill_wait` that is not a duration and `E0642` for one that is not a wait.
pub fn validate(config: &Config, origins: &BTreeMap<String, Origin>) -> Result<(), Diagnostic> {
    unix_transport(config, origins)?;
    fill_wait(config, origins)
}

/// The refusal a tree earns by naming a socket this build has no transport for.
///
/// A refusal rather than a warning because
/// `rule:config/a-unix-spelling-with-no-af-unix-transport-refuses-at-boot` is that a deployment
/// must not run believing it has a store it will never reach.
///
/// # Errors
///
/// `E0635` for a `[cache.shared] url` carrying [`UNIX_SCHEME`] on a build with no `AF_UNIX`
/// transport. Never anything on a build that has one: there the spelling is ordinary, and what the
/// path itself must look like is the door's question (`nvs_stdlib::cache`).
fn unix_transport(config: &Config, origins: &BTreeMap<String, Origin>) -> Result<(), Diagnostic> {
    if cfg!(unix) {
        return Ok(());
    }
    let Some(url) = configured(config).filter(|url| url.starts_with(UNIX_SCHEME)) else {
        return Ok(());
    };

    Err(Diagnostic::error(
        code::E_NO_UNIX_TRANSPORT,
        format!(
            "`[cache.shared] url = \"{url}\"` names a Unix-domain socket, and this build carries \
             no transport for one"
        ),
    )
    .with_note(format!(
        "Unix-domain sockets exist only in a Unix build, and this is a {} build. The store named \
         here cannot be reached{}",
        std::env::consts::OS,
        origin_note(origins.get("cache.shared.url"))
    ))
    .with_help(
        "write the store as `redis://host[:port]`. A `unix:` URL is never read as a TCP address"
            .to_string(),
    ))
}

/// The refusal a `[cache.memory] fill_wait` earns by not being a wait at all.
///
/// What is checked is the quantity and not the text, so every spelling of nothing is one refusal;
/// reading it through [`Quantity`] is also what keeps this key's suffixes the same as every other
/// duration's in the file.
///
/// # Errors
///
/// `E0601` for a value that is not a duration, which [`mod@crate::value`] writes for every key that
/// takes a measurement. `E0642` for a duration of zero and for the `false` that removes a ceiling
/// elsewhere: a wait is not a ceiling, and removing it leaves nothing holding a request off a fetch
/// that may never answer.
fn fill_wait(config: &Config, origins: &BTreeMap<String, Origin>) -> Result<(), Diagnostic> {
    let Some(written) = config
        .cache
        .as_ref()
        .and_then(|cache| cache.memory.as_ref())
        .and_then(|memory| memory.fill_wait.as_deref())
    else {
        return Ok(());
    };

    let key = "cache.memory.fill_wait";
    let wait = Quantity::parse(key, Unit::Duration, &Setting::Text(written.to_owned()))
        .map_err(|invalid| invalid.diagnostic(origins.get(key)))?;
    let complaint = match wait {
        Quantity::Nanos(0) => "a wait of nothing is not a wait",
        Quantity::Unbounded => "a wait nothing ends is not a wait",
        _ => return Ok(()),
    };

    Err(Diagnostic::error(
        code::E_FILL_WAIT_NOT_A_WAIT,
        format!("`[cache.memory] fill_wait = \"{written}\"`, and {complaint}"),
    )
    .with_note(format!(
        "when a value is missing, one caller fetches it and every other caller waits. This key is \
         the longest they wait. At zero, they all throw `TimeoutError` at once. With no limit, they \
         wait as long as the fetch takes{}",
        origin_note(origins.get(key))
    ))
    .with_help(
        "write the longest a request may be held on another's fetch, as `5s`; a caller that can \
         afford less writes `wait` at its own call site, which is where a decision about one \
         request's latency is visible in review"
            .to_string(),
    ))
}

/// Whether anything in this tree may reach the configured store: the global `[capabilities]` block
/// or any one `[[app]]`'s own.
///
/// An `[[app]]` block folds over the global tree for the entry files it matches
/// ([`mod@crate::app`]), so `[app.capabilities.cache] shared = true` is an application that reaches
/// the tier, and a deployment holding one has not configured a store nothing can open. One grant
/// anywhere answers the census because that is what the advisory is about — a store *no*
/// application may reach — and a tree serving one application that reaches the tier and one that
/// does not is the case the rule names.
fn reachable(config: &Config) -> bool {
    std::iter::once(config.capabilities.as_ref())
        .chain(config.app.iter().map(|app| app.capabilities.as_ref()))
        .flatten()
        .any(|caps| caps.allows_unscoped(Cap::CacheShared))
}

/// The advisory a tree earns by configuring a store no capability may reach, or `None` when it
/// configured none or granted one.
///
/// Asked of the merged tree for [`crate::session::validate`]'s reason: which `url` and which grant
/// are in force is a question only the whole stream has answered, and a per-file check would warn
/// about a base file that an include was about to grant.
#[must_use]
pub fn advise(config: &Config, origins: &BTreeMap<String, Origin>) -> Option<Diagnostic> {
    let url = configured(config)?;

    if reachable(config) {
        return None;
    }

    Some(
        Diagnostic::warning(
            code::W_STORE_CONFIGURED_UNGRANTED,
            format!(
                "`[cache.shared] url = \"{url}\"` names a store, and `cache.shared` is not granted \
                 to anything that could reach it"
            ),
        )
        .with_note(format!(
            "`Core\\Cache::shared()` and `Core\\RateLimit::consume` need the `cache.shared` \
             grant. They do not need `net.connect` for this URL's host{}",
            origin_note(origins.get("cache.shared.url"))
        ))
        .with_help(
            "write `cache.shared = true` under `[capabilities]`, or under the \
             `[app.capabilities.cache]` of the one application that reaches the tier; a deployment \
             that had granted `net.connect` for this store's host can drop that entry, and the \
             `net.internal` exception it needed for a loopback store with it"
                .to_string(),
        ),
    )
}

/// The advisory a tree earns by a store on another machine that is reached with no TLS, or that has
/// no password, and `None` where neither is missing
/// (`rule:config/cache-shared-is-the-grant-over-the-configured-store`).
///
/// It does not ask for the `cache.shared` grant, because the lease of a `fleet` schedule entry
/// uses the store with no such grant. The message names the host alone, so a URL written with a credential
/// never puts it into the log.
#[must_use]
pub fn advise_exposed(config: &Config, origins: &BTreeMap<String, Origin>) -> Option<Diagnostic> {
    let url = configured(config)?;
    if url.starts_with(UNIX_SCHEME) {
        return None;
    }
    let host = crate::tls_relax::url_host(url).filter(|host| !this_machine(host))?;
    let shared = config.cache.as_ref()?.shared.as_ref()?;

    let plain = !url.starts_with("rediss://");
    let open = [&shared.password, &shared.password_file]
        .into_iter()
        .all(|written| written.as_deref().is_none_or(str::is_empty));
    let (missing, help) = match (plain, open) {
        (true, true) => (
            "no TLS and no password",
            "write the address as `rediss://`, and set `password_file`",
        ),
        (true, false) => ("no TLS", "write the address as `rediss://`"),
        (false, true) => ("no password", "set `password_file`"),
        (false, false) => return None,
    };

    Some(
        Diagnostic::warning(
            code::W_SHARED_STORE_EXPOSED,
            format!("the `[cache.shared]` store on `{host}` is used with {missing}"),
        )
        .with_note(format!(
            "the server trusts the values in this store, also the sessions kept there. Somebody \
             who can write to it can sign in as another user{}",
            origin_note(origins.get("cache.shared.url"))
        ))
        .with_help(help.to_string()),
    )
}

/// Whether `host`, as a URL writes it without brackets, is this machine: a loopback address, or
/// `localhost` and the names below it.
pub(crate) fn this_machine(host: &str) -> bool {
    if let Ok(address) = host.parse::<std::net::IpAddr>() {
        return address.to_canonical().is_loopback();
    }
    let name = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
    name == "localhost" || name.ends_with(".localhost")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use nvs_diagnostics::code;

    use super::{advise, advise_exposed, validate};
    use crate::tree::{App, CacheMemory, CacheShared, CapCache, Capabilities, Config, Setting};

    /// A tree whose `[cache.shared]` block names `url`, granted or not.
    fn wrote(url: Option<&str>, grant: Option<Setting>) -> Config {
        Config {
            cache: Some(crate::tree::Cache {
                shared: Some(CacheShared {
                    url: url.map(str::to_owned),
                    ..CacheShared::default()
                }),
                ..crate::tree::Cache::default()
            }),
            capabilities: grant.map(|shared| Capabilities {
                cache: Some(CapCache {
                    shared: Some(shared),
                }),
                ..Capabilities::default()
            }),
            ..Config::default()
        }
    }

    /// A tree whose `[cache.memory]` block writes `fill_wait`, and nothing else.
    fn waits(written: &str) -> Config {
        Config {
            cache: Some(crate::tree::Cache {
                memory: Some(CacheMemory {
                    fill_wait: Some(written.to_owned()),
                    ..CacheMemory::default()
                }),
                ..crate::tree::Cache::default()
            }),
            ..Config::default()
        }
    }

    /// `rule:concurrency/a-secret-fill-runs-once-per-process`'s wait at both of its ends: `E0642`
    /// for a wait of nothing and for an unbounded one, `E0601` for a value that is not a duration,
    /// and silence for a wait an operator can actually be held for.
    ///
    /// Every spelling of zero in one case because the refusal is over the *quantity*: a check on
    /// the text passes against `"0"` and then admits `0ms`, which is the same wait with a suffix.
    /// The `false` half is here rather than in a case of its own because it is the same sentence
    /// from the other side — it is the spelling that removes a ceiling everywhere else in this
    /// file, and `rule:http-server/no-spelling-for-an-unbounded-wait` is that a wait has no such
    /// spelling.
    #[test]
    fn a_fill_wait_that_is_not_a_wait_is_refused_at_boot_however_it_is_spelled() {
        let origins = BTreeMap::new();

        for written in ["0", "0s", "0ms", "false"] {
            let refused = validate(&waits(written), &origins)
                .expect_err("a wait at either end is not one a caller can be held for");
            assert_eq!(
                refused.code,
                Some(code::E_FILL_WAIT_NOT_A_WAIT),
                "`fill_wait = \"{written}\"`: {}",
                refused.message
            );
        }

        assert_eq!(
            validate(&waits("a fortnight"), &origins)
                .expect_err("a value that is not a duration is refused as every other one is")
                .code,
            Some(code::E_BAD_DIRECTIVE),
            "the unit's own refusal is `E0601` and not this key's"
        );

        for written in ["5s", "250ms", "1m"] {
            assert!(
                validate(&waits(written), &origins).is_ok(),
                "`{written}` is a wait a request can be held for"
            );
        }
        assert!(
            validate(&Config::default(), &origins).is_ok(),
            "a tree that wrote no `[cache.memory]` block takes the shipped wait"
        );
    }

    /// `rule:config/cache-shared-is-the-grant-over-the-configured-store`'s boot report, on both
    /// sides: a configured store with no grant is `W1008`, and the same store granted — globally
    /// or by the one `[[app]]` block that reaches the tier — is silent.
    ///
    /// The grant is the migration this warning exists for — a deployment carrying `net.connect`
    /// for its store's host boots with the tier unreachable and nothing else says so — so a test
    /// asserting only the silent side would pass against a function that never warns at all. The
    /// app-scoped half is here because the census is over the *tree*: a grant written where a
    /// deployment with two applications has to write it is still an application that reaches the
    /// store.
    #[test]
    fn a_configured_url_without_its_grant_is_a_boot_warning() {
        let origins = BTreeMap::new();

        let warned = advise(&wrote(Some("redis://cache.internal"), None), &origins)
            .expect("a configured store with no grant warns");
        assert_eq!(warned.code, Some(code::W_STORE_CONFIGURED_UNGRANTED));
        assert!(
            warned.message.contains("redis://cache.internal"),
            "the message names the URL that was written: {}",
            warned.message
        );

        for granted in [Setting::Bool(true), Setting::List(vec!["yes".to_owned()])] {
            assert!(
                advise(
                    &wrote(Some("redis://cache.internal"), Some(granted.clone())),
                    &origins
                )
                .is_none(),
                "a granted store is not reported: {granted:?}"
            );
        }

        assert!(
            advise(
                &wrote(Some("redis://cache.internal"), Some(Setting::Bool(false))),
                &origins
            )
            .is_some(),
            "`cache.shared = false` grants nothing, so the pair is still worth naming"
        );
        let mut scoped = wrote(Some("redis://cache.internal"), None);
        scoped.app.push(App {
            entry: Some("shop.nvs".to_owned()),
            capabilities: Some(Capabilities {
                cache: Some(CapCache {
                    shared: Some(Setting::Bool(true)),
                }),
                ..Capabilities::default()
            }),
            ..App::default()
        });
        assert!(
            advise(&scoped, &origins).is_none(),
            "an `[[app]]` block granting the store is an application that reaches it"
        );

        assert!(
            advise(&wrote(None, None), &origins).is_none(),
            "a deployment that configured no store has no store to reach"
        );
    }

    /// A store on another machine with no TLS or no password is `W1041`, and the message names what
    /// is missing.
    ///
    /// The silent half has each way to name this machine. The look-alikes in the first half, such as
    /// `localhost.example.com`, are other machines.
    // covers: directive:cache.shared
    #[test]
    fn a_remote_store_with_no_tls_or_no_password_is_a_boot_warning() {
        let origins = BTreeMap::new();
        let store = |url: &str, password: Option<&str>, file: Option<&str>| {
            let mut config = wrote(Some(url), Some(Setting::Bool(true)));
            let cache = config.cache.as_mut().expect("the block is written");
            let shared = cache.shared.as_mut().expect("the block is written");
            shared.password = password.map(str::to_owned);
            shared.password_file = file.map(str::to_owned);
            advise_exposed(&config, &origins)
        };

        for (url, password, file, missing) in [
            (
                "redis://cache.internal",
                None,
                None,
                "no TLS and no password",
            ),
            (
                "redis://cache.internal",
                Some(""),
                None,
                "no TLS and no password",
            ),
            ("redis://10.0.0.5:6379", Some("one"), None, "with no TLS"),
            (
                "redis://[fd00::5]:6379",
                None,
                Some("/run/one"),
                "with no TLS",
            ),
            ("rediss://cache.internal", None, None, "with no password"),
            ("redis://localhost.example.com", None, None, "no TLS and"),
            ("redis://127.0.0.1.example.com", None, None, "no TLS and"),
            ("redis://notlocalhost", None, None, "no TLS and"),
            ("redis://0.0.0.0", None, None, "no TLS and"),
        ] {
            let warned = store(url, password, file).unwrap_or_else(|| panic!("{url} is silent"));
            assert_eq!(warned.code, Some(code::W_SHARED_STORE_EXPOSED));
            assert!(
                warned.message.contains(missing),
                "{url}: {}",
                warned.message
            );
        }

        let hidden = store("redis://:hunter2@cache.internal", None, None).expect("it is remote");
        assert!(!format!("{hidden:?}").contains("hunter2"), "{hidden:?}");

        for url in [
            "",
            "redis://127.0.0.1:6379",
            "redis://127.8.8.8",
            "redis://[::1]:6379",
            "redis://[::ffff:127.0.0.1]",
            "redis://localhost:6379",
            "redis://LOCALHOST.",
            "redis://cache.localhost",
            "unix:/run/redis.sock",
        ] {
            assert!(
                store(url, None, None).is_none(),
                "`{url}` is on this machine"
            );
        }
        assert!(store("rediss://cache.internal", Some("one"), None).is_none());
        assert!(store("rediss://cache.internal", None, Some("/run/one")).is_none());
        assert!(advise_exposed(&Config::default(), &origins).is_none());
    }

    /// `rule:config/a-unix-spelling-with-no-af-unix-transport-refuses-at-boot`, from whichever side
    /// of it this build is on: a `unix:` store is an ordinary one where there is a transport for it
    /// and `E0635` where there is none.
    ///
    /// Both halves in one case because what is being asserted is that they **disagree by
    /// platform**. A case written for one of them alone passes against a function that ignores the
    /// platform and answers that way everywhere, which is the mistake with a cost: reading the
    /// spelling as loopback TCP is the thing the rule refuses.
    #[test]
    fn a_unix_url_is_refused_at_boot_only_where_there_is_no_transport() {
        let origins = BTreeMap::new();
        let socket = wrote(Some("unix:/run/redis.sock"), Some(Setting::Bool(true)));

        let verdict = validate(&socket, &origins);
        if cfg!(unix) {
            assert!(
                verdict.is_ok(),
                "a socket is an ordinary store where the reactor carries one"
            );
        } else {
            let refused = verdict.expect_err("a socket with no transport is refused at the key");
            assert_eq!(refused.code, Some(code::E_NO_UNIX_TRANSPORT));
            assert!(
                refused.message.contains("unix:/run/redis.sock"),
                "the message names the url that was written: {}",
                refused.message
            );
            assert!(
                refused
                    .notes
                    .iter()
                    .any(|note| note.contains(std::env::consts::OS)),
                "the note names the platform, since that is what has to change: {:?}",
                refused.notes
            );
        }

        // Silent on every platform for the other spelling and for a tree that configured no store,
        // so the refusal is about the scheme rather than about the key being written at all.
        assert!(validate(&wrote(Some("redis://cache.internal"), None), &origins).is_ok());
        assert!(validate(&wrote(None, None), &origins).is_ok());
    }
}
