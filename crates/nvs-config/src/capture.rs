//! The captures a developer armed on this server, and the one atomic read a request pays for them
//! (`rule:testing/a-capture-is-armed-for-a-window`).
//!
//! **Only the server's reload endpoint arms one.** `nvs debug` receives the arm from a connection
//! with a listed key and sends it on the endpoint in `run/`, which only the server's account
//! reaches. [`arm`] checks it against the [`Ceiling`] `[debug.remote]` writes, and [`disarm`] and
//! [`end_keys_not_in`] end one early. Nothing a request sends reaches either.
//!
//! **A request reads one atomic number while nothing is armed.** [`GENERATION`] changes with every
//! arm and every end. Each thread keeps the list it last read with its generation, so a request
//! whose thread is current reads the number, finds the list empty and goes on. A changed number
//! makes the thread read the armed list once, under its lock.
//!
//! **What matches where.** A capture's [`Scope`] is checked where a request knows what it names:
//! `everything`, a header and a share of requests at the door ([`at_door`]), a route once its
//! pattern matched ([`at_route`]), a session once the program reads it ([`for_session`]), and a
//! named point when the program reaches it ([`at_point`]). The first capture that matches gives the
//! request its [`Grant`], and a request keeps the first grant it gets. There is no user scope,
//! because the runtime never learns who is signed in: a session or a point covers one user.
//!
//! **It ends on its own:** at its end time, at its count, at a disarm, and at a reload that removes
//! its key. A restart ends every capture, because none is persisted. Each end is kept in a short
//! list ([`take_ended`]) so the service logs it with its reason.
//!
//! **What it spends:** with nothing armed, one atomic load per request and one thread-local
//! comparison. Per armed capture, one shared entry of its scope and key, a few per server. Per
//! thread, one shared pointer to the list it last read. At most [`ENDED_MAX`] ended entries wait
//! for the service.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::tree::DebugRemote;
use crate::value::{Quantity, Unit};

/// Changes with every arm and every end. `0` until the first arm.
pub static GENERATION: AtomicU64 = AtomicU64::new(0);

/// The most ended captures kept for the service before the oldest is dropped.
pub const ENDED_MAX: usize = 64;

/// What a capture records, a subset of `[debug.remote] allow`
/// ([`crate::debug_remote::ALLOW`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Keeps(u8);

impl Keeps {
    /// The request's line: its method, path, status and timing.
    pub const REQUESTS: Self = Self(1);
    /// The request's and the response's headers, the credential headers replaced.
    pub const HEADERS: Self = Self(1 << 1);
    /// The request's and the response's bodies, the credential fields replaced.
    pub const BODIES: Self = Self(1 << 2);
    /// The values `Core\Debug::dump` was given.
    pub const DUMPS: Self = Self(1 << 3);
    /// The database queries the request ran.
    pub const QUERIES: Self = Self(1 << 4);

    const NAMED: [(&'static str, Self); 5] = [
        ("requests", Self::REQUESTS),
        ("headers", Self::HEADERS),
        ("bodies", Self::BODIES),
        ("dumps", Self::DUMPS),
        ("queries", Self::QUERIES),
    ];

    /// The set `names` lists.
    ///
    /// # Errors
    ///
    /// The first name that is not one of [`crate::debug_remote::ALLOW`].
    pub fn of<S: AsRef<str>>(names: &[S]) -> Result<Self, String> {
        let mut keeps = Self::default();
        for name in names {
            let name = name.as_ref();
            let Some((_, one)) = Self::NAMED.iter().find(|(known, _)| *known == name) else {
                return Err(format!(
                    "`{name}` is not something a capture records. The names are `requests`, \
                     `headers`, `bodies`, `dumps` and `queries`"
                ));
            };
            keeps.0 |= one.0;
        }
        Ok(keeps)
    }

    /// Whether every name in `other` is in this set.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// The names in this set, in [`crate::debug_remote::ALLOW`]'s order.
    #[must_use]
    pub fn names(self) -> Vec<&'static str> {
        Self::NAMED
            .iter()
            .filter(|(_, one)| self.contains(*one))
            .map(|(name, _)| *name)
            .collect()
    }
}

/// What `[debug.remote]` lets a capture record, and for how long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ceiling {
    /// `allow`.
    pub allow: Keeps,
    /// `max_window`.
    pub max_window: Duration,
}

