//! The SFTP backend against `nvs-ssh`'s test server on a loopback port: every member, `move` with
//! and without `posix-rename@openssh.com`, the round trips of a pipelined 16 MiB read and write,
//! a host key that is not pinned, and the memory of one connection and one transfer.
//!
//! The server keeps its files in a scratch folder and runs on a thread of its own, one SSH
//! connection after another. Its host key is the fixed RSA test key of `nvs-ssh`, so every
//! connection presents the same key.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use nvs_runtime::{Ctx, Fault, NvsStr, OutputSink, Value};
use nvs_ssh::server::{Account, HostKey, ServerConfig, ServerEvent, Session, SftpServer};
use nvs_ssh::{ChannelEvent, fingerprint};

use super::super::{Download, Held, Kind, Transport, WriteMode, send, with_transport};
use super::{DEPTH, READ_LENGTH, Server, Sftp, remote};

const MEMBER: &str = r"Core\FileTransfer\Connection::list";
const WRITE: &str = r"Core\FileTransfer\Connection::write";

/// The SFTP message types the server counts.
const FXP_READ: u8 = 5;
const FXP_WRITE: u8 = 6;
const FXP_RENAME: u8 = 18;
const FXP_EXTENDED: u8 = 200;

/// The test server's host key: the same PKCS#8 file `nvs-ssh`'s own tests use.
const HOST_KEY: &[u8] = include_bytes!("../../../../nvs-ssh/tests/keys/rsa-host.p8.der");

fn host_key() -> HostKey {
    HostKey::rsa(HOST_KEY).expect("the test host key loads")
}

/// What the server thread gives back when it ends: the SFTP side of its last connection.
pub(in crate::file_transfer) type Served = std::thread::JoinHandle<Option<SftpServer>>;

/// Serves `connections` SSH connections over the folder `root`: the address and the thread.
pub(in crate::file_transfer) fn serve(
    root: &Path,
    posix_rename: bool,
    connections: usize,
) -> (SocketAddr, Served) {
    let root = root.to_path_buf();
    serve_each(connections, move || {
        let sftp = SftpServer::new(&root);
        if posix_rename {
            sftp
        } else {
            sftp.without_posix_rename()
        }
    })
}

/// Serves `connections` SSH connections, each with a server that `make` gives: the address and the
/// thread.
fn serve_each(
    connections: usize,
    make: impl Fn() -> SftpServer + Send + 'static,
) -> (SocketAddr, Served) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let address = listener.local_addr().expect("its address");
    let thread = std::thread::spawn(move || {
        let mut last = None;
        for _ in 0..connections {
            let Ok((socket, _)) = listener.accept() else {
                break;
            };
            let mut account = Account::new("ada");
            account.password = Some("hunter2".into());
            let session = Session::new(ServerConfig::new(vec![host_key()]), account);
            last = Some(converse(socket, session, make()));
        }
        last
    });
    (address, thread)
}

/// One SSH connection over `socket`, until the client ends it.
fn converse(mut socket: TcpStream, mut session: Session, mut sftp: SftpServer) -> SftpServer {
    drop(socket.set_nonblocking(false));
    drop(socket.set_read_timeout(Some(Duration::from_secs(20))));
    let mut buffer = vec![0_u8; 64 << 10];
    loop {
        let out = session.take_output();
        if !out.is_empty() && socket.write_all(&out).is_err() {
            return sftp;
        }
        let read = match socket.read(&mut buffer) {
            Ok(0) | Err(_) => return sftp,
            Ok(read) => read,
        };
        if session.feed(&buffer[..read]).is_err() {
            return sftp;
        }
        while let Some(event) = session.next_event() {
            if let ServerEvent::Channel(ChannelEvent::Data(data)) = event {
                let Ok(replies) = sftp.feed(&data) else {
                    return sftp;
                };
                if !replies.is_empty() && session.send(&replies).is_err() {
                    return sftp;
                }
            }
        }
    }
}

