use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use nvs_runtime::TraceContext;
use nvs_runtime::trace_context::TRACEPARENT_LEN;
use nvs_server::forwarded::walk;
use nvs_server::{Arrival, Request, Scheme, Trusted};

/// The proxy the trusted list names.
const PROXY: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 7));

/// A client's own address, which no list below names.
const CLIENT: IpAddr = IpAddr::V4(Ipv4Addr::new(203, 0, 113, 9));

/// The headers a proxy or a tracing client sends must not panic on any bytes,
/// and a client never chooses who it is.
///
/// An attacker could use a forwarded address to pass an address check or a rate
/// limit, and a trace id to take another request's place in the log. So with no
/// trusted proxy, and for a client that is not one, no header changes the
/// address or the scheme. Behind a trusted proxy, what the client wrote before
/// the address that the proxy added changes nothing. An address the walk gives
/// is the peer's or one a line has. A `traceparent` gives the trace id, and never
/// the id the server names the request by.
///
/// The input is `traceparent`, one `trusted_proxies` entry, `X-Forwarded-Proto`,
/// `X-Real-IP` and then each `X-Forwarded-For` line, separated by NUL. A value
/// with a byte that no header may have is left out, as `hyper` refuses it.
pub fn proxy_headers(data: &[u8]) {
    let mut fields = data.split(|&byte| byte == 0);
    let mut next = || fields.next().unwrap_or_default();
    let (traceparent, entry, proto, real_ip) = (next(), next(), next(), next());
    let lines: Vec<&[u8]> = fields.collect();

    if let Ok(text) = std::str::from_utf8(traceparent) {
        trace(text);
    }

    let headers = |last: Option<&'static [u8]>| {
        let mut request = Request::builder();
        let named = [("x-forwarded-proto", proto), ("x-real-ip", real_ip)];
        let hops = lines.iter().copied().chain(last);
        let all = named
            .into_iter()
            .chain(hops.map(|line| ("x-forwarded-for", line)));
        for (name, value) in all {
            if value
                .iter()
                .all(|&byte| byte == b'\t' || (byte >= b' ' && byte != 0x7f))
            {
                request = request.header(name, value);
            }
        }
        let request = request.body(()).expect("every value is a header value");
        request.into_parts().0.headers
    };
    let sent = headers(None);

    let written = String::from_utf8_lossy(entry).into_owned();
    let (own, rejected) = Trusted::of(std::slice::from_ref(&written));
    assert_eq!(
        own.is_empty(),
        rejected.len() == 1,
        "an entry is one or not"
    );
    let (proxies, rejected) = Trusted::of(&["10.0.0.0/8".to_owned()]);
    assert!(rejected.is_empty());

    // Nothing is trusted, or this client is not: the headers change nothing.
    let mapped = IpAddr::V6(Ipv4Addr::new(203, 0, 113, 9).to_ipv6_mapped());
    for (arrival, trusted, peer) in [
        (Arrival::Tcp(CLIENT), &Trusted::none(), Some(CLIENT)),
        (Arrival::Tcp(PROXY), &Trusted::none(), Some(PROXY)),
        (Arrival::Unix, &Trusted::none(), None),
        (Arrival::Tcp(CLIENT), &proxies, Some(CLIENT)),
        (Arrival::Tcp(mapped), &proxies, Some(CLIENT)),
    ] {
        let origin = walk(arrival, trusted, &sent).expect("an untrusted header is never a `400`");
        assert_eq!(origin.client(), peer, "a header changed the address");
        assert_eq!(origin.scheme(), Scheme::Http, "a header changed the scheme");
        assert!(!origin.ignored_address_header(), "a client filled the log");
    }

    // The proxy adds the client's address after everything the client wrote.
    let origin = walk(
        Arrival::Tcp(PROXY),
        &proxies,
        &headers(Some(b"203.0.113.9")),
    )
    .expect("the walk never reads what the client wrote");
    assert_eq!(origin.client(), Some(CLIENT), "the client chose an address");

    // Whatever the list and the lines are, an address comes from one of them.
    for arrival in [
        Arrival::Tcp(PROXY),
        Arrival::Tcp(IpAddr::V6(Ipv6Addr::LOCALHOST)),
        Arrival::Unix,
    ] {
        for trusted in [&own, &proxies] {
            let Ok(origin) = walk(arrival, trusted, &sent) else {
                continue;
            };
            let Some(client) = origin.client() else {
                continue;
            };
            if let IpAddr::V6(client) = client {
                assert_eq!(client.to_ipv4_mapped(), None, "two forms of one address");
            }
            assert!(
                origin.peer() == Some(client) || named(&lines, client),
                "an address that no line has"
            );
            assert!(
                origin.scheme() == Scheme::Http || last_is_https(proto),
                "`https` that no proxy wrote"
            );
        }
    }
}

/// Whether the last entry of the comma-separated `proto` is `https`. The proxy
/// nearest the server writes the last one.
fn last_is_https(proto: &[u8]) -> bool {
    proto
        .split(|&byte| byte == b',')
        .map(<[u8]>::trim_ascii)
        .rfind(|entry| !entry.is_empty())
        .is_some_and(|entry| entry.eq_ignore_ascii_case(b"https"))
}

/// Whether a token of `lines` is `wanted`, with or without a port.
fn named(lines: &[&[u8]], wanted: IpAddr) -> bool {
    lines
        .iter()
        .filter_map(|line| std::str::from_utf8(line).ok())
        .flat_map(|line| line.split(','))
        .map(str::trim)
        .any(|token| {
            let bracketed = token
                .strip_prefix('[')
                .and_then(|rest| rest.split_once(']'))
                .map(|(inside, _)| inside);
            let before_port = token.split_once(':').map(|(address, _)| address);
            [Some(token), bracketed, before_port]
                .into_iter()
                .flatten()
                .filter_map(|text| text.parse::<IpAddr>().ok())
                .any(|found| found.to_canonical() == wanted)
        })
}

/// The `traceparent` half of [`proxy_headers`].
fn trace(text: &str) {
    let context = TraceContext::continuing(Some(text), 0.0);
    assert_ne!(
        context.trace_id(),
        [0; 16],
        "zero means that no id is there"
    );
    assert_ne!(context.span_id(), [0; 8], "zero means that no id is there");
    assert!(!context.unrecorded().sampled());
    if context.continued() {
        // Whitespace around a header's value is no part of the value.
        let value = text.trim();
        assert_eq!(value.len(), TRACEPARENT_LEN, "a value of another length");
        assert_eq!(value.get(3..35), Some(context.trace_id_hex().as_str()));
        assert_ne!(
            context.request_id(),
            context.trace_id(),
            "the client chose the id of the request"
        );
        assert_ne!(context.parent_span_id(), Some(context.span_id()));
    } else {
        assert_eq!(context.request_id(), context.trace_id());
        assert!(!context.sampled(), "a refused value turned the trace on");
    }

    let sent = context.traceparent();
    assert_eq!(sent.len(), TRACEPARENT_LEN);
    let next = TraceContext::continuing(Some(&sent), 0.0);
    assert_eq!(next.trace_id(), context.trace_id());
    assert_eq!(next.parent_span_id(), Some(context.span_id()));
    assert_eq!(next.sampled(), context.sampled());
}
