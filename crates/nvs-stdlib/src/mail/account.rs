//! A mail account's `[mail.<name>.limits]`, counted in this server process: the windows each
//! limit counts over, and the connections the account has open across all cores. Where
//! `[cache.shared]` is configured, [`super::shared`] counts the windows and a written
//! `connections` in the store instead, with the same arithmetic, and this table keeps only the
//! default cap of 4 per process.
//!
//! **An account is the mailbox the provider counts, not the block.** It is `host` and `user`, or
//! `host` and `from` for a block with no sign-in ([`key`]). Two blocks on one mailbox share one
//! count, because the provider counts them as one. Each send checks its own block's limits
//! against that shared count.
//!
//! **Each limit counts the last whole window, in slices.** A window is cut into 60 slices of equal
//! length, and a slice is counted whole until no part of it is inside the window. So a count can
//! be early, never over: "10,000 a day" is never more than 10,000 in any 24 hours. The window
//! `(now - length, now]` touches at most 61 slices, the 60 before the current one and the current
//! one, so a window keeps 61 counters. A token bucket and `Core\RateLimit`'s GCRA admit up to
//! twice a limit in one window after a full burst, so neither is used.
//!
//! **A connection counts while it is open**, including the time a kept session waits in the pool
//! for the next send. A [`Connection`] is taken before a session is opened and frees its place
//! when it is dropped, which is when the session closes. The cap is `[mail.<name>.limits]
//! connections`, or 4, per server process. The pool's `max` per core stays a second bound.
//!
//! **What it spends:** one table per process with one entry per account the configuration names,
//! each with 61 counters for every limit any of its blocks writes and one connection count. The
//! configuration sets the size, and traffic never grows it. A send takes the table's lock once to
//! check and take its slots, and once to take a connection when it opens one.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use nvs_config::mail::{Counted, Limit, Limits, Period};

/// The counters a window keeps: the 60 slices before the current one, and the current one.
const SLOTS: usize = 61;

/// The slices a window is cut into.
const SLICES: u128 = 60;

/// The process's one table, shared by every core.
static PROCESS: LazyLock<Arc<Accounts>> = LazyLock::new(|| Arc::new(Accounts::new()));

/// This server process's table of accounts.
pub(super) fn process() -> &'static Arc<Accounts> {
    &PROCESS
}

/// The account a block sends as: `host` and `user`, or `host` and `from` with no sign-in.
pub(super) fn key(host: &str, user: Option<&str>, from: &str) -> String {
    match user {
        Some(user) => format!("{host}\0user\0{user}"),
        None => format!("{host}\0from\0{from}"),
    }
}

/// The first recipients limit `recipients` alone is over. No wait helps such a send.
pub(super) fn over_alone(limits: &Limits, recipients: u64) -> Option<&Limit> {
    limits
        .windows
        .iter()
        .find(|limit| limit.counted == Counted::Recipients && recipients > limit.most)
}

/// What [`Accounts::take`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Take {
    /// Every limit had room, and the send's slots are taken.
    Taken,
    /// A limit is full. The send has room at `at`, and `limit` is the latest one to free.
    Full { at: Instant, limit: Limit },
    /// The account is paused until `at`, and the send opens no connection.
    Paused { at: Instant },
}

/// What a send does about a full limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    /// Park until the instant, then take the slots again.
    Wait(Instant),
    /// Throw `TryLater` with this wait.
    TryLater(Duration),
}

/// Waits when the free slot comes within `acquire` and before `until`, and throws `TryLater`
/// with the time until the slot otherwise.
pub(super) fn plan(at: Instant, now: Instant, acquire: Duration, until: Instant) -> Step {
    let wait = at.saturating_duration_since(now);
    if wait <= acquire && at <= until {
        Step::Wait(at)
    } else {
        Step::TryLater(wait)
    }
}

/// One window's counters, at most [`SLOTS`] of them.
#[derive(Debug)]
struct Window {
    counted: Counted,
    period: Period,
    /// Each slot is a slice's index and its count. A slot whose index is outside the window is
    /// read as empty and reused.
    slots: [(u64, u64); SLOTS],
}

impl Window {
    fn new(counted: Counted, period: Period) -> Self {
        Self {
            counted,
            period,
            slots: [(u64::MAX, 0); SLOTS],
        }
    }

    /// The length of one slice in nanoseconds, rounded up, so 60 slices cover the window.
    fn slice(&self) -> u128 {
        self.period.length().as_nanos().div_ceil(SLICES)
    }