/// A block for the server at `address`, with its host key pinned.
pub(in crate::file_transfer) fn server(address: SocketAddr) -> Server {
    Server {
        name: "partner".to_owned(),
        host: "localhost".to_owned(),
        address,
        user: "ada".to_owned(),
        password: Some("hunter2".to_owned()),
        key_file: None,
        key_passphrase: None,
        pins: vec![fingerprint(host_key().blob())],
        known_hosts_file: None,
        root: String::new(),
        timeout: Duration::from_secs(20),
    }
}

/// A scratch folder for one test's server.
pub(in crate::file_transfer) fn scratch(name: &str) -> (nvs_repo::Scratch, PathBuf) {
    let dir = nvs_repo::scratch(&format!("sftp-{name}"));
    let path = dir.path().to_path_buf();
    (dir, path)
}

/// `sftp` filed on a new request, and the key it is held under.
fn filed(ctx: Ctx, sftp: Sftp) -> (Ctx, u64) {
    let mut ctx = ctx;
    let held = Held {
        transport: Some(Box::new(sftp)),
    };
    let key = ctx.hold_open_connection(None, None, Box::new(held));
    (ctx, key)
}

fn on<R>(
    ctx: &mut Ctx,
    key: u64,
    run: impl FnOnce(&mut dyn Transport, &mut Ctx) -> Result<R, Fault>,
) -> Result<R, Fault> {
    with_transport(ctx, key, MEMBER, run)
}

/// Every chunk of `download`, joined.
fn drained(ctx: &mut Ctx, mut download: Box<dyn Download>) -> Result<Vec<u8>, Fault> {
    let mut whole = Vec::new();
    while let Some(chunk) = download.next(ctx, MEMBER)? {
        whole.extend_from_slice(&chunk);
    }
    Ok(whole)
}

fn read(ctx: &mut Ctx, key: u64, path: &str, offset: u64) -> Result<Vec<u8>, Fault> {
    let download = on(ctx, key, |transport, ctx| {
        transport.read_from(ctx, path, offset, MEMBER)
    })?;
    drained(ctx, download)
}

/// `content` sent to `path` through [`send`], as `write` and `append` send it. The bytes value is
/// released once the call returns, since `send` only reads it.
fn sent(
    ctx: &mut Ctx,
    key: u64,
    path: &str,
    content: &[u8],
    mode: WriteMode,
    atomic: bool,
) -> Result<u64, Fault> {
    let content = Value::bytes(NvsStr::new(content));
    let written = send(ctx, key, path, content, mode, atomic, WRITE);
    #[expect(
        unsafe_code,
        reason = "the test owns the one reference it built, and `send` only reads it"
    )]
    drop(unsafe { nvs_runtime::OwnedValue::from_raw(content) });
    written
}

fn said(fault: &Fault) -> String {
    format!("{fault:?}")
}

fn opened(address: SocketAddr) -> (Ctx, Sftp) {
    let ctx = Ctx::new(OutputSink::Sink);
    let sftp = Sftp::over(&ctx, server(address), MEMBER).expect("the connection opens");
    (ctx, sftp)
}