impl Ceiling {
    /// The ceiling `remote` writes, each key it leaves out at its default. A value the
    /// configuration check would refuse never reaches here.
    #[must_use]
    pub fn of(remote: &DebugRemote) -> Self {
        let allow = remote.allow.as_ref().map_or_else(
            || Keeps::of(crate::defaults::DEBUG_REMOTE_ALLOW),
            |names| Keeps::of(names.as_slice()),
        );
        let max_window = remote
            .max_window
            .as_ref()
            .and_then(|window| {
                match Quantity::parse("debug.remote.max_window", Unit::Duration, window) {
                    Ok(Quantity::Nanos(nanos)) if nanos > 0 => Some(Duration::from_nanos(nanos)),
                    _ => None,
                }
            })
            .unwrap_or(crate::defaults::DEBUG_REMOTE_MAX_WINDOW);
        Self {
            allow: allow.unwrap_or_default(),
            max_window,
        }
    }
}

/// Which requests a capture records.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Scope {
    /// Every request.
    Everything,
    /// The requests whose matched route has this pattern, such as `/users/{id}`.
    Route {
        /// The route's pattern as the routes file writes it.
        pattern: String,
    },
    /// The requests of one session.
    Session {
        /// The session's id.
        id: String,
    },

    /// The requests that send this header with this value. The name is compared without case.
    Header {
        /// The header's name.
        name: String,
        /// Its value, compared exactly.
        value: String,
    },
    /// This share of requests, in percent: every request whose turn falls inside it.
    Share {
        /// From 1 to 100.
        percent: u8,
    },
    /// The requests that reach `Core\Debug::recordIfArmed` with this name.
    Point {
        /// The point's name.
        name: String,
    },
}

impl Scope {
    /// The scope as the log writes it, such as `route /users/{id}`.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Everything => "everything".to_owned(),
            Self::Route { pattern } => format!("route {pattern}"),
            Self::Session { id } => format!("session {id}"),

            Self::Header { name, value } => format!("header {name}: {value}"),
            Self::Share { percent } => format!("{percent}% of requests"),
            Self::Point { name } => format!("point {name}"),
        }
    }
}

/// One arm as the endpoint's `capture 1` line sends it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Arm {
    /// The name of the key that armed it, which every record of it names.
    pub key: String,
    /// Which requests it records.
    pub scope: Scope,
    /// What it records, names from [`crate::debug_remote::ALLOW`].
    pub records: Vec<String>,
    /// How long it stays armed, in seconds.
    pub seconds: u64,
    /// The most requests it records, where it has a limit.
    #[serde(default)]
    pub count: Option<u64>,
}

/// Why an arm was refused: the `[debug.remote]` key that limits it, or none for an arm that is
/// wrong in itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    /// `allow` or `max_window`, or `None`.
    pub limit: Option<&'static str>,
    /// What is wrong, for the developer.
    pub message: String,
}

/// What a matched request carries: the capture's id and what it records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grant {
    /// The capture's id, which the request's record names.
    pub id: u64,
    /// What the request records.
    pub keeps: Keeps,
}

/// Why a capture ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// Its window passed.
    Window,
    /// It recorded its count of requests.
    Count,
    /// A developer disarmed it.
    Disarm,
    /// A reload removed the key that armed it.
    KeyRemoved,
}

impl End {
    /// The reason as the log and the endpoint write it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Window => "window",
            Self::Count => "count",
            Self::Disarm => "disarm",
            Self::KeyRemoved => "key_removed",
        }
    }
}

/// One armed capture.
#[derive(Debug)]
pub struct Armed {
    /// Its id, unique in this process.
    pub id: u64,
    /// The name of the key that armed it.
    pub key: String,
    /// Which requests it records.
    pub scope: Scope,
    /// What it records.
    pub keeps: Keeps,
    /// When it ends.
    pub ends: Instant,
    /// The requests it may still record, where it has a count. Taken with a compare and swap.
    remaining: Option<AtomicU64>,
    /// The turn a share of requests counts.
    turn: AtomicU64,
}

impl Armed {
    /// The requests it may still record, or `None` where it has no count.
    #[must_use]
    pub fn remaining(&self) -> Option<u64> {
        self.remaining
            .as_ref()
            .map(|left| left.load(Ordering::Acquire))
    }
}

/// One ended capture, kept until the service takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ended {
    /// Its id.
    pub id: u64,
    /// The name of the key that armed it.
    pub key: String,
    /// Its scope, described.
    pub scope: String,
    /// Why it ended.
    pub end: End,
}

/// The armed list, the ended list and the next id.
struct Table {
    armed: Arc<[Arc<Armed>]>,
    ended: VecDeque<Ended>,
    next_id: u64,
}