    /// The first and the last slice the window ending at `t` touches.
    fn range(&self, t: u128) -> (u64, u64) {
        let slice = self.slice();
        let start = t.saturating_sub(self.period.length().as_nanos());
        (to_u64(start / slice), to_u64(t / slice))
    }

    /// The count of every slice in `first..=last`, oldest first.
    fn counts(&self, first: u64, last: u64) -> impl Iterator<Item = (u64, u64)> + '_ {
        (first..=last).map(move |index| {
            let (held, count) = self.slots[slot(index)];
            (index, if held == index { count } else { 0 })
        })
    }

    /// When `n` more fit under `most`, as nanoseconds since the epoch: `t` itself when they fit
    /// now. `None` when `n` alone is over `most`.
    fn free_at(&self, t: u128, n: u64, most: u64) -> Option<u128> {
        if n > most {
            return None;
        }
        let (first, last) = self.range(t);
        let total: u64 = self.counts(first, last).map(|(_, count)| count).sum();
        if total.saturating_add(n) <= most {
            return Some(t);
        }
        let mut left = total;
        for (index, count) in self.counts(first, last) {
            left -= count;
            if left + n <= most {
                // Slice `index` leaves the window once the window starts at its end.
                return Some(
                    (u128::from(index) + 1) * self.slice() + self.period.length().as_nanos(),
                );
            }
        }
        Some(t + self.period.length().as_nanos())
    }

    fn add(&mut self, t: u128, n: u64) {
        let (_, index) = self.range(t);
        let entry = &mut self.slots[slot(index)];
        if entry.0 == index {
            entry.1 = entry.1.saturating_add(n);
        } else {
            *entry = (index, n);
        }
    }
}

fn slot(index: u64) -> usize {
    usize::try_from(index % SLOTS as u64).unwrap_or(0)
}

fn to_u64(value: u128) -> u64 {
    u64::try_from(value).unwrap_or(u64::MAX)
}

/// One account's windows and its open connections.
#[derive(Debug, Default)]
struct Account {
    windows: Vec<Window>,
    open: u32,
}

/// Every account's counts, behind one lock.
#[derive(Debug)]
pub(super) struct Accounts {
    table: Mutex<HashMap<Arc<str>, Account>>,
    /// The instant every slice index counts from.
    epoch: Instant,
}

impl Accounts {
    pub(super) fn new() -> Self {
        Self {
            table: Mutex::new(HashMap::new()),
            epoch: Instant::now(),
        }
    }

    fn since(&self, now: Instant) -> u128 {
        now.saturating_duration_since(self.epoch).as_nanos()
    }

    fn at(&self, t: u128) -> Instant {
        self.epoch + Duration::from_nanos(to_u64(t))
    }

    /// Takes one message and `recipients` addresses from every window of `account`, when each of
    /// `limits` has room for them at `now`. Otherwise takes nothing and says when there is room.
    pub(super) fn take(
        &self,
        account: &str,
        limits: &Limits,
        recipients: u64,
        now: Instant,
    ) -> Take {
        if limits.windows.is_empty() {
            return Take::Taken;
        }
        let t = self.since(now);
        let mut table = self.table.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = match table.get_mut(account) {
            Some(entry) => entry,
            None => table.entry(Arc::from(account)).or_default(),
        };
        let mut latest: Option<(u128, Limit)> = None;
        for limit in &limits.windows {
            let index =
                match entry.windows.iter().position(|window| {
                    window.counted == limit.counted && window.period == limit.period
                }) {
                    Some(index) => index,
                    None => {
                        entry.windows.push(Window::new(limit.counted, limit.period));
                        entry.windows.len() - 1
                    }
                };
            let n = match limit.counted {
                Counted::Messages => 1,
                Counted::Recipients => recipients,
            };
            let at = entry.windows[index]
                .free_at(t, n, limit.most)
                .unwrap_or(t + limit.period.length().as_nanos());
            if at > t && latest.is_none_or(|(found, _)| at > found) {
                latest = Some((at, *limit));
            }
        }
        if let Some((at, limit)) = latest {
            return Take::Full {
                at: self.at(at),
                limit,
            };
        }
        for window in &mut entry.windows {
            let n = match window.counted {
                Counted::Messages => 1,
                Counted::Recipients => recipients,
            };
            window.add(t, n);
        }
        Take::Taken
    }

