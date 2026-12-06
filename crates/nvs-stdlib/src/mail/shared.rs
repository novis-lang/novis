//! A mail account's `[mail.<name>.limits]`, its written connection cap and its pause, counted in
//! `[cache.shared]` so that every server of the deployment keeps to one count.
//!
//! **One script, one key per account.** [`SCRIPT`] runs on the store's clock and does one of four
//! things a call names: `take` reads the pause, checks every limit and takes the send's places;
//! `connect` takes a connection lease under the cap; `release` ends a lease; `pause` sets the
//! pause. Everything an account has is one hash, so each step is atomic without a second key
//! (`crate::cache::redis::Connection::eval` sends one key, always). The windows count exactly as
//! [`super::account`]'s do: 60 slices a window, 61 counters, early but never over.
//!
//! **A lease ends with its session, or by itself.** A lease is an id and an end time in the hash,
//! and every `connect` first forgets the leases whose end has passed. The end is the pool's
//! `lifetime` plus the block's `timeout`, so the connections of a process that crashed free
//! themselves. A [`super::account::Connection`] dropped on a core does no I/O in `Drop`, because a
//! drop inside the runtime's pool must not park: it queues its lease in [`RELEASED`], and the next
//! store call of that core sends the release first ([`drain`]). Until then, or until the lease
//! ends, the connection counts.
//!
//! **The key holds no name.** It is [`PREFIX`] and the SHA-256 of the application and the account,
//! so a store shared by two applications keeps two counts, and nobody reading the store sees a
//! user name or a host.
//!
//! **What it spends:** one store round trip per send, and one more per connection a send opens.
//! In the store, one hash per account the configuration names, with 61 fields for every limit,
//! one for the pause and one for the open leases. Each hash expires once its longest window, its
//! pause and its leases are over. In the process, one queued release per connection closed since
//! the core's last store call.

use std::cell::RefCell;
use std::time::Duration;

use nvs_config::mail::{Counted, Limit, Limits};
use sha2::{Digest as _, Sha256};

use crate::cache::redis::{Connection, Replay};

/// Where every account's hash lives, away from every entry a program wrote.
const PREFIX: &str = "nvs:mail:";

/// The whole store side, atomic because the store runs a script as one step.
///
/// `ARGV[1]` names the step. Each answers three integers:
///
/// - `take`, then the number of limits, then four values per limit: its id, its length in
///   microseconds, the amount the send counts, and the most it allows. `{0, 0, 0}` when the
///   places are taken, `{1, wait, n}` when limit `n` (from 1) is the latest to free and has room
///   `wait` microseconds from now, `{2, wait, 0}` when the account is paused for `wait` more.
/// - `connect`, the cap, the lease id and the lease's length in milliseconds. `{0, 0, open}` when
///   the account has `open` leases and that is the cap, `{1, 0, open}` when the lease is taken.
/// - `release` and the lease id: `{1, 0, open}`.
/// - `pause` and its length in microseconds: `{1, left, 0}`, where a longer pause already set
///   stays.
///
/// A number written into a string is never larger than a millisecond count of the epoch, which
/// Lua's `tostring` writes exactly. A microsecond instant is only ever passed to `HSET` as a
/// number, which the store writes exactly.
pub(super) const SCRIPT: &str = "\
if redis.replicate_commands then redis.replicate_commands() end
local key = KEYS[1]
local clock = redis.call('TIME')
local now = tonumber(clock[1]) * 1000000 + tonumber(clock[2])
local function keep(us)
  local ms = math.ceil(us / 1000) + 1
  if redis.call('PTTL', key) < ms then redis.call('PEXPIRE', key, ms) end
end
local function slot(id, held, index)
  if held then
    local at, count = string.match(held, '^(%d+):(%d+)$')
    if tonumber(at) == index then return tonumber(count) end
  end
  return 0