static TABLE: LazyLock<Mutex<Table>> = LazyLock::new(|| {
    Mutex::new(Table {
        armed: Vec::new().into(),
        ended: VecDeque::new(),
        next_id: 1,
    })
});

thread_local! {
    /// The generation this thread last read, and the list it read then. `None` is the empty list
    /// of generation 0, so a thread that never read a capture allocates nothing here. Otherwise a
    /// serving core's first request makes this list, and the resting live heap moves with which
    /// cores served (`rule:programs/memory-comes-back-to-its-baseline`).
    static SEEN: RefCell<(u64, Option<ArmedList>)> = const { RefCell::new((0, None)) };
}

/// The captures armed at one generation, shared by every thread that read it.
type ArmedList = Arc<[Arc<Armed>]>;

fn table() -> std::sync::MutexGuard<'static, Table> {
    TABLE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Arms `arm` under `ceiling` from `now`, and returns its id.
///
/// # Errors
///
/// A [`Refused`] naming `allow` for a record outside it, `max_window` for a window past it, and
/// no key for a window of 0, a count of 0 or a share outside 1 to 100.
pub fn arm(arm: Arm, ceiling: Ceiling, now: Instant) -> Result<u64, Refused> {
    let wrong = |message: &str| Refused {
        limit: None,
        message: message.to_owned(),
    };
    let keeps = Keeps::of(&arm.records).map_err(|message| wrong(&message))?;
    if keeps == Keeps::default() {
        return Err(wrong(
            "a capture records at least one thing, such as `requests`",
        ));
    }
    if let Some(outside) = keeps
        .names()
        .into_iter()
        .find(|name| !ceiling.allow.names().contains(name))
    {
        return Err(Refused {
            limit: Some("allow"),
            message: format!(
                "this server's `[debug.remote] allow` does not list `{outside}`, so a capture \
                 cannot record it"
            ),
        });
    }
    if arm.seconds == 0 {
        return Err(wrong("a capture's window is at least one second"));
    }
    let window = Duration::from_secs(arm.seconds);
    if window > ceiling.max_window {
        return Err(Refused {
            limit: Some("max_window"),
            message: format!(
                "this server's `[debug.remote] max_window` is {} seconds, and the capture asks \
                 for {}",
                ceiling.max_window.as_secs(),
                arm.seconds
            ),
        });
    }
    if arm.count == Some(0) {
        return Err(wrong("a capture's count is at least 1"));
    }
    if let Scope::Share { percent } = arm.scope
        && !(1..=100).contains(&percent)
    {
        return Err(wrong("a share of requests is from 1 to 100 percent"));
    }
    let mut table = table();
    let id = table.next_id;
    table.next_id += 1;
    let armed = Arc::new(Armed {
        id,
        key: arm.key,
        scope: arm.scope,
        keeps,
        ends: now + window,
        remaining: arm.count.map(AtomicU64::new),
        turn: AtomicU64::new(0),
    });
    let mut list = table.armed.to_vec();
    list.push(armed);
    table.armed = list.into();
    GENERATION.fetch_add(1, Ordering::AcqRel);
    Ok(id)
}

/// Ends the capture `id`. Returns whether it was armed.
pub fn disarm(id: u64) -> bool {
    end_where(|armed| (armed.id == id).then_some(End::Disarm)) > 0
}

/// Ends every capture whose key `listed` does not list, as a reload that removed a key does.
/// Returns how many ended.
pub fn end_keys_not_in(listed: impl Fn(&str) -> bool) -> usize {
    end_where(|armed| (!listed(&armed.key)).then_some(End::KeyRemoved))
}

/// Ends every capture whose window passed at `now`. Returns how many ended.
pub fn end_passed(now: Instant) -> usize {
    end_where(|armed| (armed.ends <= now).then_some(End::Window))
}

/// Removes each capture `ends` names a reason for, keeps it on the ended list, and changes the
/// generation where one ended.
fn end_where(ends: impl Fn(&Armed) -> Option<End>) -> usize {
    let mut table = table();
    let mut kept = Vec::with_capacity(table.armed.len());
    let mut gone = Vec::new();
    for armed in table.armed.iter() {
        match ends(armed) {
            Some(end) => gone.push(Ended {
                id: armed.id,
                key: armed.key.clone(),
                scope: armed.scope.describe(),
                end,
            }),
            None => kept.push(Arc::clone(armed)),
        }
    }
    let count = gone.len();
    if count > 0 {
        table.armed = kept.into();
        for ended in gone {
            if table.ended.len() == ENDED_MAX {
                table.ended.pop_front();
            }
            table.ended.push_back(ended);
        }
        GENERATION.fetch_add(1, Ordering::AcqRel);
    }
    count
}