#[cfg_attr(
    miri,
    ignore = "`ring` runs C and assembly, which Miri cannot interpret"
)]
#[test]
fn every_member_works_over_sftp() {
    let (_dir, root) = scratch("members");
    let (address, thread) = serve(&root, true, 1);
    let (ctx, sftp) = opened(address);
    let (mut ctx, key) = filed(ctx, sftp);

    on(&mut ctx, key, |t, ctx| {
        t.make_directory(ctx, "in/deep", MEMBER)
    })
    .expect("mkdir -p");
    on(&mut ctx, key, |t, ctx| {
        t.make_directory(ctx, "in/deep", MEMBER)
    })
    .expect("it exists");
    let written = sent(
        &mut ctx,
        key,
        "in/deep/a.txt",
        b"hello",
        WriteMode::Replace,
        true,
    )
    .expect("an atomic write");
    assert_eq!(written, 5);
    assert_eq!(std::fs::read(root.join("in/deep/a.txt")).unwrap(), b"hello");
    assert_eq!(read(&mut ctx, key, "in/deep/a.txt", 0).unwrap(), b"hello");
    assert_eq!(read(&mut ctx, key, "in/deep/a.txt", 3).unwrap(), b"lo");

    sent(
        &mut ctx,
        key,
        "in/deep/a.txt",
        b", world",
        WriteMode::Append,
        false,
    )
    .expect("an append");
    assert_eq!(
        read(&mut ctx, key, "in/deep/a.txt", 0).unwrap(),
        b"hello, world"
    );

    let listed = on(&mut ctx, key, |t, ctx| t.list(ctx, "in/deep", MEMBER)).unwrap();
    let names: Vec<&str> = listed.iter().map(|item| item.name.as_str()).collect();
    assert_eq!(names, ["a.txt"], "no part file is left, and no `.` or `..`");
    assert_eq!(listed[0].kind, Kind::File);
    assert_eq!(listed[0].size, Some(12));
    let root_listing = on(&mut ctx, key, |t, ctx| t.list(ctx, "", MEMBER)).unwrap();
    assert_eq!(root_listing[0].kind, Kind::Directory);

    let item = on(&mut ctx, key, |t, ctx| t.stat(ctx, "in/deep/a.txt", MEMBER))
        .unwrap()
        .expect("it exists");
    assert_eq!((item.name.as_str(), item.size), ("a.txt", Some(12)));
    assert!(
        on(&mut ctx, key, |t, ctx| t.stat(ctx, "in/none", MEMBER))
            .unwrap()
            .is_none()
    );
    let missing = read(&mut ctx, key, "in/none", 0).unwrap_err();
    assert!(said(&missing).contains("nothing exists"), "{missing:?}");

    let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    on(&mut ctx, key, |t, ctx| {
        t.set_modified(ctx, "in/deep/a.txt", at, MEMBER)
    })
    .unwrap();
    on(&mut ctx, key, |t, ctx| {
        t.set_permissions(ctx, "in/deep/a.txt", 0o600, MEMBER)
    })
    .unwrap();
    let item = on(&mut ctx, key, |t, ctx| t.stat(ctx, "in/deep/a.txt", MEMBER))
        .unwrap()
        .expect("it exists");
    assert_eq!(item.modified, Some(at));
    #[cfg(unix)]
    assert_eq!(item.permissions, Some(0o600));
    on(&mut ctx, key, |t, ctx| {
        t.set_permissions(ctx, "in/deep/a.txt", 0o644, MEMBER)
    })
    .unwrap();

    sent(&mut ctx, key, "in/b.txt", b"old", WriteMode::Replace, false).unwrap();
    on(&mut ctx, key, |t, ctx| {
        t.rename(ctx, "in/deep/a.txt", "in/b.txt", MEMBER)
    })
    .expect("a move over a file");
    assert_eq!(read(&mut ctx, key, "in/b.txt", 0).unwrap(), b"hello, world");
    on(&mut ctx, key, |t, ctx| t.remove(ctx, "in/b.txt", MEMBER)).unwrap();
    on(&mut ctx, key, |t, ctx| {
        t.remove_directory(ctx, "in/deep", MEMBER)
    })
    .unwrap();
    on(&mut ctx, key, |t, ctx| {
        t.remove_directory(ctx, "in", MEMBER)
    })
    .unwrap();
    assert!(!root.join("in").exists());
    drop(ctx);
    let served = thread.join().expect("the server").expect("one connection");
    assert_eq!(served.open_handles(), 0, "every handle was closed");
}

#[cfg_attr(
    miri,
    ignore = "`ring` runs C and assembly, which Miri cannot interpret"
)]
#[test]
fn a_move_without_posix_rename_replaces_the_target() {
    let (_dir, root) = scratch("rename");
    std::fs::write(root.join("from.txt"), b"new").unwrap();
    std::fs::write(root.join("to.txt"), b"old").unwrap();
    let (address, thread) = serve(&root, false, 1);
    let (mut ctx, mut sftp) = opened(address);
    sftp.rename(&mut ctx, "from.txt", "to.txt", MEMBER)
        .expect("the move");
    sftp.rename(&mut ctx, "to.txt", "fresh.txt", MEMBER)
        .expect("a move to a new name");
    drop(sftp);
    drop(ctx);
    let served = thread.join().expect("the server").expect("one connection");
    assert_eq!(std::fs::read(root.join("fresh.txt")).unwrap(), b"new");
    assert!(!root.join("from.txt").exists() && !root.join("to.txt").exists());
    assert_eq!(served.requests(FXP_RENAME), 3);
    assert_eq!(served.requests(FXP_EXTENDED), 0);
}