end
local op = ARGV[1]
if op == 'take' then
  local paused = tonumber(redis.call('HGET', key, 'p')) or 0
  if now < paused then return {2, paused - now, 0} end
  local limits = tonumber(ARGV[2])
  local latest, which, longest = now, 0, 0
  for i = 0, limits - 1 do
    local id = ARGV[3 + i * 4]
    local length = tonumber(ARGV[4 + i * 4])
    local n = tonumber(ARGV[5 + i * 4])
    local most = tonumber(ARGV[6 + i * 4])
    if length > longest then longest = length end
    local slice = math.ceil(length / 60)
    local first = math.floor(math.max(now - length, 0) / slice)
    local last = math.floor(now / slice)
    local fields = {}
    for index = first, last do fields[#fields + 1] = id .. ':' .. (index % 61) end
    local held = redis.call('HMGET', key, unpack(fields))
    local counts, total = {}, 0
    for j = 1, #fields do
      counts[j] = slot(id, held[j], first + j - 1)
      total = total + counts[j]
    end
    if total + n > most then
      local at = now + length
      local left = total
      for j = 1, #counts do
        left = left - counts[j]
        if left + n <= most then
          at = (first + j) * slice + length
          break
        end
      end
      if at > latest then
        latest = at
        which = i + 1
      end
    end
  end
  if which > 0 then return {1, latest - now, which} end
  for i = 0, limits - 1 do
    local id = ARGV[3 + i * 4]
    local length = tonumber(ARGV[4 + i * 4])
    local n = tonumber(ARGV[5 + i * 4])
    local last = math.floor(now / math.ceil(length / 60))
    local field = id .. ':' .. (last % 61)
    local count = slot(id, redis.call('HGET', key, field), last)
    redis.call('HSET', key, field, last .. ':' .. (count + n))
  end
  if limits > 0 then keep(longest + math.ceil(longest / 60)) end
  return {0, 0, 0}
elseif op == 'connect' or op == 'release' then
  local ms = math.floor(now / 1000)
  local kept, open = '', 0
  local held = redis.call('HGET', key, 'c')
  if held then
    for id, ends in string.gmatch(held, '([^,=]+)=(%d+)') do
      if tonumber(ends) > ms and id ~= ARGV[3] and (op == 'connect' or id ~= ARGV[2]) then
        kept = kept .. id .. '=' .. ends .. ','
        open = open + 1
      end
    end
  end
  local taken, lease = 1, 0
  if op == 'connect' then
    if open >= tonumber(ARGV[2]) then
      taken = 0
    else
      lease = tonumber(ARGV[4])
      kept = kept .. ARGV[3] .. '=' .. (ms + lease) .. ','
      open = open + 1
    end
  end
  if kept == '' then redis.call('HDEL', key, 'c') else redis.call('HSET', key, 'c', kept) end
  if lease > 0 then keep(lease * 1000) end
  return {taken, 0, open}
elseif op == 'pause' then
  local ends = now + tonumber(ARGV[2])
  local held = tonumber(redis.call('HGET', key, 'p')) or 0
  if ends > held then
    redis.call('HSET', key, 'p', ends)
    keep(ends - now)
  else
    ends = held
  end
  return {1, ends - now, 0}
end
return redis.error_reply('unknown step')
";

/// The store key of `account` in `app`: [`PREFIX`] and the SHA-256 of both, in hex.
pub(super) fn key(app: &[u8], account: &str) -> Vec<u8> {
    let mut digest = Sha256::new();
    digest.update(app);
    digest.update([0]);
    digest.update(account.as_bytes());
    let mut key = PREFIX.as_bytes().to_vec();
    key.extend_from_slice(
        data_encoding::HEXLOWER
            .encode(&digest.finalize())
            .as_bytes(),
    );
    key
}

/// What [`take`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Answer {
    /// Every limit had room, and the send's places are taken.
    Taken,
    /// A limit is full. It has room after `wait`, and `limit` is the latest to free.
    Full { wait: Duration, limit: Limit },
    /// The account is paused for `left` more.
    Paused { left: Duration },
}

/// The id a window is kept under in the hash: what it counts and its length.
fn window_id(limit: &Limit) -> String {
    let counted = match limit.counted {
        Counted::Messages => 'm',
        Counted::Recipients => 'r',
    };
    format!("{counted}{}", limit.period.length().as_secs())
}

fn micros(duration: Duration) -> String {
    duration.as_micros().to_string()
}