/// The captures armed now, at `now`, after ending every one whose window passed.
#[must_use]
pub fn armed(now: Instant) -> Arc<[Arc<Armed>]> {
    end_passed(now);
    Arc::clone(&table().armed)
}

/// Takes every ended capture the service has not taken yet, the oldest first.
#[must_use]
pub fn take_ended() -> Vec<Ended> {
    table().ended.drain(..).collect()
}

/// The list this thread reads, read again only when [`GENERATION`] changed.
fn current() -> Option<Arc<[Arc<Armed>]>> {
    let generation = GENERATION.load(Ordering::Acquire);
    SEEN.with_borrow_mut(|(seen, list)| {
        if *seen != generation {
            *list = Some(Arc::clone(&table().armed));
            *seen = generation;
        }
        list.as_ref()
            .filter(|list| !list.is_empty())
            .map(Arc::clone)
    })
}

/// Whether any capture is armed: the one read a request pays while none is, before it reads the
/// clock for [`at_door`].
#[must_use]
pub fn any_armed() -> bool {
    current().is_some()
}

/// The grant of the first capture `matches` accepts, its count taken. A capture past its window is
/// ended and skipped, and one that took its last request is ended.
fn first(now: Instant, matches: impl Fn(&Scope) -> bool) -> Option<Grant> {
    let list = current()?;
    for armed in list.iter() {
        if armed.ends <= now {
            end_passed(now);
            continue;
        }
        if !matches(&armed.scope) {
            continue;
        }
        if let Scope::Share { percent } = armed.scope {
            let turn = armed.turn.fetch_add(1, Ordering::Relaxed) % 100;
            if turn >= u64::from(percent) {
                continue;
            }
        }
        if let Some(left) = &armed.remaining {
            let taken = left.try_update(Ordering::AcqRel, Ordering::Acquire, |left| {
                left.checked_sub(1)
            });
            match taken {
                Err(_) => continue,
                Ok(1) => {
                    end_where(|other| (other.id == armed.id).then_some(End::Count));
                }
                Ok(_) => {}
            }
        }
        return Some(Grant {
            id: armed.id,
            keeps: armed.keeps,
        });
    }
    None
}

/// The grant of a request at the door: a capture of `everything`, of a header `header` returns
/// with its value, or of a share whose turn this request is.
#[must_use]
pub fn at_door<'h>(now: Instant, header: impl Fn(&str) -> Option<&'h [u8]>) -> Option<Grant> {
    first(now, |scope| match scope {
        Scope::Everything | Scope::Share { .. } => true,
        Scope::Header { name, value } => header(name) == Some(value.as_bytes()),
        _ => false,
    })
}

/// The grant of a request whose matched route has `pattern`.
#[must_use]
pub fn at_route(now: Instant, pattern: &str) -> Option<Grant> {
    first(
        now,
        |scope| matches!(scope, Scope::Route { pattern: armed } if armed == pattern),
    )
}

/// The grant of a request of the session `id`.
#[must_use]
pub fn for_session(now: Instant, id: &str) -> Option<Grant> {
    first(
        now,
        |scope| matches!(scope, Scope::Session { id: armed } if armed == id),
    )
}

/// The grant of a request that reached the point `name`.
#[must_use]
pub fn at_point(now: Instant, name: &str) -> Option<Grant> {
    first(
        now,
        |scope| matches!(scope, Scope::Point { name: armed } if armed == name),
    )
}