/// A 16 MiB download and upload wait for at most 16 MiB / (64 × 32 KiB) + 2 round trips each:
/// the pipeline's generations, the open, and the end. A count, never a clock.
#[cfg_attr(
    miri,
    ignore = "`ring` runs C and assembly, which Miri cannot interpret"
)]
#[test]
fn a_16_mib_read_and_write_wait_for_the_counted_round_trips() {
    const SIZE: usize = 16 << 20;
    let bound = u64::try_from(SIZE / (DEPTH * READ_LENGTH as usize)).unwrap() + 2;
    let (_dir, root) = scratch("pipeline");
    let content: Vec<u8> = (0..SIZE)
        .map(|at| u8::try_from(at % 251).unwrap())
        .collect();
    let (address, thread) = serve(&root, true, 1);
    let (mut ctx, mut sftp) = opened(address);

    let before = sftp.waits();
    let mut upload = sftp
        .write_to(&mut ctx, "big.bin", WriteMode::Replace, MEMBER)
        .expect("an upload");
    for piece in content.chunks(super::CHUNK) {
        upload.write(&mut ctx, piece, MEMBER).expect("a chunk");
    }
    upload.finish(&mut ctx, MEMBER).expect("the end");
    let write_waits = sftp.waits() - before;
    assert_eq!(std::fs::read(root.join("big.bin")).unwrap(), content);

    let before = sftp.waits();
    let download = sftp
        .read_from(&mut ctx, "big.bin", 0, MEMBER)
        .expect("a download");
    let back = drained(&mut ctx, download).expect("every chunk");
    let read_waits = sftp.waits() - before;
    assert!(back == content, "the download is the upload");
    drop(sftp);
    drop(ctx);
    let served = thread.join().expect("the server").expect("one connection");
    assert!(
        write_waits <= bound,
        "the upload waited {write_waits} times, the bound is {bound}"
    );
    assert!(
        read_waits <= bound,
        "the download waited {read_waits} times, the bound is {bound}"
    );
    let pieces = SIZE / READ_LENGTH as usize;
    assert_eq!(served.requests(FXP_WRITE), pieces);
    let reads = served.requests(FXP_READ);
    assert!(
        (pieces..=pieces + DEPTH).contains(&reads),
        "{reads} reads for {pieces} pieces"
    );
}

#[cfg_attr(
    miri,
    ignore = "`ring` runs C and assembly, which Miri cannot interpret"
)]
#[test]
fn a_host_key_that_is_not_pinned_is_refused() {
    let (_dir, root) = scratch("pin");
    let (address, thread) = serve(&root, true, 1);
    let mut block = server(address);
    block.pins = vec!["SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA".to_owned()];
    let ctx = Ctx::new(OutputSink::Sink);
    let refused = Sftp::over(&ctx, block, MEMBER).unwrap_err();
    assert!(said(&refused).contains("host key"), "{refused:?}");
    assert!(
        said(&refused).contains("host_key"),
        "the message names the key: {refused:?}"
    );
    drop(thread.join());
}

#[cfg_attr(
    miri,
    ignore = "`ring` runs C and assembly, which Miri cannot interpret"
)]
#[test]
fn a_download_dropped_before_its_end_closes_its_handle() {
    let (_dir, root) = scratch("dropped");
    std::fs::write(root.join("a.bin"), vec![1_u8; 1 << 20]).unwrap();
    let (address, thread) = serve(&root, true, 1);
    let (mut ctx, mut sftp) = opened(address);
    let mut download = sftp.read_from(&mut ctx, "a.bin", 0, MEMBER).unwrap();
    assert!(download.next(&mut ctx, MEMBER).unwrap().is_some());
    drop(download);
    // The next call sends the close, reads past the replies the dropped reads still get, and
    // works.
    let item = sftp
        .stat(&mut ctx, "a.bin", MEMBER)
        .unwrap()
        .expect("it exists");
    assert_eq!(item.size, Some(1 << 20));
    drop(sftp);
    drop(ctx);
    let served = thread.join().expect("the server").expect("one connection");
    assert_eq!(served.open_handles(), 0);
}