    /// A place for one more open connection of `account`, or `None` when it has `cap` open.
    pub(super) fn connect(self: &Arc<Self>, account: &str, cap: u32) -> Option<Connection> {
        let mut table = self.table.lock().unwrap_or_else(PoisonError::into_inner);
        let key: Arc<str> = match table.get_key_value(account) {
            Some((key, _)) => Arc::clone(key),
            None => Arc::from(account),
        };
        let entry = table.entry(Arc::clone(&key)).or_default();
        if entry.open >= cap {
            return None;
        }
        entry.open += 1;
        Some(Connection {
            place: Place::Process {
                accounts: Arc::clone(self),
                account: key,
            },
        })
    }

    #[cfg(test)]
    fn open(&self, account: &str) -> u32 {
        let table = self.table.lock().unwrap_or_else(PoisonError::into_inner);
        table.get(account).map_or(0, |entry| entry.open)
    }
}

/// One open connection of an account. Dropping it frees the place.
#[derive(Debug)]
pub(super) struct Connection {
    place: Place,
}

/// Where a connection's place is counted.
#[derive(Debug)]
enum Place {
    /// In this process's table.
    Process {
        accounts: Arc<Accounts>,
        account: Arc<str>,
    },
    /// As lease `id` of the account's hash `key` in `[cache.shared]` ([`super::shared`]).
    Shared { key: Vec<u8>, id: String },
}

impl Connection {
    /// The connection of lease `id`, which [`super::shared::connect`] took under `key`.
    pub(super) fn leased(key: Vec<u8>, id: String) -> Self {
        Self {
            place: Place::Shared { key, id },
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        match &mut self.place {
            Place::Process { accounts, account } => {
                let mut table = accounts
                    .table
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                if let Some(entry) = table.get_mut(&**account) {
                    entry.open = entry.open.saturating_sub(1);
                }
            }
            // A drop may run inside the runtime's pool, where nothing may park, so the lease's
            // end goes to the core's next store call.
            Place::Shared { key, id } => {
                super::shared::released(std::mem::take(key), std::mem::take(id));
            }
        }
    }
}

#[cfg(test)]
mod mail_limits {
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicU32, Ordering};

    use nvs_config::tree::{MailEndpoint, MailLimits};

    use super::*;

    const ACCOUNT: &str = "smtp.example.com\0user\0app";

    fn limit(counted: Counted, period: Period, most: u64, key: &'static str) -> Limit {
        Limit {
            counted,
            period,
            most,
            key,
        }
    }

    fn limits(windows: Vec<Limit>) -> Limits {
        Limits {
            windows,
            ..Limits::default()
        }
    }

    /// An unknown key does not parse, a value under 1 is refused at boot, and a capture block
    /// with a limits table is refused too.
    #[test]
    fn every_limits_key_is_checked_at_boot() {
        let parsed = toml::from_str::<MailEndpoint>("[limits]\nmessages_per_week = 5\n");
        assert!(parsed.is_err(), "{parsed:?}");
        let parsed = toml::from_str::<MailEndpoint>("[limits]\nmessages_per_minute = \"30\"\n");
        assert!(parsed.is_err(), "{parsed:?}");

        let origins = BTreeMap::new();
        let block = |table: MailLimits| MailEndpoint {
            host: Some("smtp.example.com".to_owned()),
            from: Some("noreply@example.com".to_owned()),
            limits: Some(table),
            ..MailEndpoint::default()
        };
        for zero in [
            MailLimits {
                messages_per_second: Some(0),
                ..MailLimits::default()
            },
            MailLimits {
                messages_per_minute: Some(-1),
                ..MailLimits::default()
            },
            MailLimits {
                messages_per_hour: Some(0),
                ..MailLimits::default()
            },
            MailLimits {
                messages_per_day: Some(0),
                ..MailLimits::default()
            },
            MailLimits {
                recipients_per_second: Some(0),
                ..MailLimits::default()
            },
            MailLimits {
                recipients_per_minute: Some(0),
                ..MailLimits::default()
            },
            MailLimits {
                recipients_per_hour: Some(0),
                ..MailLimits::default()
            },
            MailLimits {
                recipients_per_day: Some(0),
                ..MailLimits::default()
            },
            MailLimits {
                connections: Some(0),
                ..MailLimits::default()
            },
            MailLimits {
                connections: Some(i64::MAX),
                ..MailLimits::default()
            },
        ] {
            let refused = nvs_config::mail::limits_for("office", &block(zero.clone()), &origins);
            assert!(refused.is_err(), "{zero:?}");
        }

        let read = nvs_config::mail::limits_for(
            "office",
            &block(MailLimits {
                messages_per_minute: Some(30),
                recipients_per_day: Some(10_000),
                connections: Some(2),
                ..MailLimits::default()
            }),
            &origins,
        )
        .expect("a valid table");
        assert_eq!(read.connections, 2);
        assert_eq!(
            read.windows,
            [
                limit(Counted::Messages, Period::Minute, 30, "messages_per_minute"),
                limit(
                    Counted::Recipients,
                    Period::Day,
                    10_000,
                    "recipients_per_day"
                ),
            ]
        );

        let mut config = nvs_config::tree::Config::default();
        config.mail.insert(
            "dev".to_owned(),
            MailEndpoint {
                capture: Some(true),
                from: Some("noreply@example.com".to_owned()),
                limits: Some(MailLimits {
                    messages_per_minute: Some(30),
                    ..MailLimits::default()
                }),
                ..MailEndpoint::default()
            },
        );
        let refused = nvs_config::mail::validate(&config, &origins).unwrap_err();
        assert!(format!("{refused:?}").contains("`limits`"), "{refused:?}");
    }