/// Ends every capture, for a test that arms its own.
#[doc(hidden)]
pub fn end_all_for_test() {
    end_where(|_| Some(End::Disarm));
    table().ended.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The table is one per process, so the tests that arm run one at a time.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    fn ceiling(allow: &[&str], minutes: u64) -> Ceiling {
        Ceiling {
            allow: Keeps::of(allow).unwrap_or_default(),
            max_window: Duration::from_secs(minutes * 60),
        }
    }

    fn arming(scope: Scope, records: &[&str], seconds: u64, count: Option<u64>) -> Arm {
        Arm {
            key: "ana".to_owned(),
            scope,
            records: records.iter().map(|name| (*name).to_owned()).collect(),
            seconds,
            count,
        }
    }

    #[test]
    fn capture_window_an_arm_past_the_ceiling_names_the_key_that_limits_it() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
        end_all_for_test();
        let now = Instant::now();
        let limits = ceiling(&["requests", "queries"], 15);
        let bodies = arm(
            arming(Scope::Everything, &["requests", "bodies"], 60, None),
            limits,
            now,
        );
        assert_eq!(bodies.map_err(|refused| refused.limit), Err(Some("allow")));
        let long = arm(
            arming(Scope::Everything, &["requests"], 16 * 60, None),
            limits,
            now,
        );
        assert_eq!(
            long.map_err(|refused| refused.limit),
            Err(Some("max_window"))
        );
        let unknown = arm(
            arming(Scope::Everything, &["cookies"], 60, None),
            limits,
            now,
        );
        assert_eq!(unknown.map_err(|refused| refused.limit), Err(None));
        let share = arm(
            arming(Scope::Share { percent: 0 }, &["requests"], 60, None),
            limits,
            now,
        );
        assert_eq!(share.map_err(|refused| refused.limit), Err(None));
        assert!(
            at_door(now, |_| None).is_none(),
            "nothing refused was armed"
        );
    }

    #[test]
    fn capture_window_a_capture_matches_its_scope_and_ends_at_its_window() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
        end_all_for_test();
        let now = Instant::now();
        let limits = ceiling(&["requests", "headers", "bodies"], 15);
        let id = arm(
            arming(
                Scope::Header {
                    name: "x-debug-me".to_owned(),
                    value: "1".to_owned(),
                },
                &["requests", "headers"],
                60,
                None,
            ),
            limits,
            now,
        )
        .expect("inside the ceiling");
        let sent = |name: &str| (name == "x-debug-me").then_some(&b"1"[..]);
        let grant = at_door(now, sent).expect("the header matches");
        assert_eq!(grant.id, id);
        assert!(grant.keeps.contains(Keeps::HEADERS));
        assert!(!grant.keeps.contains(Keeps::BODIES));
        assert!(
            at_door(now, |_| None).is_none(),
            "a request without the header"
        );
        assert!(at_route(now, "/users/{id}").is_none(), "another scope");
        let later = now + Duration::from_secs(61);
        assert!(at_door(later, sent).is_none(), "the window passed");
        let ended = take_ended();
        assert_eq!(ended.len(), 1);
        assert_eq!((ended[0].id, ended[0].end), (id, End::Window));
    }

    #[test]
    fn capture_window_a_capture_ends_at_its_count_and_at_a_disarm() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
        end_all_for_test();
        let now = Instant::now();
        let limits = ceiling(&["requests"], 15);
        let point = || Scope::Point {
            name: "checkout".to_owned(),
        };
        let counted = arm(arming(point(), &["requests"], 60, Some(2)), limits, now).expect("armed");
        assert!(at_point(now, "cart").is_none(), "another point");
        assert_eq!(
            at_point(now, "checkout").map(|grant| grant.id),
            Some(counted)
        );
        assert_eq!(
            at_point(now, "checkout").map(|grant| grant.id),
            Some(counted)
        );
        assert!(at_point(now, "checkout").is_none(), "its count is used up");
        let route = arm(
            arming(
                Scope::Route {
                    pattern: "/users/{id}".to_owned(),
                },
                &["requests"],
                60,
                None,
            ),
            limits,
            now,
        )
        .expect("armed");
        assert!(at_route(now, "/users/{id}").is_some());
        assert!(disarm(route));
        assert!(!disarm(route), "it was disarmed already");
        assert!(at_route(now, "/users/{id}").is_none());
        let ends: Vec<_> = take_ended().into_iter().map(|ended| ended.end).collect();
        assert_eq!(ends, [End::Count, End::Disarm]);
    }

    #[test]
    fn capture_window_a_share_records_its_percent_and_a_removed_key_ends_it() {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
        end_all_for_test();
        let now = Instant::now();
        let limits = ceiling(&["requests"], 15);
        arm(
            arming(Scope::Share { percent: 25 }, &["requests"], 60, None),
            limits,
            now,
        )
        .expect("armed");
        let recorded = (0..100)
            .filter(|_| at_door(now, |_| None).is_some())
            .count();
        assert_eq!(recorded, 25);
        assert_eq!(end_keys_not_in(|key| key == "ben"), 1);
        assert!(at_door(now, |_| None).is_none());
        assert_eq!(take_ended()[0].end, End::KeyRemoved);
    }

    #[test]
    fn capture_window_the_ceiling_reads_its_defaults() {
        let unset = Ceiling::of(&DebugRemote::default());
        assert_eq!(unset.allow, Keeps::REQUESTS.with(Keeps::QUERIES));
        assert_eq!(unset.max_window, Duration::from_secs(15 * 60));
    }

    impl Keeps {
        const fn with(self, other: Self) -> Self {
            Self(self.0 | other.0)
        }
    }
}
