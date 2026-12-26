//! The codes that sign a browser in without the token in the browser's arguments
//! (`rule:testing/the-viewer-shows-the-stream-and-hands-off-every-artifact`).
//!
//! On Linux a browser is started with its link as an argument, and every account of the computer
//! reads the arguments of every process. So `nvs debug open` asks the service for a code
//! (`POST /api/sign-in-code`, behind the token) and starts the browser with `/?once=<code>`
//! ([`super::open`]).
//!
//! **A code alone signs nobody in.** It is bound to the account whose socket asked for it, and only
//! a browser whose own socket belongs to that account, or to root, is admitted with it. It works
//! once and for [`LASTS`]. Another account that reads the code and is faster than the browser is
//! turned away, and its try does not use the code up. Root is admitted because it reads the token
//! file anyway, and because WSL forwards a browser on Windows through a process of root.
//!
//! **The account is the kernel's** ([`Ends::account`]): the row of `/proc/net/tcp` or `tcp6` for
//! the other end of this connection. Three rows name no account:
//!
//! - One that is not `ESTABLISHED`. A closed socket's row names root, whoever had it.
//! - One of the overflow account, 65534. In a user namespace every account outside it has that
//!   number, so two of them look equal.
//! - A missing one: the peer is another computer or another network namespace, such as behind a
//!   published port, or the platform has no `/proc/net`.
//!
//! The service then makes no code, and `nvs debug open` prints the link.
//!
//! **What it spends:** at most [`MOST`] codes per service, and one read of the two tables for each
//! code that is made or tried. Nothing on any other request.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

/// How long a code works.
const LASTS: Duration = Duration::from_secs(60);

/// The most codes one service keeps. A new one replaces the oldest.
const MOST: usize = 16;

/// The account the kernel names where the real one is outside this user namespace.
const OVERFLOW: u32 = 65534;

/// The two ends of one connection, as the service sees them.
#[derive(Clone, Copy, Default)]
pub(crate) struct Ends {
    /// The browser's end.
    pub(crate) peer: Option<SocketAddr>,
    /// The service's end.
    pub(crate) here: Option<SocketAddr>,
}

impl Ends {
    /// The account that has the other end of this connection, or `None` where the kernel does not
    /// name one.
    pub(crate) fn account(self) -> Option<u32> {
        let (peer, here) = (self.peer?, self.here?);
        ["/proc/net/tcp", "/proc/net/tcp6"]
            .into_iter()
            .filter_map(|table| std::fs::read_to_string(table).ok())
            .find_map(|table| account_in(&table, peer, here))
    }
}

/// The account of the established socket in `table` that is bound to `peer` and connected to
/// `here`.
fn account_in(table: &str, peer: SocketAddr, here: SocketAddr) -> Option<u32> {
    let (peer, here) = (plain(peer), plain(here));
    table.lines().skip(1).find_map(|row| {
        // `sl local_address rem_address st tx:rx tr:when retrnsmt uid ...`
        let mut columns = row.split_ascii_whitespace().skip(1);
        let bound = columns.next()?;
        let connected = columns.next()?;
        let state = columns.next()?;
        let account = columns.nth(3)?.parse::<u32>().ok()?;
        (state == "01"
            && account != OVERFLOW
            && address(bound) == Some(peer)
            && address(connected) == Some(here))
        .then_some(account)
    })
}

/// `address` with an IPv4 address inside IPv6 written as IPv4, and no scope or flow.
fn plain(address: SocketAddr) -> SocketAddr {
    SocketAddr::new(address.ip().to_canonical(), address.port())
}

/// An address of the table: the four-byte words of the IP address as the machine's own integers in
/// hexadecimal, a colon, and the port in hexadecimal.
fn address(text: &str) -> Option<SocketAddr> {
    let (ip, port) = text.split_once(':')?;
    let port = u16::from_str_radix(port, 16).ok()?;
    let word = |at: usize| {
        let digits = ip.get(at * 8..at * 8 + 8)?;
        u32::from_str_radix(digits, 16).ok().map(u32::to_ne_bytes)
    };
    let ip = match ip.len() {
        8 => IpAddr::V4(Ipv4Addr::from(word(0)?)),
        32 => {
            let mut bytes = [0_u8; 16];
            for (at, four) in bytes.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                four.copy_from_slice(&word(at)?);
            }
            IpAddr::V6(Ipv6Addr::from(bytes))
        }
        _ => return None,
    };
    Some(plain(SocketAddr::new(ip, port)))
}

/// One code that signs a browser of `account` in, once, before `until`.
struct Code {
    text: String,
    account: u32,
    until: Instant,
}