#[test]
fn a_path_is_joined_to_the_root() {
    assert_eq!(remote("", ""), ".");
    assert_eq!(remote("", "a/b"), "a/b");
    assert_eq!(remote("/", "a"), "/a");
    assert_eq!(remote("/srv/in", "a"), "/srv/in/a");
    assert_eq!(remote("/srv/in", ""), "/srv/in");
}

/// A listing longer than the request's memory limit stops while it arrives, and its folder's handle
/// is closed. The request holds at most about its limit.
// covers: Core\FileTransfer\Connection::list
#[cfg_attr(
    miri,
    ignore = "`ring` runs C and assembly, which Miri cannot interpret"
)]
#[test]
fn a_listing_stops_at_the_memory_limit_while_it_arrives() {
    const LIMIT: usize = 4 << 20;
    let (_dir, root) = scratch("flood");
    for number in 0..100 {
        std::fs::write(root.join(format!("{number:064}")), b"").unwrap();
    }
    let (address, thread) = serve_each(1, move || SftpServer::new(&root).with_repeated_names(2000));
    let mut ctx = Ctx::new(OutputSink::Sink);
    ctx.set_memory_limit(LIMIT);
    let mut sftp = Sftp::over(&ctx, server(address), MEMBER).expect("the connection opens");
    let read = sftp.list(&mut ctx, "", MEMBER).map(drop);
    assert!(
        ctx.memory_peak() < 2 * LIMIT,
        "the request held {} bytes under a limit of {LIMIT}",
        ctx.memory_peak()
    );
    let fault = read.expect_err("a listing past the limit was read whole");
    assert!(said(&fault).contains("memory limit"), "{fault:?}");
    // The `CLOSE` goes out with the next call, which the connection still takes.
    sftp.stat(&mut ctx, "none", MEMBER)
        .expect("the connection is in step after a stopped listing");
    drop(sftp);
    drop(ctx);
    let served = thread.join().expect("the server").expect("one connection");
    assert_eq!(served.open_handles(), 0);
}

/// One reply may have about 20,000 names of one byte. Each is read and kept only once the request
/// can afford it, so a listing does not pass the limit by what one reply decodes to.
// covers: Core\FileTransfer\Connection::list
#[cfg_attr(
    miri,
    ignore = "`ring` runs C and assembly, which Miri cannot interpret"
)]
#[test]
fn a_reply_of_many_short_names_stops_at_the_memory_limit() {
    let mut most = 0;
    for limit in (1..=8).map(|step: usize| step << 19) {
        let (_dir, root) = scratch("short-names");
        let (address, thread) = serve_each(1, move || {
            SftpServer::new(&root)
                .with_repeated_names(20)
                .with_short_names(20_000)
        });
        let mut ctx = Ctx::new(OutputSink::Sink);
        ctx.set_memory_limit(limit);
        let mut sftp = Sftp::over(&ctx, server(address), MEMBER).expect("the connection opens");
        let read = sftp.list(&mut ctx, "", MEMBER).map(drop);
        let fault = read.expect_err("a listing past the limit was read whole");
        assert!(said(&fault).contains("memory limit"), "{fault:?}");
        most = most.max(ctx.memory_peak().saturating_sub(limit));
        drop(sftp);
        drop(ctx);
        drop(thread.join());
    }
    assert!(most < 1 << 20, "{most} bytes past the limit");
}