fn wait_of(micros: i64) -> Duration {
    Duration::from_micros(u64::try_from(micros).unwrap_or(0))
}

/// Reads the pause, and takes one message and `recipients` addresses from every window of
/// `limits`, when each has room. Otherwise takes nothing.
///
/// # Errors
///
/// The store's error, or a reply that is not one [`SCRIPT`] gives.
pub(super) fn take(
    open: &mut Connection,
    key: &[u8],
    limits: &Limits,
    recipients: u64,
) -> Result<Answer, String> {
    let mut argv = vec!["take".to_owned(), limits.windows.len().to_string()];
    for limit in &limits.windows {
        let n = match limit.counted {
            Counted::Messages => 1,
            Counted::Recipients => recipients,
        };
        argv.extend([
            window_id(limit),
            micros(limit.period.length()),
            n.to_string(),
            limit.most.to_string(),
        ]);
    }
    let reply = eval(open, key, &argv, Replay::OnlyIfUnsent)?;
    match reply {
        [0, _, _] => Ok(Answer::Taken),
        [1, wait, which] => {
            let limit = usize::try_from(which - 1)
                .ok()
                .and_then(|index| limits.windows.get(index))
                .ok_or_else(|| format!("the store named limit {which}, which this send has not"))?;
            Ok(Answer::Full {
                wait: wait_of(wait),
                limit: *limit,
            })
        }
        [2, left, _] => Ok(Answer::Paused {
            left: wait_of(left),
        }),
        other => Err(format!("the store answered {other:?} to the mail count")),
    }
}

/// Takes a lease `id` for one more connection of the account, for `length`, when it has fewer than
/// `cap` open. Answers whether it was taken.
///
/// # Errors
///
/// As [`take`].
pub(super) fn connect(
    open: &mut Connection,
    key: &[u8],
    cap: u32,
    id: &str,
    length: Duration,
) -> Result<bool, String> {
    let argv = [
        "connect".to_owned(),
        cap.to_string(),
        id.to_owned(),
        length.as_millis().max(1).to_string(),
    ];
    let [taken, _, _] = eval(open, key, &argv, Replay::OnlyIfUnsent)?;
    Ok(taken == 1)
}

/// Ends lease `id`. A lease already ended is no error.
///
/// # Errors
///
/// As [`take`].
pub(super) fn release(open: &mut Connection, key: &[u8], id: &str) -> Result<(), String> {
    eval(
        open,
        key,
        &["release".to_owned(), id.to_owned()],
        Replay::Idempotent,
    )
    .map(drop)
}

/// Pauses every send of the account for `length`, unless a longer pause is already set. Answers
/// the pause left.
///
/// # Errors
///
/// As [`take`].
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the throttle reply that sets a pause is the next stage of the same goal"
    )
)]
pub(super) fn pause(
    open: &mut Connection,
    key: &[u8],
    length: Duration,
) -> Result<Duration, String> {
    let [_, left, _] = eval(
        open,
        key,
        &["pause".to_owned(), micros(length)],
        Replay::Idempotent,
    )?;
    Ok(wait_of(left))
}

fn eval(
    open: &mut Connection,
    key: &[u8],
    argv: &[String],
    replay: Replay,
) -> Result<[i64; 3], String> {
    let argv: Vec<&[u8]> = argv.iter().map(String::as_bytes).collect();
    let reply = open.eval(SCRIPT, key, &argv, replay)?;
    <[i64; 3]>::try_from(reply.as_slice())
        .map_err(|_| format!("the store answered {reply:?} to the mail count"))
}

/// A new lease id: 64 random bits in hex, so two processes never share one.
pub(super) fn lease_id() -> String {
    use ring::rand::SecureRandom as _;
    let mut bytes = [0_u8; 8];
    // A failed draw keeps the zeroes and the process id still tells two processes apart.
    let _ = ring::rand::SystemRandom::new().fill(&mut bytes);
    format!(
        "{}-{}",
        std::process::id(),
        data_encoding::HEXLOWER.encode(&bytes)
    )
}