    /// Sends at random times over many windows: no window of one minute, wherever it starts,
    /// holds more than the limit.
    #[test]
    fn the_count_never_passes_a_limit_in_any_window() {
        let accounts = Accounts::new();
        let start = accounts.epoch;
        let most = 30;
        let limits = limits(vec![limit(
            Counted::Messages,
            Period::Minute,
            most,
            "messages_per_minute",
        )]);
        let mut sent = Vec::new();
        let mut t = Duration::ZERO;
        let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
        while t < Duration::from_secs(600) {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            t += Duration::from_millis(seed % 1500);
            if accounts.take(ACCOUNT, &limits, 1, start + t) == Take::Taken {
                sent.push(t);
            }
        }
        assert!(sent.len() > 200, "{}", sent.len());
        for (i, first) in sent.iter().enumerate() {
            let within = sent[i..]
                .iter()
                .take_while(|later| **later - *first < Period::Minute.length())
                .count();
            assert!(within <= 30, "{within} sends in the minute from {first:?}");
        }
    }

    /// A full limit whose next slot is within `acquire` waits for it.
    #[test]
    fn a_send_within_acquire_of_a_free_slot_waits() {
        let accounts = Accounts::new();
        let now = accounts.epoch;
        let limits = limits(vec![limit(
            Counted::Messages,
            Period::Second,
            2,
            "messages_per_second",
        )]);
        assert_eq!(accounts.take(ACCOUNT, &limits, 1, now), Take::Taken);
        assert_eq!(accounts.take(ACCOUNT, &limits, 1, now), Take::Taken);
        let Take::Full { at, limit } = accounts.take(ACCOUNT, &limits, 1, now) else {
            panic!("the third send in one second is over the limit");
        };
        assert_eq!(limit.key, "messages_per_second");
        assert!(at > now && at <= now + Duration::from_secs(2), "{at:?}");
        let acquire = Duration::from_secs(5);
        assert_eq!(plan(at, now, acquire, now + acquire), Step::Wait(at));
        assert_eq!(accounts.take(ACCOUNT, &limits, 1, at), Take::Taken);
    }

    /// A full limit whose next slot is further away than `acquire` throws `TryLater` with the
    /// time until that slot.
    #[test]
    fn a_send_further_from_a_free_slot_throws_try_later_until_it() {
        let accounts = Accounts::new();
        let now = accounts.epoch;
        let limits = limits(vec![limit(
            Counted::Messages,
            Period::Hour,
            1,
            "messages_per_hour",
        )]);
        assert_eq!(accounts.take(ACCOUNT, &limits, 1, now), Take::Taken);
        let later = now + Duration::from_secs(60);
        let Take::Full { at, .. } = accounts.take(ACCOUNT, &limits, 1, later) else {
            panic!("the second send in one hour is over the limit");
        };
        let acquire = Duration::from_secs(5);
        let Step::TryLater(wait) = plan(at, later, acquire, later + acquire) else {
            panic!("an hour's wait does not fit in `acquire`");
        };
        assert_eq!(wait, at - later);
        assert!(wait >= Duration::from_secs(59 * 60), "{wait:?}");
        assert!(wait <= Duration::from_secs(61 * 60), "{wait:?}");
        assert_eq!(accounts.take(ACCOUNT, &limits, 1, at), Take::Taken);
    }