/// The most bytes that the first chunk of a download holds past the memory limit, over limits from
/// 1 to 8 MiB, and the last fault, which is empty where the chunk was read. `make` gives the server for a folder.
fn most_past_the_limit_of_a_download(
    name: &str,
    make: impl Fn(&Path) -> SftpServer + Clone + Send + 'static,
) -> (usize, String) {
    let mut most = 0;
    let mut last = String::new();
    for limit in (1..=8).map(|step: usize| step << 20) {
        let (_dir, root) = scratch(name);
        std::fs::write(root.join("a.bin"), b"a").unwrap();
        let make = make.clone();
        let (address, thread) = serve_each(1, move || make(&root));
        let mut ctx = Ctx::new(OutputSink::Sink);
        ctx.set_memory_limit(limit);
        let mut sftp = Sftp::over(&ctx, server(address), MEMBER).expect("the connection opens");
        let read = sftp
            .read_from(&mut ctx, "a.bin", 0, MEMBER)
            .and_then(|mut download| download.next(&mut ctx, MEMBER));
        last = read.map_or_else(|fault| said(&fault), |_| String::new());
        most = most.max(ctx.memory_peak().saturating_sub(limit));
        drop(sftp);
        drop(ctx);
        drop(thread.join());
    }
    (most, last)
}

/// A server may answer the oldest of 64 reads last, and each of the other replies may have 256 KiB.
// covers: Core\FileTransfer\Connection::readBytes
#[cfg_attr(
    miri,
    ignore = "`ring` runs C and assembly, which Miri cannot interpret"
)]
#[test]
fn replies_that_wait_for_the_oldest_one_stop_at_the_memory_limit() {
    let (most, fault) = most_past_the_limit_of_a_download("late-replies", |root| {
        SftpServer::new(root).with_late_reads(DEPTH, 250_000)
    });
    assert!(most < 1 << 20, "{most} bytes past the limit");
    assert!(fault.contains("memory limit"), "{fault}");
}

/// Each of 64 reads carries the handle, so the client refuses one longer than the protocol allows.
// covers: Core\FileTransfer\Connection::readBytes
#[cfg_attr(
    miri,
    ignore = "`ring` runs C and assembly, which Miri cannot interpret"
)]
#[test]
fn a_handle_longer_than_the_protocol_allows_is_refused() {
    let (most, fault) = most_past_the_limit_of_a_download("long-handle", |root| {
        SftpServer::new(root).with_long_handles(250_000)
    });
    assert!(most < 1 << 20, "{most} bytes past the limit");
    assert!(fault.contains("handle"), "{fault}");
}

/// What one SFTP connection and one transfer hold, on the thread that holds them.
#[cfg_attr(
    miri,
    ignore = "`ring` runs C and assembly, which Miri cannot interpret"
)]
#[test]
fn the_memory_of_a_connection_and_a_transfer_is_bounded() {
    let (_dir, root) = scratch("memory");
    std::fs::write(root.join("big.bin"), vec![7_u8; 8 << 20]).unwrap();
    let (address, thread) = serve(&root, true, 1);
    let mut ctx = Ctx::new(OutputSink::Sink);
    let before = nvs_runtime::budget::thread_live_bytes();
    let mut sftp = Sftp::over(&ctx, server(address), MEMBER).expect("the connection opens");
    let connection = nvs_runtime::budget::thread_live_bytes() - before;
    let mut download = sftp
        .read_from(&mut ctx, "big.bin", 0, MEMBER)
        .expect("a download");
    let mut transfer = 0;
    for _ in 0..16 {
        let chunk = download
            .next(&mut ctx, MEMBER)
            .expect("a chunk")
            .expect("bytes");
        transfer = transfer.max(nvs_runtime::budget::thread_live_bytes() - before - connection);
        drop(chunk);
    }
    drop(download);
    drop(sftp);
    drop(ctx);
    drop(thread.join());
    // The figures in `rule:core-classes/file-transfer` § *What it spends*: 36 KiB and 196 KiB
    // measured on loopback. A transfer's bound is its whole pipeline, which a slower network
    // fills.
    assert!(
        connection < 64 << 10,
        "one SFTP connection holds {connection} bytes"
    );
    assert!(
        transfer < (2 << 20) + (512 << 10),
        "one SFTP transfer holds {transfer} bytes"
    );
}