thread_local! {
    /// The leases of connections this core closed and has not yet ended in the store: the
    /// account's key and the lease id. At most one per connection the core had open.
    static RELEASED: RefCell<Vec<(Vec<u8>, String)>> = const { RefCell::new(Vec::new()) };
}

/// Queues the end of lease `id` for this core's next store call.
pub(super) fn released(key: Vec<u8>, id: String) {
    // A thread that is ending has no next store call, and the lease ends by itself.
    let _ = RELEASED.try_with(|queued| {
        if let Ok(mut queued) = queued.try_borrow_mut() {
            queued.push((key, id));
        }
    });
}

/// Ends every lease this core queued. A lease the store did not end stays queued for the next
/// call, unless the store is gone, when it ends by itself.
pub(super) fn drain(open: &mut Connection) {
    let queued = RELEASED.with_borrow_mut(std::mem::take);
    for (key, id) in queued {
        if release(open, &key, &id).is_err() {
            break;
        }
    }
}

#[cfg(test)]
mod mail_limits_shared {
    use std::net::{Ipv4Addr, SocketAddr};
    use std::time::Instant;

    use nvs_config::mail::Period;

    use super::*;
    use crate::cache::redis::tests::{REDIS, STORE_WAIT};
    use crate::cache::{Dial, Target};

    /// A client of the store at `port`, as one server process has.
    fn process(port: u16, wait: Duration) -> Connection {
        Connection::new(
            Dial::configured(
                Target::Tcp(SocketAddr::from((Ipv4Addr::LOCALHOST, port))),
                None,
                None,
                nvs_host::tls::CallPolicy::default(),
            ),
            wait,
        )
    }

    /// Two clients of the real store, as two server processes, and a key no other run holds, or
    /// `None` when no store answers. A semantics test of a script needs the store that runs it,
    /// so a machine with no store skips and says so, as the lease cases in `cache::redis` do.
    #[allow(clippy::print_stderr)]
    fn two_processes(label: &str) -> Option<(Connection, Connection, Vec<u8>)> {
        let mut first = process(REDIS, STORE_WAIT);
        let key = key(
            format!("test:{}", std::process::id()).as_bytes(),
            &format!("smtp.example.com\0user\0{label}"),
        );
        if let Err(why) = first.ensure().and_then(|()| first.del(&key).map(drop)) {
            eprintln!(
                "the {label} case asserted nothing: no store at port {REDIS} ({why}). \
                 `docker compose -f tests/db/compose.yaml up -d --wait redis` starts one."
            );
            return None;
        }
        let mut second = process(REDIS, STORE_WAIT);
        second
            .ensure()
            .expect("the store answered the first client");
        Some((first, second, key))
    }

    fn per_minute(most: u64) -> Limits {
        Limits {
            windows: vec![Limit {
                counted: Counted::Messages,
                period: Period::Minute,
                most,
                key: "messages_per_minute",
            }],
            ..Limits::default()
        }
    }

    /// Two processes that take places of one account fill one count: the third send of the
    /// pair is over a limit of 2, whichever process makes it.
    // covers: [mail.<name>.limits]
    #[test]
    fn two_processes_share_one_count_through_the_shared_store() {
        let Some((mut first, mut second, key)) = two_processes("count") else {
            return;
        };
        let limits = per_minute(2);
        assert_eq!(take(&mut first, &key, &limits, 1), Ok(Answer::Taken));
        assert_eq!(take(&mut second, &key, &limits, 1), Ok(Answer::Taken));
        let Ok(Answer::Full { wait, limit }) = take(&mut first, &key, &limits, 1) else {
            panic!("a third send passed a limit of 2 across two processes");
        };
        assert_eq!(limit.key, "messages_per_minute");
        assert!(
            wait > Duration::ZERO && wait <= Duration::from_secs(62),
            "the wait is until the first slice leaves the minute: {wait:?}"
        );
        assert!(
            matches!(take(&mut second, &key, &limits, 1), Ok(Answer::Full { .. })),
            "the second process sees the same full count"
        );
        drop(first.del(&key));
    }