    /// A recipients limit counts every address, and a send with more addresses than the limit
    /// is over it alone.
    #[test]
    fn a_recipients_limit_counts_each_address() {
        let accounts = Accounts::new();
        let now = accounts.epoch;
        let limits = limits(vec![limit(
            Counted::Recipients,
            Period::Minute,
            5,
            "recipients_per_minute",
        )]);
        assert_eq!(
            over_alone(&limits, 6).map(|limit| limit.key),
            Some("recipients_per_minute")
        );
        assert_eq!(over_alone(&limits, 5), None);
        assert_eq!(accounts.take(ACCOUNT, &limits, 3, now), Take::Taken);
        assert!(matches!(
            accounts.take(ACCOUNT, &limits, 3, now),
            Take::Full { .. }
        ));
        assert_eq!(accounts.take(ACCOUNT, &limits, 2, now), Take::Taken);
        assert!(matches!(
            accounts.take(ACCOUNT, &limits, 1, now),
            Take::Full { .. }
        ));
    }

    /// Two blocks with one `host` and `user` are one account, so their sends share one count.
    /// A block with no `user` is counted by its `from`.
    #[test]
    fn two_blocks_on_one_account_share_one_count() {
        let office = key("smtp.example.com", Some("app"), "office@example.com");
        let shop = key("smtp.example.com", Some("app"), "shop@example.com");
        assert_eq!(office, shop);
        assert_ne!(
            key("smtp.example.com", None, "office@example.com"),
            key("smtp.example.com", None, "shop@example.com")
        );
        assert_ne!(
            office,
            key("smtp.example.com", Some("other"), "office@example.com")
        );

        let accounts = Accounts::new();
        let now = accounts.epoch;
        let limits = limits(vec![limit(
            Counted::Messages,
            Period::Minute,
            2,
            "messages_per_minute",
        )]);
        assert_eq!(accounts.take(&office, &limits, 1, now), Take::Taken);
        assert_eq!(accounts.take(&shop, &limits, 1, now), Take::Taken);
        assert!(matches!(
            accounts.take(&office, &limits, 1, now),
            Take::Full { .. }
        ));
    }

    /// Threads take and free connections of one account at once, and no more than the cap are
    /// ever open together.
    #[test]
    fn the_connection_count_holds_across_cores() {
        let accounts = Arc::new(Accounts::new());
        let open = Arc::new(AtomicU32::new(0));
        let most = Arc::new(AtomicU32::new(0));
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let accounts = Arc::clone(&accounts);
                let open = Arc::clone(&open);
                let most = Arc::clone(&most);
                std::thread::spawn(move || {
                    let mut got = 0;
                    for _ in 0..2000 {
                        if let Some(connection) = accounts.connect(ACCOUNT, 3) {
                            let now = open.fetch_add(1, Ordering::SeqCst) + 1;
                            most.fetch_max(now, Ordering::SeqCst);
                            open.fetch_sub(1, Ordering::SeqCst);
                            drop(connection);
                            got += 1;
                        }
                        std::thread::yield_now();
                    }
                    got
                })
            })
            .collect();
        let got: u32 = threads
            .into_iter()
            .map(|thread| thread.join().expect("the thread ends"))
            .sum();
        assert!(got > 0);
        assert!(most.load(Ordering::SeqCst) <= 3, "{most:?}");
        assert_eq!(accounts.open(ACCOUNT), 0);
    }

    /// With no limits table, an account keeps at most four connections, and a fifth is given
    /// once one closes.
    #[test]
    fn an_account_with_no_limits_keeps_four_connections_per_process() {
        let accounts = Arc::new(Accounts::new());
        let cap = Limits::default().connections;
        assert_eq!(cap, 4);
        let held: Vec<_> = (0..4)
            .map(|_| accounts.connect(ACCOUNT, cap).expect("a free place"))
            .collect();
        assert!(accounts.connect(ACCOUNT, cap).is_none());
        assert_eq!(
            accounts.take(ACCOUNT, &Limits::default(), 100, accounts.epoch),
            Take::Taken
        );
        drop(held);
        assert_eq!(accounts.open(ACCOUNT), 0);
        assert!(accounts.connect(ACCOUNT, cap).is_some());
    }
}