/// The codes of one service.
#[derive(Default)]
pub(crate) struct Codes(Mutex<Vec<Code>>);

impl Codes {
    /// A new code for `account`.
    pub(crate) fn make(&self, account: u32, now: Instant) -> String {
        let text = nvs_config::viewer::random_token();
        let mut codes = self.0.lock();
        codes.retain(|code| now < code.until);
        if codes.len() >= MOST {
            codes.remove(0);
        }
        codes.push(Code {
            text: text.clone(),
            account,
            until: now + LASTS,
        });
        text
    }

    /// Whether `text` signs a browser of `account` in now. A code that does is used up. A try of
    /// another account leaves it as it is.
    pub(crate) fn take(&self, text: &str, account: Option<u32>, now: Instant) -> bool {
        let Some(account) = account else {
            return false;
        };
        let mut codes = self.0.lock();
        codes.retain(|code| now < code.until);
        let found = codes
            .iter()
            .position(|code| code.text == text && (account == code.account || account == 0));
        found.map(|at| codes.remove(at)).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_signs_in_its_own_account_once_and_for_a_minute() {
        let codes = Codes::default();
        let now = Instant::now();
        let code = codes.make(1000, now);
        assert!(!codes.take(&code, Some(1001), now), "another account");
        assert!(!codes.take(&code, None, now), "an unknown account");
        assert!(!codes.take("", Some(1000), now), "no code");
        assert!(
            codes.take(&code, Some(1000), now),
            "a stranger's try used it up"
        );
        assert!(!codes.take(&code, Some(1000), now), "a second time");

        let late = codes.make(1000, now);
        assert!(!codes.take(&late, Some(1000), now + LASTS));

        let forwarded = codes.make(1000, now);
        assert!(codes.take(&forwarded, Some(0), now), "root");
    }

    #[test]
    fn a_service_keeps_a_bounded_number_of_codes() {
        let codes = Codes::default();
        let now = Instant::now();
        let first = codes.make(1000, now);
        for _ in 0..MOST {
            codes.make(1000, now);
        }
        assert_eq!(codes.0.lock().len(), MOST);
        assert!(!codes.take(&first, Some(1000), now));
    }

    /// A row of the table as the kernel of this machine writes it.
    fn row(local: SocketAddr, remote: SocketAddr, state: &str, account: u32) -> String {
        let write = |address: SocketAddr| {
            let bytes = match address.ip() {
                IpAddr::V4(ip) => ip.octets().to_vec(),
                IpAddr::V6(ip) => ip.octets().to_vec(),
            };
            let words: String = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|four| format!("{:08X}", u32::from_ne_bytes(*four)))
                .collect();
            format!("{words}:{:04X}", address.port())
        };
        format!(
            "   0: {} {} {state} 00000000:00000000 00:00000000 00000000 {account:5}        0 1 1\n",
            write(local),
            write(remote)
        )
    }

    #[test]
    fn the_account_is_read_from_the_established_row_of_the_other_end() {
        let at = |text: &str| text.parse::<SocketAddr>().expect("an address");
        for (peer, here) in [
            ("127.0.0.1:40000", "127.0.0.1:8137"),
            ("[::1]:40000", "[::1]:8137"),
            ("[::ffff:127.0.0.1]:40000", "127.0.0.1:8137"),
        ] {
            let (peer, here) = (at(peer), at(here));
            let table = |state, account| {
                // The service's own end of the connection is a row too, with its own account.
                format!(
                    "  sl  local_address rem_address   st\n{}{}",
                    row(here, peer, "01", 7),
                    row(peer, here, state, account)
                )
            };
            assert_eq!(account_in(&table("01", 1000), peer, here), Some(1000));
            assert_eq!(
                account_in(&table("06", 0), peer, here),
                None,
                "a closed socket's row names root"
            );
            assert_eq!(
                account_in(&table("01", OVERFLOW), peer, here),
                None,
                "an account outside the namespace"
            );
            let other = SocketAddr::new(peer.ip(), 40001);
            assert_eq!(account_in(&table("01", 1000), other, here), None);
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_kernel_names_this_account_for_its_own_connection() {
        use std::os::unix::fs::MetadataExt as _;

        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port is free");
        let here = listener.local_addr().expect("the listener has an address");
        let _client = std::net::TcpStream::connect(here).expect("the listener accepts");
        let (accepted, peer) = listener.accept().expect("a connection waits");
        let ends = Ends {
            peer: Some(peer),
            here: accepted.local_addr().ok(),
        };
        let me = std::fs::metadata("/proc/self")
            .expect("`/proc` exists")
            .uid();
        assert_eq!(ends.account(), Some(me));
    }
}