    /// A connection cap of 1 written for the account holds across two processes, and a
    /// released lease frees the place for the other.
    // covers: [mail.<name>.limits]
    #[test]
    fn two_processes_share_one_connection_count() {
        let Some((mut first, mut second, key)) = two_processes("connections") else {
            return;
        };
        let minute = Duration::from_secs(60);
        assert_eq!(connect(&mut first, &key, 1, "one", minute), Ok(true));
        assert_eq!(
            connect(&mut second, &key, 1, "two", minute),
            Ok(false),
            "the second process opened a connection past the cap of 1"
        );
        released(key.clone(), "one".to_owned());
        drain(&mut first);
        assert_eq!(connect(&mut second, &key, 1, "two", minute), Ok(true));
        drop(first.del(&key));
    }

    /// A lease that nobody releases, as a process that crashed leaves, ends by itself after its
    /// length, and the place is free again.
    // covers: [mail.<name>.limits]
    #[test]
    fn a_dead_process_s_connections_expire() {
        let Some((mut first, mut second, key)) = two_processes("expiry") else {
            return;
        };
        let short = Duration::from_millis(200);
        assert_eq!(connect(&mut first, &key, 1, "dead", short), Ok(true));
        drop(first);
        assert_eq!(
            connect(&mut second, &key, 1, "alive", Duration::from_secs(60)),
            Ok(false),
            "the lease ended before its length"
        );
        // The store's clock decides when the lease ends, so the case asks again until it has.
        let deadline = Instant::now() + STORE_WAIT;
        loop {
            if connect(&mut second, &key, 1, "alive", Duration::from_secs(60)) == Ok(true) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "a dead process's lease never ended"
            );
            std::thread::yield_now();
        }
        drop(second.del(&key));
    }

    /// A pause one process sets stops the next send of the other, with the time left.
    // covers: [mail.<name>.limits]
    #[test]
    fn a_pause_reaches_every_process() {
        let Some((mut first, mut second, key)) = two_processes("pause") else {
            return;
        };
        let five = Duration::from_secs(300);
        let left = pause(&mut first, &key, five).expect("the store sets the pause");
        assert!(left <= five && left > Duration::from_secs(290), "{left:?}");
        let Ok(Answer::Paused { left }) = take(&mut second, &key, &per_minute(30), 1) else {
            panic!("the other process sent during the pause");
        };
        assert!(left <= five && left > Duration::from_secs(290), "{left:?}");
        let shorter = pause(&mut second, &key, Duration::from_secs(10)).expect("a second pause");
        assert!(
            shorter > Duration::from_secs(290),
            "a shorter pause cut the longer one"
        );
        drop(first.del(&key));
    }

    /// A store that does not answer throws `TryLater` with one minute, and the message says the
    /// limits could not be checked.
    // covers: Core\Mail::send
    #[test]
    fn an_unreachable_store_throws_try_later_for_one_minute() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let port = listener.local_addr().expect("its address").port();
        drop(listener);
        let mut gone = process(port, Duration::from_secs(5));
        let why = gone
            .ensure()
            .and_then(|()| take(&mut gone, &key(b"app", "a"), &per_minute(1), 1).map(drop))
            .expect_err("a closed port answered");
        let fault = super::super::unreachable_store("Core\\Mail::send", "office", &why);
        let seen = super::super::send_error::tests::seen(&fault);
        assert_eq!(seen.kind, super::super::send_error::Kind::TryLater);
        assert_eq!(seen.code, 0);
        assert_eq!(seen.retry_after, Some(Duration::from_secs(60)));
        let message = &seen.message;
        assert!(message.contains("`[cache.shared]`"), "{message}");
        assert!(message.contains("Nothing was sent."), "{message}");
    }

    /// The key is the prefix and a hash: no host and no user name reach the store, and two
    /// applications keep two counts.
    #[test]
    fn the_key_holds_a_hash_of_the_account() {
        let one = key(b"/srv/shop", "smtp.example.com\0user\0app");
        let text = String::from_utf8(one.clone()).expect("ascii");
        assert!(text.starts_with(PREFIX), "{text}");
        assert!(!text.contains("example") && !text.contains("app"), "{text}");
        assert_ne!(one, key(b"/srv/blog", "smtp.example.com\0user\0app"));
    }
}
