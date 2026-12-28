//! `Core\FileTransfer` — reads and writes the files of a remote folder an operator named in a
//! `[file_transfer.<name>]` block (`rule:core-classes/file-transfer`).
//!
//! `rule:core-api/tier-roster` places the class Native, as `Core\Imap` is, because it waits on the
//! outside world. A program names the block and nothing else, and `[capabilities.file_transfer]
//! connect` grants it by name, so no value a request carries can choose a host, a port or a
//! credential. The block name is a [`Qual::Sink`] for `Core\Mail`'s reason: a `tainted` name is
//! input choosing between deployments.
//!
//! **One API over every backend.** `Core\FileTransfer::open` returns a `Connection`, and the block's
//! `protocol` says what is behind it. Each backend implements [`Transport`], and this module does
//! everything that is the same for all of them: the grant, the path judge, the atomic write and its
//! part file, the listing and the walk, the chunks of a download, and the classes a program sees.
//! [`directory`] is the backend of a `directory` block, [`ftp`] of an `ftps` or `ftp` block, and
//! [`sftp`] of an `sftp` block.
//!
//! **Every path is judged before it is joined** ([`judge`]), before any backend sees it: split on
//! `/`, a part that is empty or `..`, or has a NUL, CR or LF, is a `RuntimeError`, and so is a path
//! that starts with `/`. A backend gets the judged path, relative to the block's root and written
//! with `/`, and joins it to the root itself.
//!
//! **One connection per `open`, released with the request.** The connection is filed with
//! [`Ctx::hold_open_connection`] under no memo. A server block's connection carries a lease of
//! its block's pool ([`pool`]), so the request's teardown, or `close()` before it, gives it back
//! to the pool when nothing the request began on it is open, and closes it otherwise. A directory
//! block's connection has no lease and is dropped. A [`Held`]'s backend is taken out of it for the
//! length of each call ([`with_transport`]), so a backend reads `ctx` through the doors while it
//! runs.
//!
//! **What it spends:** per connection, what its backend holds; a directory holds its path. A
//! listing or walk holds the listings of the folders on its current path. A download holds one
//! open file and one chunk of at most [`CHUNK`] bytes. A write holds one chunk of its source.
//! `readBytes` holds the whole file, and throws before it reads one byte when the file is larger
//! than the memory the request has left.

use std::time::{Duration, SystemTime};

use nvs_config::capability::Scope;
use nvs_config::file_transfer::Protocol;
use nvs_runtime::{Ctx, Fault, ObjHeader, Tag, ThrownClass, Value};

use crate::registry::{
    ClassDoc, Const, CoreClass, CoreMethod, CoreTy, ErrorDoc, MethodDoc, ParamDoc, Qual, TextOrigin,
};

mod directory;
// `pub(crate)` for `crate::fuzz`, which reads FTP replies and listings through it.
pub(crate) mod ftp;
mod pool;
mod sftp;

use directory::Directory;

/// The class name, as an error names it.
pub(crate) const NAME: &str = r"Core\FileTransfer";
/// `Core\FileTransfer\Connection`.
pub(crate) const CONNECTION_NAME: &str = r"Core\FileTransfer\Connection";
/// `Core\FileTransfer\Entry`.
pub(crate) const ENTRY_NAME: &str = r"Core\FileTransfer\Entry";
/// `Core\FileTransfer\Listing`.
pub(crate) const LISTING_NAME: &str = r"Core\FileTransfer\Listing";
/// `Core\FileTransfer\Walk`.
pub(crate) const WALK_NAME: &str = r"Core\FileTransfer\Walk";
/// `Core\FileTransfer\Chunks`.
pub(crate) const CHUNKS_NAME: &str = r"Core\FileTransfer\Chunks";

/// Each member, as its errors name it.
const OPEN: &str = r"Core\FileTransfer::open";
const LIST: &str = r"Core\FileTransfer\Connection::list";
const WALK: &str = r"Core\FileTransfer\Connection::walk";
const EXISTS: &str = r"Core\FileTransfer\Connection::exists";
const METADATA: &str = r"Core\FileTransfer\Connection::metadata";
const READ_BYTES: &str = r"Core\FileTransfer\Connection::readBytes";
const READ_STREAM: &str = r"Core\FileTransfer\Connection::readStream";
const WRITE: &str = r"Core\FileTransfer\Connection::write";
const APPEND: &str = r"Core\FileTransfer\Connection::append";
const MOVE: &str = r"Core\FileTransfer\Connection::move";
const REMOVE: &str = r"Core\FileTransfer\Connection::remove";
const MAKE_DIRECTORY: &str = r"Core\FileTransfer\Connection::makeDirectory";
const REMOVE_DIRECTORY: &str = r"Core\FileTransfer\Connection::removeDirectory";
const SET_PERMISSIONS: &str = r"Core\FileTransfer\Connection::setPermissions";
const SET_MODIFIED_AT: &str = r"Core\FileTransfer\Connection::setModifiedAt";
const CLOSE: &str = r"Core\FileTransfer\Connection::close";

/// The most bytes one chunk of `readStream` has: 64 KiB, the chunk every `Core` stream reads.
pub(crate) const CHUNK: usize = 64 << 10;

/// The deepest folder a `walk` enters below its start, as `Core\IO::walk` bounds its own. A
/// server can nest folders without end, and each level holds a listing.
pub(crate) const MAX_DEPTH: usize = 64;

/// The slot of [`CONNECTION`] that holds the connection's key.
const HANDLE: usize = 0;
/// The slot of [`CONNECTION`] that holds the block's name.
const BLOCK: usize = 1;

/// The slot of [`LISTING`], [`WALK_CLASS`] and [`CHUNKS`] that holds the key of their state,
/// `0` once it has ended.
const STATE: usize = 0;
/// The slot of [`LISTING`], [`WALK_CLASS`] and [`CHUNKS`] that holds what the last `advance()`
/// gave.
const CURRENT: usize = 1;

/// [`ENTRY`]'s slots.
const ENTRY_PATH: usize = 0;
/// See [`ENTRY_PATH`].
const ENTRY_RELATIVE: usize = 1;
/// See [`ENTRY_PATH`].
const ENTRY_KIND: usize = 2;
/// See [`ENTRY_PATH`].
const ENTRY_SIZE: usize = 3;
/// See [`ENTRY_PATH`].
const ENTRY_MODIFIED: usize = 4;
/// See [`ENTRY_PATH`].
const ENTRY_PERMISSIONS: usize = 5;

/// `$content` of `write` and `append`: every source
/// `rule:core-api/a-member-takes-the-source-the-program-holds` names.
const CONTENT: CoreTy = CoreTy::Union(&[
    CoreTy::Alias(
        r"Core\Bytes::Source",
        &CoreTy::Union(&[
            CoreTy::Blob(Qual::Neutral),
            CoreTy::Instance(crate::io::FILE_NAME),
            CoreTy::Instance(crate::request::PART_NAME),
            CoreTy::Instance(crate::request::BODY_STREAM_NAME),
        ]),
    ),
    CoreTy::Alias(
        r"Core\Bytes::Chunks",
        &CoreTy::Iterated(&CoreTy::TaintedBytes),
    ),
]);

/// A path on the server, relative to the block's `root`: a [`Qual::Sink`], so a `tainted` path
/// does not compile, as a `Core\IO` path does not.
///
/// It is [`CoreTy::Text`] and not [`CoreTy::Path`], which makes a relative string literal absolute
/// against the folder of the file that wrote it. That is right for a path on this machine and wrong
/// for one on the server, where [`judge`] refuses every absolute path.
const REMOTE_PATH: CoreTy = CoreTy::Text(Qual::Sink);

/// One instance member of [`CONNECTION`].
const fn member(
    name: &'static str,
    names: &'static [&'static str],
    params: &'static [CoreTy],
    defaults: &'static [Const],
    return_ty: CoreTy,
    symbol: &'static str,
    doc: &'static MethodDoc,
) -> CoreMethod {
    CoreMethod {
        name,
        names,
        params,
        defaults,
        return_ty,
        text: TextOrigin::Unmarked,
        symbol,
        doc: Some(doc),
    }
}

/// `Core\FileTransfer` — one static member.
// rank: 893
pub(crate) const CLASS: CoreClass = CoreClass {
    properties: &[],
    name: NAME,
    doc: Some(&CARD),
    methods: &[CoreMethod {
        name: "open",
        names: &["endpoint"],
        params: &[CoreTy::Text(Qual::Sink)],
        defaults: &[],
        return_ty: CoreTy::Instance(CONNECTION_NAME),
        text: TextOrigin::Unmarked,
        symbol: "nvs_core_file_transfer_open",
        doc: Some(&OPEN_DOC),
    }],
    instance: &[],
    slots: &[],
    constants: &[],
};

/// `Core\FileTransfer\Connection` — one open connection.
// rank: 894
pub(crate) const CONNECTION: CoreClass = CoreClass {
    properties: &[],
    name: CONNECTION_NAME,
    doc: Some(&CONNECTION_CARD),
    methods: &[],
    instance: &[
        member(
            "list",
            &["folder"],
            &[REMOTE_PATH],
            &[Const::Str("")],
            CoreTy::Instance(LISTING_NAME),
            "nvs_core_file_transfer_connection_list",
            &LIST_DOC,
        ),
        member(
            "walk",
            &["folder"],
            &[REMOTE_PATH],
            &[Const::Str("")],
            CoreTy::Instance(WALK_NAME),
            "nvs_core_file_transfer_connection_walk",
            &WALK_DOC,
        ),
        member(
            "exists",
            &["path"],
            &[REMOTE_PATH],
            &[],
            CoreTy::Bool,
            "nvs_core_file_transfer_connection_exists",
            &EXISTS_DOC,
        ),
        member(
            "metadata",
            &["path"],
            &[REMOTE_PATH],
            &[],
            CoreTy::Instance(ENTRY_NAME),
            "nvs_core_file_transfer_connection_metadata",
            &METADATA_DOC,
        ),
        member(
            "readBytes",
            &["path"],
            &[REMOTE_PATH],
            &[],
            CoreTy::TaintedBytes,
            "nvs_core_file_transfer_connection_read_bytes",
            &READ_BYTES_DOC,
        ),
        member(
            "readStream",
            &["path", "offset"],
            &[REMOTE_PATH, CoreTy::Uint],
            &[Const::Uint(0)],
            CoreTy::Instance(CHUNKS_NAME),
            "nvs_core_file_transfer_connection_read_stream",
            &READ_STREAM_DOC,
        ),
        member(
            "write",
            &["path", "content", "atomic"],
            &[REMOTE_PATH, CONTENT, CoreTy::Bool],
            &[Const::Bool(true)],
            CoreTy::Uint,
            "nvs_core_file_transfer_connection_write",
            &WRITE_DOC,
        ),
        member(
            "append",
            &["path", "content"],
            &[REMOTE_PATH, CONTENT],
            &[],
            CoreTy::Uint,
            "nvs_core_file_transfer_connection_append",
            &APPEND_DOC,
        ),
        member(
            "move",
            &["from", "to"],
            &[REMOTE_PATH, REMOTE_PATH],
            &[],
            CoreTy::Void,
            "nvs_core_file_transfer_connection_move",
            &MOVE_DOC,
        ),
        member(
            "remove",
            &["path"],
            &[REMOTE_PATH],
            &[],
            CoreTy::Void,
            "nvs_core_file_transfer_connection_remove",
            &REMOVE_DOC,
        ),
        member(
            "makeDirectory",
            &["path"],
            &[REMOTE_PATH],
            &[],
            CoreTy::Void,
            "nvs_core_file_transfer_connection_make_directory",
            &MAKE_DIRECTORY_DOC,
        ),
        member(
            "removeDirectory",
            &["path"],
            &[REMOTE_PATH],
            &[],
            CoreTy::Void,
            "nvs_core_file_transfer_connection_remove_directory",
            &REMOVE_DIRECTORY_DOC,
        ),
        member(
            "setPermissions",
            &["path", "mode"],
            &[REMOTE_PATH, CoreTy::Uint],
            &[],
            CoreTy::Void,
            "nvs_core_file_transfer_connection_set_permissions",
            &SET_PERMISSIONS_DOC,
        ),
        member(
            "setModifiedAt",
            &["path", "at"],
            &[REMOTE_PATH, CoreTy::Instance(crate::time::INSTANT_NAME)],
            &[],
            CoreTy::Void,
            "nvs_core_file_transfer_connection_set_modified_at",
            &SET_MODIFIED_AT_DOC,
        ),
        member(
            "close",
            &[],
            &[],
            &[],
            CoreTy::Void,
            "nvs_core_file_transfer_connection_close",
            &CLOSE_DOC,
        ),
    ],
    slots: &["handle", "block"],
    constants: &[],
};

/// One text member of [`ENTRY`]: the server chose the text, so it is `tainted`.
const fn entry_text_member(
    name: &'static str,
    symbol: &'static str,
    doc: &'static MethodDoc,
) -> CoreMethod {
    CoreMethod {
        name,
        names: &[],
        params: &[],
        defaults: &[],
        return_ty: CoreTy::Str,
        text: TextOrigin::Source,
        symbol,
        doc: Some(doc),
    }
}

/// `Core\FileTransfer\Entry` — one file, folder or link on the server.
// rank: 895
pub(crate) const ENTRY: CoreClass = CoreClass {
    properties: &[],
    name: ENTRY_NAME,
    doc: Some(&ENTRY_CARD),
    methods: &[],
    instance: &[
        entry_text_member("path", "nvs_core_file_transfer_entry_path", &ENTRY_PATH_DOC),
        entry_text_member(
            "relativePath",
            "nvs_core_file_transfer_entry_relative_path",
            &ENTRY_RELATIVE_PATH_DOC,
        ),
        entry_text_member("name", "nvs_core_file_transfer_entry_name", &ENTRY_NAME_DOC),
        member(
            "isFile",
            &[],
            &[],
            &[],
            CoreTy::Bool,
            "nvs_core_file_transfer_entry_is_file",
            &ENTRY_IS_FILE_DOC,
        ),
        member(
            "isDirectory",
            &[],
            &[],
            &[],
            CoreTy::Bool,
            "nvs_core_file_transfer_entry_is_directory",
            &ENTRY_IS_DIRECTORY_DOC,
        ),
        member(
            "isLink",
            &[],
            &[],
            &[],
            CoreTy::Bool,
            "nvs_core_file_transfer_entry_is_link",
            &ENTRY_IS_LINK_DOC,
        ),
        member(
            "size",
            &[],
            &[],
            &[],
            CoreTy::Nullable(&CoreTy::Uint),
            "nvs_core_file_transfer_entry_size",
            &ENTRY_SIZE_DOC,
        ),
        member(
            "modifiedAt",
            &[],
            &[],
            &[],
            CoreTy::Nullable(&CoreTy::Instance(crate::time::INSTANT_NAME)),
            "nvs_core_file_transfer_entry_modified_at",
            &ENTRY_MODIFIED_AT_DOC,
        ),
        member(
            "permissions",
            &[],
            &[],
            &[],
            CoreTy::Nullable(&CoreTy::Uint),
            "nvs_core_file_transfer_entry_permissions",
            &ENTRY_PERMISSIONS_DOC,
        ),
    ],
    slots: &[
        "path",
        "relative",
        "kind",
        "size",
        "modified",
        "permissions",
    ],
    constants: &[],
};

/// `Core\FileTransfer\Listing` — the entries of one folder, read while the loop runs. It has no
/// members: it is its own iterator, as `Core\IO\Walk` is.
// rank: 896
pub(crate) const LISTING: CoreClass = CoreClass {
    properties: &[],
    name: LISTING_NAME,
    doc: Some(&LISTING_CARD),
    methods: &[],
    instance: &[],
    slots: &["walker", "entry"],
    constants: &[],
};

/// `Core\FileTransfer\Walk` — every entry below a folder, read while the loop runs.
// rank: 897
pub(crate) const WALK_CLASS: CoreClass = CoreClass {
    properties: &[],
    name: WALK_NAME,
    doc: Some(&WALK_CARD),
    methods: &[],
    instance: &[],
    slots: &["walker", "entry"],
    constants: &[],
};

/// `Core\FileTransfer\Chunks` — the chunks of one download, read while the loop runs.
// rank: 898
pub(crate) const CHUNKS: CoreClass = CoreClass {
    properties: &[],
    name: CHUNKS_NAME,
    doc: Some(&CHUNKS_CARD),
    methods: &[],
    instance: &[],
    slots: &["reader", "chunk"],
    constants: &[],
};

/// The symbols of each iterator's `iterate()`, `advance()` and `current()`, reached by name
/// through [`crate::instance`]'s dispatch roster.
pub(crate) const LISTING_ITERATE_SYMBOL: &str = "nvs_core_file_transfer_listing_iterate";
/// See [`LISTING_ITERATE_SYMBOL`].
pub(crate) const LISTING_ADVANCE_SYMBOL: &str = "nvs_core_file_transfer_listing_advance";
/// See [`LISTING_ITERATE_SYMBOL`].
pub(crate) const LISTING_CURRENT_SYMBOL: &str = "nvs_core_file_transfer_listing_current";
/// See [`LISTING_ITERATE_SYMBOL`].
pub(crate) const WALK_ITERATE_SYMBOL: &str = "nvs_core_file_transfer_walk_iterate";
/// See [`LISTING_ITERATE_SYMBOL`].
pub(crate) const WALK_ADVANCE_SYMBOL: &str = "nvs_core_file_transfer_walk_advance";
/// See [`LISTING_ITERATE_SYMBOL`].
pub(crate) const WALK_CURRENT_SYMBOL: &str = "nvs_core_file_transfer_walk_current";
/// See [`LISTING_ITERATE_SYMBOL`].
pub(crate) const CHUNKS_ITERATE_SYMBOL: &str = "nvs_core_file_transfer_chunks_iterate";
/// See [`LISTING_ITERATE_SYMBOL`].
pub(crate) const CHUNKS_ADVANCE_SYMBOL: &str = "nvs_core_file_transfer_chunks_advance";
/// See [`LISTING_ITERATE_SYMBOL`].
pub(crate) const CHUNKS_CURRENT_SYMBOL: &str = "nvs_core_file_transfer_chunks_current";

// The reference cards — `rule:core-api/reference-card`.

const CARD: ClassDoc = ClassDoc {
    short: "Reads and writes files on an SFTP, FTPS or FTP server. The server and the sign-in \
            are set in a `[file_transfer.<name>]` block of `nvs.toml`, and your program names \
            the block.",
};

const OPEN_DOC: MethodDoc = MethodDoc {
    short: "Connects to the server of the block `[file_transfer.<endpoint>]` in `nvs.toml`. A \
            block with a `directory` line opens a folder on disk in place of a server. The \
            connection is closed when the request or the script ends.",
    params: &[ParamDoc {
        name: "endpoint",
        desc: "The name of the block, such as `partner` for `[file_transfer.partner]`. It must \
               be listed in `[capabilities.file_transfer] connect`.",
        shape: &[],
    }],
    ret: "The open connection.",
    errors: &[
        ErrorDoc {
            error: "RuntimeError",
            desc: "The name is not listed in `[capabilities.file_transfer] connect`, no block \
                   has that name, or the block sets no `protocol` and no `directory`.",
        },
        ErrorDoc {
            error: "IOError",
            desc: "The server cannot be reached or does not accept the sign-in, or the \
                   `directory` of the block does not exist. Or the server does not answer within \
                   the `timeout` of the block, which is 30 seconds by default. Or all \
                   connections of the block stay busy for too long. The settings `max` and \
                   `acquire` in `[file_transfer.<endpoint>.pool]` limit the number of \
                   connections for each CPU core and the time to wait for a free one. On a \
                   server, the error is also thrown when the request already has too many files, \
                   connections and pipes open.",
        },
    ],
};

const CONNECTION_CARD: ClassDoc = ClassDoc {
    short: "An open connection that `Core\\FileTransfer::open` returns. Every path is relative to the block's `root`, or to its `directory`, and uses \
                   `/` between folders.",
};

/// The `path` parameter of every member that takes one.
const PATH_PARAM: ParamDoc = ParamDoc {
    name: "path",
    desc: "The path, such as `in/orders.csv`. It is relative to the folder `root` of the \
           `[file_transfer.<name>]` block in `nvs.toml`. A block can also have a `directory` (a \
           folder on disk that replaces the server). The path is then relative to the \
           `directory`.",
    shape: &[],
};

/// The `RuntimeError` of a path that is not allowed.
const PATH_ERROR: ErrorDoc = ErrorDoc {
    error: "RuntimeError",
    desc: "The path starts with `/`, has an empty part or a `..` part, or has a NUL, CR or LF \
           character.",
};

/// The `LogicError` of a connection that `close` ended.
const CLOSED_ERROR: ErrorDoc = ErrorDoc {
    error: "LogicError",
    desc: "The connection is closed.",
};

const LIST_DOC: MethodDoc = MethodDoc {
    short: "Lists the files and folders in the folder `$folder`. The list does not include `.`, \
            `..` or a name that contains `/`. Use it in a `foreach` loop.",
    params: &[ParamDoc {
        name: "folder",
        desc: "The folder, relative to the `root` or the `directory` of the \
               `[file_transfer.<name>]` block in `nvs.toml`. An empty string is that folder \
               itself.",
        shape: &[],
    }],
    ret: "One `Core\\FileTransfer\\Entry` per item, in the order the server sends them. The \
          server sends the names, so they are `tainted` (data from outside your program).",
    errors: &[
        PATH_ERROR,
        ErrorDoc {
            error: "IOError",
            desc: "The folder does not exist, or the server does not answer. Over FTPS, a server \
                   must end the list with the TLS message `close_notify`. Without it, `list` \
                   throws this error, because the end of the list may be missing.",
        },
        CLOSED_ERROR,
    ],
};

const WALK_DOC: MethodDoc = MethodDoc {
    short: "Gives every file and folder below the folder `$folder`. Use it in a `foreach` loop. \
            Each step reads at most one folder. A symbolic link is one item, and the loop does \
            not read the folder it points to. The loop does not give `.`, `..` or a name that \
            contains `/`.",
    params: &[ParamDoc {
        name: "folder",
        desc: "The folder, relative to the `root` or the `directory` of the \
               `[file_transfer.<name>]` block in `nvs.toml`. An empty string is that folder \
               itself.",
        shape: &[],
    }],
    ret: "One `Core\\FileTransfer\\Entry` per item. The loop gives a folder first and then \
          everything in it. The items of one folder come in name order.",
    errors: &[
        PATH_ERROR,
        ErrorDoc {
            error: "IOError",
            desc: "The folder `$folder` does not exist, or the server does not answer. The loop \
                   also throws it when it reaches a folder that is more than 64 levels below \
                   `$folder` or no longer exists. Over FTPS, a server must end each list of a \
                   folder with the TLS message `close_notify`. Without it, the walk throws this \
                   error.",
        },
        CLOSED_ERROR,
    ],
};

const EXISTS_DOC: MethodDoc = MethodDoc {
    short: "Checks whether a file, folder or link exists at `$path`.",
    params: &[PATH_PARAM],
    ret: "`true` when something exists at the path, else `false`.",
    errors: &[
        PATH_ERROR,
        ErrorDoc {
            error: "IOError",
            desc: "The server does not answer.",
        },
        CLOSED_ERROR,
    ],
};

const METADATA_DOC: MethodDoc = MethodDoc {
    short: "Reads the size, the modified time, the permissions and the kind of `$path`.",
    params: &[PATH_PARAM],
    ret: "A `Core\\FileTransfer\\Entry` with these values. Here, its methods `path()` and \
                   `relativePath()` both return the same path.",
    errors: &[
        PATH_ERROR,
        ErrorDoc {
            error: "IOError",
            desc: "Nothing exists at the path, or the server does not answer.",
        },
        CLOSED_ERROR,
    ],
};

const READ_BYTES_DOC: MethodDoc = MethodDoc {
    short: "Reads the whole file `$path`.",
    params: &[PATH_PARAM],
    ret: "The content. The server sent it, so it is `tainted` (data from outside your program).",
    errors: &[
        PATH_ERROR,
        ErrorDoc {
            error: "IOError",
            desc: "The file does not exist, or the server does not answer. `readBytes` also \
                   throws this error when the file is larger than the memory the request can \
                   still use under its memory limit. For such a file, use `readStream`. If the \
                   server gives the correct size of the file, the error comes before the \
                   download. Otherwise, it comes during the download. Over FTPS, a server must \
                   end the download with the TLS message `close_notify`. Without it, `readBytes` \
                   throws this error, because the end of the file may be missing.",
        },
        CLOSED_ERROR,
    ],
};

const READ_STREAM_DOC: MethodDoc = MethodDoc {
    short: "Reads the file `$path` in chunks of at most 64 KiB. Use it in a `foreach` loop, or \
            pass it to a method that takes chunks of bytes (`Core\\Bytes::Chunks`), such as \
            `Core\\Csv::rows`.",
    params: &[
        PATH_PARAM,
        ParamDoc {
            name: "offset",
            desc: "The position of the first byte to read. The default is `0`. To continue a \
                   download that stopped, pass the number of bytes you already have. If that is \
                   the whole file, the loop gets no chunks.",
            shape: &[],
        },
    ],
    ret: "The chunks. The server sent them, so they are `tainted`.",
    errors: &[
        PATH_ERROR,
        ErrorDoc {
            error: "IOError",
            desc: "The file does not exist, or the server does not answer. On FTP and FTPS, \
                   another call on the same connection during the loop ends the download. Then \
                   the next chunk throws this error. Over FTPS, a server must end the download \
                   with the TLS message `close_notify`. Without it, the loop throws this error, \
                   because the end of the file may be missing.",
        },
        CLOSED_ERROR,
    ],
};

/// The `content` parameter of `write` and `append`.
const CONTENT_PARAM: ParamDoc = ParamDoc {
    name: "content",
    desc: "The bytes to write. It can be a `bytes` value, an open `Core\\IO\\File` or an \
           uploaded file. It can also be the request body, or chunks such as an array of \
           `bytes` values.",
    shape: &[],
};

const WRITE_DOC: MethodDoc = MethodDoc {
    short: "Writes `$content` to the file `$path`. A file that is there already is replaced.",
    params: &[
        PATH_PARAM,
        CONTENT_PARAM,
        ParamDoc {
            name: "atomic",
            desc: "With `true`, the content is written to a file `<name>.<16 hex digits>.part` \
                   in the same folder first. When all of it is written, that file is renamed \
                   to `$path`. So nobody reads half a file. If the write fails, the part file \
                   is deleted. With `false`, the content is written to `$path` directly.",
            shape: &[],
        },
    ],
    ret: "The number of bytes written.",
    errors: &[
        PATH_ERROR,
        ErrorDoc {
            error: "IOError",
            desc: "The folder does not exist, the server does not allow the write, or the \
                   server does not answer.",
        },
        CLOSED_ERROR,
    ],
};

const APPEND_DOC: MethodDoc = MethodDoc {
    short: "Writes `$content` at the end of the file `$path`. A file that is not there yet is \
            created. To continue an upload that stopped, read the size of the file with \
            `metadata($path)->size()`. Then call `append` with the rest of your content, \
                   from that position on.",
    params: &[PATH_PARAM, CONTENT_PARAM],
    ret: "The number of bytes written.",
    errors: &[
        PATH_ERROR,
        ErrorDoc {
            error: "IOError",
            desc: "The folder does not exist, the server does not allow the write, or the \
                   server does not answer.",
        },
        CLOSED_ERROR,
    ],
};

const MOVE_DOC: MethodDoc = MethodDoc {
    short: "Renames or moves `$from` to `$to`. `$to` can be in another folder. A file at `$to` \
            is replaced.",
    params: &[
        ParamDoc {
            name: "from",
            desc: "The path of the file or folder to rename.",
            shape: &[],
        },
        ParamDoc {
            name: "to",
            desc: "Its new path. The folder of the new path must exist.",
            shape: &[],
        },
    ],
    ret: "Nothing.",
    errors: &[
        PATH_ERROR,
        ErrorDoc {
            error: "IOError",
            desc: "Nothing exists at `$from`, the folder of `$to` does not exist, or the \
                   server does not answer.",
        },
        CLOSED_ERROR,
    ],
};

const REMOVE_DOC: MethodDoc = MethodDoc {
    short: "Deletes the file `$path`. To delete a folder, call `removeDirectory`.",
    params: &[PATH_PARAM],
    ret: "Nothing.",
    errors: &[
        PATH_ERROR,
        ErrorDoc {
            error: "IOError",
            desc: "The file does not exist, the path is a folder, the server does not allow the \
                   deletion, or the server does not answer.",
        },
        CLOSED_ERROR,
    ],
};

const MAKE_DIRECTORY_DOC: MethodDoc = MethodDoc {
    short: "Creates the folder `$path`, and each folder above it that does not exist. A folder \
            that exists already is not an error.",
    params: &[ParamDoc {
        name: "path",
        desc: "The path of the folder, relative to the block's `root`.",
        shape: &[],
    }],
    ret: "Nothing.",
    errors: &[
        PATH_ERROR,
        ErrorDoc {
            error: "IOError",
            desc: "A file exists at the path or above it, the server does not allow it, or the \
                   server does not answer.",
        },
        CLOSED_ERROR,
    ],
};

const REMOVE_DIRECTORY_DOC: MethodDoc = MethodDoc {
    short: "Deletes the empty folder `$path`. To delete a folder that is not empty, delete \
            everything in it first.",
    params: &[ParamDoc {
        name: "path",
        desc: "The path of the folder, relative to the block's `root`.",
        shape: &[],
    }],
    ret: "Nothing.",
    errors: &[
        PATH_ERROR,
        ErrorDoc {
            error: "IOError",
            desc: "The folder does not exist or is not empty, the path is a file, or the server \
                   does not answer.",
        },
        CLOSED_ERROR,
    ],
};

const SET_PERMISSIONS_DOC: MethodDoc = MethodDoc {
    short: "Sets the permissions of the file `$path`, such as `0o644`.",
    params: &[
        PATH_PARAM,
        ParamDoc {
            name: "mode",
            desc: "The Unix permission bits, such as `0o644` for a file everybody can read and \
                   only the owner can write. The mode goes from `0o0` to `0o7777`, and a \
                   larger mode throws a `RuntimeError`. On Windows, a `directory` block uses \
                   only the bit `0o200`, which lets the owner write the file. When this bit is \
                   not set, the file is read-only.",
            shape: &[],
        },
    ],
    ret: "Nothing.",
    errors: &[
        PATH_ERROR,
        ErrorDoc {
            error: "IOError",
            desc: "The file does not exist, the server does not support setting permissions, \
                   or the server does not answer. A `directory` block also throws this error \
                   when the path is a folder.",
        },
        CLOSED_ERROR,
    ],
};

const SET_MODIFIED_AT_DOC: MethodDoc = MethodDoc {
    short: "Sets the modified time of the file `$path`.",
    params: &[
        PATH_PARAM,
        ParamDoc {
            name: "at",
            desc: "The new modified time.",
            shape: &[],
        },
    ],
    ret: "Nothing.",
    errors: &[
        PATH_ERROR,
        ErrorDoc {
            error: "IOError",
            desc: "The file does not exist, the server does not support setting the time, or \
                   the server does not answer. A `directory` block also throws this error when \
                   the path is a folder.",
        },
        CLOSED_ERROR,
    ],
};

const CLOSE_DOC: MethodDoc = MethodDoc {
    short: "Closes the connection now. Without `close`, it is closed when the request or the \
            script ends. Closing it twice is not an error.",
    params: &[],
    ret: "Nothing.",
    errors: &[],
};

const ENTRY_CARD: ClassDoc = ClassDoc {
    short: "One file, folder or link on the server, which `list`, `walk` and `metadata` give. \
            The server sends the names, so every text is `tainted`.",
};

const ENTRY_PATH_DOC: MethodDoc = MethodDoc {
    short: "Returns the path relative to the block's `root`. The server sends it, so it is \
            `tainted`. To use it as a local path, check it with `Core\\IO::within`. To pass it \
            to a method of the connection, check it yourself, and then call \
            `Core\\Taint::assertTrusted`.",
    params: &[],
    ret: "The path, with `/` between folders.",
    errors: &[],
};

const ENTRY_RELATIVE_PATH_DOC: MethodDoc = MethodDoc {
    short: "Returns the path relative to the folder that `list` or `walk` started in.",
    params: &[],
    ret: "The path, with `/` between folders. For `metadata`, it is the same as `path()`.",
    errors: &[],
};

const ENTRY_NAME_DOC: MethodDoc = MethodDoc {
    short: "Returns the last part of the path, such as `orders.csv`.",
    params: &[],
    ret: "The name.",
    errors: &[],
};

const ENTRY_IS_FILE_DOC: MethodDoc = MethodDoc {
    short: "Checks whether the entry is a file.",
    params: &[],
    ret: "`true` for a file. A link is not a file.",
    errors: &[],
};

const ENTRY_IS_DIRECTORY_DOC: MethodDoc = MethodDoc {
    short: "Checks whether the entry is a folder.",
    params: &[],
    ret: "`true` for a folder. A link is not a folder.",
    errors: &[],
};

const ENTRY_IS_LINK_DOC: MethodDoc = MethodDoc {
    short: "Checks whether the entry is a symbolic link.",
    params: &[],
    ret: "`true` for a link.",
    errors: &[],
};

const ENTRY_SIZE_DOC: MethodDoc = MethodDoc {
    short: "Returns the size of the file in bytes.",
    params: &[],
    ret: "The size, or `null` when the server does not send it. A folder's size is `null`.",
    errors: &[],
};

const ENTRY_MODIFIED_AT_DOC: MethodDoc = MethodDoc {
    short: "Returns the time the file or folder was last changed.",
    params: &[],
    ret: "The time, or `null` when the server does not send it.",
    errors: &[],
};

const ENTRY_PERMISSIONS_DOC: MethodDoc = MethodDoc {
    short: "Returns the Unix permission bits, such as `0o644`.",
    params: &[],
    ret: "The bits, or `null` when the server does not send them. A `directory` block on \
          Windows returns `null`.",
    errors: &[],
};

const LISTING_CARD: ClassDoc = ClassDoc {
    short: "The files and folders of one folder, which `list` returns. Use it in a `foreach` \
            loop. Each step gives one `Core\\FileTransfer\\Entry`.",
};

const WALK_CARD: ClassDoc = ClassDoc {
    short: "Every file and folder below a folder, which `walk` returns. Use it in a `foreach` \
            loop. Each step reads at most one folder and gives one `Core\\FileTransfer\\Entry`.",
};

const CHUNKS_CARD: ClassDoc = ClassDoc {
    short: "The content of a file in chunks of at most 64 KiB, which `readStream` returns. Use \
            it in a `foreach` loop. Each step reads one chunk.",
};

/// What a name on the server is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    File,
    Directory,
    Link,
    /// A device, a socket or anything else that is none of the three.
    Other,
}

impl Kind {
    /// The `int` an [`ENTRY`]'s kind slot holds.
    const fn code(self) -> i64 {
        match self {
            Self::File => 0,
            Self::Directory => 1,
            Self::Link => 2,
            Self::Other => 3,
        }
    }
}

/// One name a backend lists or reads the attributes of.
#[derive(Clone, Debug)]
pub(crate) struct Item {
    /// The name, without its folder.
    pub(crate) name: String,
    pub(crate) kind: Kind,
    /// The size in bytes, `None` where the server did not send it.
    pub(crate) size: Option<u64>,
    pub(crate) modified: Option<SystemTime>,
    /// The Unix permission bits.
    pub(crate) permissions: Option<u32>,
}

/// How [`Transport::write_to`] opens its file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WriteMode {
    /// A new file. A name that is there already fails: the atomic write's part file.
    New,
    /// The file, emptied first when it is there.
    Replace,
    /// The end of the file, created when it is not there.
    Append,
}

/// One backend: what a `[file_transfer.<name>]` block reaches.
///
/// Every path a backend gets was judged by [`judge`]: relative to the block's root, with `/`
/// between its parts, and the empty string for the root. The backend joins it to its root.
/// Each call gets `ctx`, because the backend was taken out of its [`Held`] for the call.
pub(crate) trait Transport: std::fmt::Debug {
    /// The items of `folder`, without `.` and `..`, in the server's order.
    fn list(&mut self, ctx: &mut Ctx, folder: &str, member: &str) -> Result<Vec<Item>, Fault>;
    /// The attributes of `path`, `None` when nothing is there. The item's name is `path`'s last
    /// part.
    fn stat(&mut self, ctx: &mut Ctx, path: &str, member: &str) -> Result<Option<Item>, Fault>;
    /// A download of `path` from `offset`.
    fn read_from(
        &mut self,
        ctx: &mut Ctx,
        path: &str,
        offset: u64,
        member: &str,
    ) -> Result<Box<dyn Download>, Fault>;
    /// An upload to `path`.
    fn write_to(
        &mut self,
        ctx: &mut Ctx,
        path: &str,
        mode: WriteMode,
        member: &str,
    ) -> Result<Box<dyn Upload>, Fault>;
    /// Renames `from` to `to`, replacing a file at `to`.
    fn rename(&mut self, ctx: &mut Ctx, from: &str, to: &str, member: &str) -> Result<(), Fault>;
    /// Removes the file `path`.
    fn remove(&mut self, ctx: &mut Ctx, path: &str, member: &str) -> Result<(), Fault>;
    /// Makes the folder `path` and every missing folder above it.
    fn make_directory(&mut self, ctx: &mut Ctx, path: &str, member: &str) -> Result<(), Fault>;
    /// Removes the empty folder `path`.
    fn remove_directory(&mut self, ctx: &mut Ctx, path: &str, member: &str) -> Result<(), Fault>;
    /// Sets the permission bits of `path`.
    fn set_permissions(
        &mut self,
        ctx: &mut Ctx,
        path: &str,
        mode: u32,
        member: &str,
    ) -> Result<(), Fault>;
    /// Sets the modified time of `path`.
    fn set_modified(
        &mut self,
        ctx: &mut Ctx,
        path: &str,
        at: SystemTime,
        member: &str,
    ) -> Result<(), Fault>;
    /// Whether the connection may wait in its block's pool for the next request: nothing a
    /// request began on it is still open, and it did not fail. A backend with no pool says no.
    fn is_poolable(&self) -> bool {
        false
    }
    /// Readies a kept connection for the next request with one round trip. An error means the
    /// connection cannot be used again, and it is closed.
    fn reset(&mut self, _ctx: &mut Ctx, _member: &str) -> Result<(), Fault> {
        Ok(())
    }
}

/// One download a backend began. It is filed on the request while its chunks are read.
pub(crate) trait Download: std::fmt::Debug {
    /// The next chunk, at most [`CHUNK`] bytes, or `None` at the end of the file.
    fn next(&mut self, ctx: &mut Ctx, member: &str) -> Result<Option<Vec<u8>>, Fault>;
}

/// One upload a backend began.
pub(crate) trait Upload {
    /// Sends `bytes`.
    fn write(&mut self, ctx: &mut Ctx, bytes: &[u8], member: &str) -> Result<(), Fault>;
    /// Ends the upload once the server has every byte.
    fn finish(self: Box<Self>, ctx: &mut Ctx, member: &str) -> Result<(), Fault>;
}

/// One open connection, as a request holds it.
pub(crate) struct Held {
    /// The backend, `None` while a call has it out ([`with_transport`]).
    transport: Option<Box<dyn Transport>>,
}

impl std::fmt::Debug for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Held")
            .field("transport", &self.transport)
            .finish()
    }
}

impl nvs_runtime::HeldConnection for Held {
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn into_any(self: Box<Self>) -> Box<dyn std::any::Any> {
        self
    }

    /// [`Transport::is_poolable`] of the backend. A backend a call still has out is not.
    fn is_poolable(&self) -> bool {
        self.transport
            .as_ref()
            .is_some_and(|transport| transport.is_poolable())
    }
}

/// Runs `run` over the backend of connection `key`, taken out of its [`Held`] for the call and
/// put back after it, so the backend reads `ctx` while it runs.
///
/// # Errors
///
/// A `LogicError` for a connection that is closed, and whatever `run` returns.
fn with_transport<R>(
    ctx: &mut Ctx,
    key: u64,
    member: &str,
    run: impl FnOnce(&mut dyn Transport, &mut Ctx) -> Result<R, Fault>,
) -> Result<R, Fault> {
    let mut transport = held(ctx, key, member)?
        .transport
        .take()
        .ok_or_else(|| Fault::fatal(format!("{member}: the connection is in use by a call")))?;
    let out = run(transport.as_mut(), ctx);
    // A connection the call closed stays closed, and its backend is dropped here.
    if let Ok(held) = held(ctx, key, member) {
        held.transport = Some(transport);
    }
    out
}

/// The connection the request holds under `key`.
///
/// # Errors
///
/// A `LogicError` for a key that names no open connection: `close()` ended it.
fn held<'c>(ctx: &'c mut Ctx, key: u64, member: &str) -> Result<&'c mut Held, Fault> {
    ctx.open_connection_mut(key)
        .and_then(|conn| conn.as_any_mut().downcast_mut::<Held>())
        .ok_or_else(|| {
            Fault::thrown_as(
                ThrownClass::Logic,
                format!("{member}: this connection is closed"),
            )
        })
}

/// An `IOError` with `message`.
pub(crate) fn io(message: String) -> Fault {
    Fault::thrown_as(ThrownClass::Io, message)
}

/// The most bytes a path may have, which is the longest path Linux takes (`PATH_MAX`).
const LONGEST_PATH: usize = 4096;

/// `written` as a path relative to the block's root, with every part checked
/// (`rule:core-classes/file-transfer` § *Paths are judged before they are joined*). The empty
/// string is the root, and only a folder parameter takes it (`folder`).
///
/// # Errors
///
/// A catchable `RuntimeError` for a path longer than [`LONGEST_PATH`], for one that starts with
/// `/`, for an empty part or a `..` part, and for a NUL, CR or LF anywhere. CR and LF matter most
/// on FTP, where a path is part of a command line.
pub(crate) fn judge(written: &str, folder: bool, member: &str) -> Result<String, Fault> {
    let refused = |why: &str| {
        Fault::thrown(format!(
            "{member}: the path {} is not allowed: {why}",
            shown(written)
        ))
    };
    if written.is_empty() {
        return if folder {
            Ok(String::new())
        } else {
            Err(refused(
                "it is empty, and a file path names a file below the block's `root`",
            ))
        };
    }
    // Every later step copies the path, and so does each error. A path over the limit is not
    // copied into this one.
    if written.len() > LONGEST_PATH {
        return Err(Fault::thrown(format!(
            "{member}: a path of {} bytes is not allowed: a path has at most {LONGEST_PATH} bytes",
            written.len()
        )));
    }
    if written.contains(['\0', '\r', '\n']) {
        return Err(refused("it has a NUL, CR or LF character"));
    }
    if written.starts_with('/') {
        return Err(refused(
            "it starts with `/`, and every path is relative to the block's `root`",
        ));
    }
    for part in written.split('/') {
        if part.is_empty() {
            return Err(refused(
                "it has an empty part between two `/`, or ends with `/`",
            ));
        }
        if part == ".." {
            return Err(refused(
                "it has a `..` part, and a path cannot leave the block's `root`",
            ));
        }
    }
    Ok(written.to_owned())
}

/// `text` quoted for an error, with a control character written as its escape, so a CR or LF in
/// a refused path does not break the message into lines. A text longer than
/// [`nvs_runtime::SERVER_TEXT_BYTES`], such as a server's name for a folder, is cut there.
fn shown(text: &str) -> String {
    format!("{:?}", nvs_runtime::server_text(text).to_string())
}

/// `folder` and `name` joined with `/`, where an empty `folder` is the root.
pub(crate) fn joined(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}

/// The last part of `path`.
fn last_part(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// The name of the part file an atomic write of `path` writes first: `<name>.<16 hex>.part` in
/// the same folder.
fn part_path(path: &str) -> Result<String, Fault> {
    use ring::rand::SecureRandom;
    let mut random = [0_u8; 8];
    ring::rand::SystemRandom::new()
        .fill(&mut random)
        .map_err(|_| Fault::fatal(format!("{WRITE}: the system has no random source")))?;
    let hex: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(format!("{path}.{hex}.part"))
}

/// The most bytes `readBytes` may allocate for its result now: the memory the request has left,
/// without the one chunk that is read beside the result.
fn headroom() -> usize {
    nvs_runtime::budget::headroom().map_or(usize::MAX, |room| room.saturating_sub(CHUNK))
}

/// `Core\FileTransfer::open`'s body: the key the new connection is held under.
///
/// The grant is asked first, so a program with no grant learns nothing about which blocks exist.
/// A `directory` block needs `fs.read` for its folder, and the folder must exist.
fn open(ctx: &mut Ctx, endpoint: &str) -> Result<u64, Fault> {
    nvs_runtime::capability::require(
        ctx,
        nvs_config::Cap::FileTransferConnect,
        Scope::Name(endpoint),
        OPEN,
    )?;
    let block = ctx.config().and_then(|config| {
        config
            .snapshot()
            .config
            .file_transfer
            .get(endpoint)
            .cloned()
    });
    // A table with no key is dropped when the settings load, so an empty block reaches this
    // branch too, and the message names what the block lacks.
    let Some(block) = block else {
        return Err(Fault::thrown(format!(
            "{OPEN}: no `[file_transfer.{endpoint}]` block sets `protocol` or `directory`, so \
             there is no connection of that name to open",
            endpoint = nvs_runtime::quoted(endpoint)
        )));
    };
    // The pool's `max` bounds no `directory` block and none with `pool = false`.
    ctx.room_for_handle(OPEN)?;
    let protocol = match nvs_config::file_transfer::protocol_of(&block) {
        None => {
            return Err(Fault::thrown(format!(
                "{OPEN}: `[file_transfer.{endpoint}]` sets no `protocol` and no `directory`, so \
                 there is no server to connect to",
                endpoint = nvs_runtime::quoted(endpoint)
            )));
        }
        Some(Protocol::Directory) => {
            let root = std::path::PathBuf::from(block.directory.unwrap_or_default());
            let held = Held {
                transport: Some(Box::new(Directory::open(ctx, root, endpoint, OPEN)?)),
            };
            return Ok(ctx.hold_open_connection(None, None, Box::new(held)));
        }
        Some(protocol) => protocol,
    };
    let generation = ctx
        .config()
        .map(|config| std::sync::Arc::clone(config.snapshot()));
    let ticket = pool::ticket(generation.as_ref(), endpoint, &block);
    let timeout = nvs_config::file_transfer::timeout_for(
        endpoint,
        &block,
        &std::collections::BTreeMap::new(),
    )
    .unwrap_or(nvs_config::defaults::FILE_TRANSFER_TIMEOUT);
    let (lease, transport) = pool::connect(ctx, ticket, timeout, endpoint, OPEN, |ctx| {
        let transport: Box<dyn Transport> = match protocol {
            Protocol::Sftp => Box::new(sftp::Sftp::open(ctx, endpoint, &block, OPEN)?),
            protocol => Box::new(ftp::Ftp::open(ctx, endpoint, &block, protocol, OPEN)?),
        };
        Ok(transport)
    })?;
    let held = Held {
        transport: Some(transport),
    };
    Ok(ctx.hold_open_connection(None, Some(lease), Box::new(held)))
}

/// The key of the connection `value`, a [`CONNECTION`], names.
/// Runs `body`, one call on the `connection` a program passed that reaches the remote folder,
/// and files one `file_transfer` event for it when the request is recorded
/// (`rule:observability/trace-events-carry-a-kind`). The event names the member and the block,
/// and never a path or a file's bytes. A `list` or `walk` files its event for its first listing,
/// and the folders it enters later are part of no event.
///
/// # Errors
///
/// What `body` returns.
fn traced<T>(
    ctx: &mut Ctx,
    connection: Value,
    member: &str,
    body: impl FnOnce(&mut Ctx) -> Result<T, Fault>,
) -> Result<T, Fault> {
    crate::site::outbound(
        ctx,
        nvs_runtime::TraceKind::FileTransfer,
        member,
        body,
        |_, _| {
            crate::instance::receiver(connection, &CONNECTION, member)
                .ok()
                .and_then(|object| {
                    crate::instance::slot(object, BLOCK)
                        .as_text()
                        .map(str::to_owned)
                })
        },
    )
}

fn connection_key(value: Value, member: &str) -> Result<u64, Fault> {
    let object = crate::instance::receiver(value, &CONNECTION, member)?;
    crate::instance::slot(object, HANDLE)
        .as_uint()
        .ok_or_else(|| {
            Fault::fatal(format!(
                "{member} found a `{CONNECTION_NAME}` it did not build"
            ))
        })
}

/// The text at `args[at]`.
fn text_arg<'a>(args: &'a [Value], at: usize, what: &str, member: &str) -> Result<&'a str, Fault> {
    args[at].as_text().ok_or_else(|| {
        Fault::fatal(format!(
            "{member} expected a `string` for `${what}`, got tag {}",
            args[at].tag_byte()
        ))
    })
}

/// The judged path at `args[at]`.
fn path_arg(
    args: &[Value],
    at: usize,
    what: &str,
    folder: bool,
    member: &str,
) -> Result<String, Fault> {
    judge(text_arg(args, at, what, member)?, folder, member)
}

/// The `uint` at `args[at]`.
fn uint_arg(args: &[Value], at: usize, what: &str, member: &str) -> Result<u64, Fault> {
    args[at].as_uint().ok_or_else(|| {
        Fault::fatal(format!(
            "{member} expected a `uint` for `${what}`, got tag {}",
            args[at].tag_byte()
        ))
    })
}

/// The [`ENTRY`] of `item`, at `path` below the root and `relative` below the start folder.
fn entry_value(item: &Item, path: &str, relative: &str) -> Value {
    let nanos = |at: SystemTime| {
        let since = match at.duration_since(SystemTime::UNIX_EPOCH) {
            Ok(after) => i128::try_from(after.as_nanos()).unwrap_or(i128::MAX),
            Err(before) => -i128::try_from(before.duration().as_nanos()).unwrap_or(i128::MAX),
        };
        i64::try_from(since).map_or_else(|_| Value::null(), Value::int)
    };
    crate::instance::build(
        &ENTRY,
        [
            Value::text(path),
            Value::text(relative),
            Value::int(item.kind.code()),
            item.size.map_or_else(Value::null, Value::uint),
            item.modified.map_or_else(Value::null, nanos),
            item.permissions
                .map_or_else(Value::null, |bits| Value::uint(u64::from(bits))),
        ],
    )
}

/// The attributes of `path`, which must exist.
fn existing(ctx: &mut Ctx, key: u64, path: &str, member: &str) -> Result<Item, Fault> {
    with_transport(ctx, key, member, |transport, ctx| {
        transport.stat(ctx, path, member)
    })?
    .ok_or_else(|| io(format!("{member}: nothing exists at {}", shown(path))))
}

/// The body of `write` and `append`: `content` sent to `path`, and the number of bytes sent.
///
/// An atomic write sends the bytes to a new part file beside `path` and renames it over `path`
/// once the upload has ended. A failure on the way removes the part file. The source's fault is
/// the one the program sees: a removal that also fails leaves a part file, which a later atomic
/// write never reads, since every part file has a new name.
fn send(
    ctx: &mut Ctx,
    key: u64,
    path: &str,
    content: Value,
    mode: WriteMode,
    atomic: bool,
    member: &'static str,
) -> Result<u64, Fault> {
    let target = if atomic {
        part_path(path)?
    } else {
        path.to_owned()
    };
    let opened = if atomic { WriteMode::New } else { mode };
    let mut upload = with_transport(ctx, key, member, |transport, ctx| {
        transport.write_to(ctx, &target, opened, member)
    })?;
    let mut written = 0_u64;
    let streamed = crate::byte_source::for_each_chunk(ctx, content, member, |ctx, piece| {
        upload.write(ctx, piece, member)?;
        written += u64::try_from(piece.len()).unwrap_or(u64::MAX);
        Ok(())
    });
    let mut sent = streamed.and_then(|()| upload.finish(ctx, member));
    if atomic && sent.is_ok() {
        sent = with_transport(ctx, key, member, |transport, ctx| {
            transport.rename(ctx, &target, path, member)
        });
    }
    if let Err(fault) = sent {
        if atomic {
            let _ = with_transport(ctx, key, member, |transport, ctx| {
                transport.remove(ctx, &target, member)
            });
        }
        return Err(fault);
    }
    Ok(written)
}

/// The state of one `list` or `walk`, filed on the request under the key in the first slot of
/// its [`LISTING`] or [`WALK_CLASS`].
///
/// **What it spends:** the listing of each folder on the current path, from its next name on.
#[derive(Debug)]
struct Walker {
    /// The connection the folders are read through.
    connection: u64,
    /// The start folder, relative to the root.
    start: String,
    /// Whether this is a `walk`, which goes into each folder, or a `list`, which does not.
    deep: bool,
    /// The folders on the current path: each one's path relative to the start, and the rest of
    /// its listing.
    frames: Vec<(String, std::vec::IntoIter<Item>)>,
    /// The folder the last step gave, relative to the start, read at the next step. It waits so
    /// that a `break` after a folder's entry reads nothing.
    descend: Option<String>,
}

impl nvs_runtime::HeldReader for Walker {
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// Whether the part of a listing read so far still fits in the request's memory limit.
///
/// The server decides how long a listing is, and no poll runs while it arrives. So each backend
/// calls this for every piece it reads, and replaces the fault with
/// [`nvs_runtime::Ctx::memory_breach`]'s.
fn listing_fits(member: &str) -> Result<(), Fault> {
    if nvs_runtime::budget::over_ceiling() {
        return Err(Fault::fatal(format!(
            "{member}: the listing does not fit in the request's memory limit"
        )));
    }
    Ok(())
}

/// Asks the request's memory limit for one more item in `items`, whose name has at most `name`
/// bytes. **Cost:** one comparison per item.
fn room_for_item(items: &Vec<Item>, name: usize, member: &str) -> Result<(), Fault> {
    let slots = if items.len() < items.capacity() {
        0
    } else {
        // The new block of a full list, which doubles.
        items.len().max(4).saturating_mul(2 * size_of::<Item>())
    };
    nvs_runtime::affordable(Some(slots.saturating_add(name)), member).map(drop)
}

/// Whether `name` can be the name of one item in a folder. The server chose it, and a walk joins it
/// to its folder's path, so a name with a `/` or a `..` would leave that folder.
fn is_item_name(name: &str) -> bool {
    !matches!(name, "" | "." | "..") && !name.contains('/')
}

/// The items of `folder`, read through connection `key`, in name order for a walk. An item whose
/// name is no name ([`is_item_name`]) is left out.
fn listing(
    ctx: &mut Ctx,
    key: u64,
    folder: &str,
    sorted: bool,
    member: &str,
) -> Result<Vec<Item>, Fault> {
    let mut items = with_transport(ctx, key, member, |transport, ctx| {
        transport.list(ctx, folder, member)
    })?;
    items.retain(|item| is_item_name(&item.name));
    if sorted {
        items.sort_unstable_by(|a, b| a.name.as_bytes().cmp(b.name.as_bytes()));
    }
    Ok(items)
}

/// The body of `list` and `walk`: the folder read at the call, and the iterator over it.
fn begin_walk(ctx: &mut Ctx, args: &[Value], deep: bool, member: &str) -> Result<Value, Fault> {
    let key = connection_key(args[0], member)?;
    let start = path_arg(args, 1, "folder", true, member)?;
    let items = listing(ctx, key, &start, deep, member)?;
    let walker = ctx.hold_open_reader(Box::new(Walker {
        connection: key,
        start,
        deep,
        frames: vec![(String::new(), items.into_iter())],
        descend: None,
    }));
    let class = if deep { &WALK_CLASS } else { &LISTING };
    Ok(crate::instance::build(
        class,
        [Value::uint(walker), Value::null()],
    ))
}

/// The [`Walker`] `key` names.
fn walker(ctx: &mut Ctx, key: u64) -> Result<&mut Walker, Fault> {
    ctx.open_reader_mut(key)
        .and_then(|held| held.as_any_mut().downcast_mut::<Walker>())
        .ok_or_else(|| Fault::fatal(format!("{NAME} has no listing filed under key {key}")))
}

/// The next entry of the walker `key` names, or `None` at its end.
fn walk_step(ctx: &mut Ctx, key: u64, member: &str) -> Result<Option<Value>, Fault> {
    if let Some(relative) = walker(ctx, key)?.descend.take() {
        let walk = walker(ctx, key)?;
        // The server chose each name on the way down, so the path has no bound of its own.
        nvs_runtime::affordable(Some(walk.start.len() + relative.len() + 1), member)?;
        let (connection, folder) = (walk.connection, joined(&walk.start, &relative));
        if walk.frames.len() > MAX_DEPTH {
            return Err(io(format!(
                "{member}: the folder {} is more than {MAX_DEPTH} folders deep",
                shown(&folder)
            )));
        }
        let items = listing(ctx, connection, &folder, true, member)?;
        walker(ctx, key)?.frames.push((relative, items.into_iter()));
    }
    let walk = walker(ctx, key)?;
    while let Some((prefix, items)) = walk.frames.last_mut() {
        let Some(item) = items.next() else {
            walk.frames.pop();
            continue;
        };
        // `relative`, its copy for the descent, `path` and the entry's own two.
        let longest = walk.start.len() + prefix.len() + item.name.len() + 2;
        nvs_runtime::affordable(Some(longest.saturating_mul(5)), member)?;
        let relative = joined(prefix, &item.name);
        // A link is an entry and never a descent.
        if walk.deep && item.kind == Kind::Directory {
            walk.descend = Some(relative.clone());
        }
        let path = joined(&walk.start, &relative);
        return Ok(Some(entry_value(&item, &path, &relative)));
    }
    Ok(None)
}

/// The state of one `readStream`, filed on the request under the key in [`CHUNKS`]' first slot.
#[derive(Debug)]
struct Reading {
    download: Box<dyn Download>,
}

impl nvs_runtime::HeldReader for Reading {
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn has_descriptor(&self) -> bool {
        true
    }
}

/// The next chunk of the download `key` names, or `None` at its end, and the key the download is
/// filed under after the step.
///
/// The download is taken out of the request's table for the read, because a backend reads `ctx`
/// while it reads, and it is filed again under a new key once the read returns.
fn chunk_step(ctx: &mut Ctx, key: u64, member: &str) -> Result<(Option<Value>, u64), Fault> {
    let mut filed = ctx
        .take_open_reader(key)
        .ok_or_else(|| Fault::fatal(format!("{CHUNKS_NAME} has no download under key {key}")))?;
    let reading = filed
        .as_any_mut()
        .downcast_mut::<Reading>()
        .ok_or_else(|| {
            Fault::fatal(format!(
                "{CHUNKS_NAME} found another reader under key {key}"
            ))
        })?;
    let next = reading.download.next(ctx, member);
    let again = ctx.hold_open_reader(filed);
    let chunk = next.inspect_err(|_| drop(ctx.take_open_reader(again)))?;
    Ok((
        chunk.map(|bytes| Value::bytes(nvs_runtime::NvsStr::new(&bytes))),
        again,
    ))
}

/// [`walk_step`] in the shape [`advance`] takes: a walker stays under its key.
fn walk_next(ctx: &mut Ctx, key: u64, member: &str) -> Result<(Option<Value>, u64), Fault> {
    Ok((walk_step(ctx, key, member)?, key))
}

/// The key in the first slot of an iterator `receiver` of `class`, `0` once it has ended.
fn state_key(receiver: *mut ObjHeader, class: &CoreClass, member: &str) -> Result<u64, Fault> {
    crate::instance::slot(receiver, STATE)
        .as_uint()
        .ok_or_else(|| {
            Fault::fatal(format!(
                "{}::{member} expected {:?} in its `{}` slot",
                class.name,
                Tag::Uint,
                class.slots[STATE]
            ))
        })
}

/// One step of an iterator's state under its key: the next value, or `None` at the end, and the
/// key the state is filed under after the step.
type Step = fn(&mut Ctx, u64, &str) -> Result<(Option<Value>, u64), Fault>;

/// One `advance()` of the iterator `value` of `class`: the next value into its second slot and
/// `true`, or `false` at its end, where its state is dropped. A failure ends it as the end does.
fn advance(
    ctx: &mut Ctx,
    value: Value,
    class: &'static CoreClass,
    step: Step,
) -> Result<Value, Fault> {
    let member = nvs_runtime::sequence::ADVANCE;
    let receiver = crate::instance::receiver(value, class, member)?;
    let key = state_key(receiver, class, member)?;
    if key == 0 {
        return Ok(Value::bool(false));
    }
    let failure_member = match class.name {
        CHUNKS_NAME => READ_STREAM,
        WALK_NAME => WALK,
        _ => LIST,
    };
    match step(ctx, key, failure_member) {
        Ok((Some(next), filed)) => {
            if filed != key {
                crate::instance::set_slot(receiver, STATE, Value::uint(filed));
            }
            crate::instance::set_slot(receiver, CURRENT, next);
            Ok(Value::bool(true))
        }
        ended => {
            let filed = ended.as_ref().map_or(key, |(_, filed)| *filed);
            drop(ctx.take_open_reader(filed));
            crate::instance::set_slot(receiver, STATE, Value::uint(0));
            crate::instance::set_slot(receiver, CURRENT, Value::null());
            ended.map(|_| Value::bool(false))
        }
    }
}

/// The value the last `advance()` of `value` gave, with a reference of its own.
fn current(value: Value, class: &'static CoreClass) -> Result<Value, Fault> {
    crate::instance::current_element(value, class, CURRENT, nvs_runtime::Tag::Null)
}

/// The `free` hook of [`LISTING`], [`WALK_CLASS`] and [`CHUNKS`] (`crate::instance`'s
/// `FREES_STATE`): drops the state of an iterator the program let go of before its end.
pub(crate) fn free_state(ctx: &mut Ctx, object: Value) {
    let Some(receiver) = object.obj_ptr() else {
        return;
    };
    if let Some(key) = crate::instance::slot(receiver, STATE).as_uint()
        && key != 0
    {
        drop(ctx.take_open_reader(key));
    }
}

/// One of an [`ENTRY`]'s slots, as the receiver keeps it.
fn entry_slot(args: &[Value], index: usize, member: &str) -> Result<Value, Fault> {
    let object = crate::instance::receiver(args[0], &ENTRY, member)?;
    Ok(crate::instance::slot(object, index))
}

/// Whether an [`ENTRY`]'s kind is `kind`.
fn entry_is(args: &[Value], kind: Kind, member: &str) -> Result<Value, Fault> {
    let held = entry_slot(args, ENTRY_KIND, member)?;
    Ok(Value::bool(held.as_int() == Some(kind.code())))
}

nvs_runtime::nvs_helper! {
    /// `Core\FileTransfer::open(string $endpoint): Core\FileTransfer\Connection`.
    fn nvs_core_file_transfer_open(ctx, args: [1]) {
        let endpoint = text_arg(args, 0, "endpoint", OPEN)?;
        let key = crate::site::outbound(
            ctx,
            nvs_runtime::TraceKind::FileTransfer,
            OPEN,
            |ctx| open(ctx, endpoint),
            |_, _| Some(nvs_runtime::server_text(endpoint).to_string()),
        )?;
        Ok(crate::instance::build(&CONNECTION, [Value::uint(key), Value::text(endpoint)]))
    }
}

nvs_runtime::nvs_helper! {
    /// `$connection->list(string $folder = ''): Core\FileTransfer\Listing`.
    fn nvs_core_file_transfer_connection_list(ctx, args: [2]) {
        traced(ctx, args[0], LIST, |ctx| begin_walk(ctx, args, false, LIST))
    }
}

nvs_runtime::nvs_helper! {
    /// `$connection->walk(string $folder = ''): Core\FileTransfer\Walk`.
    fn nvs_core_file_transfer_connection_walk(ctx, args: [2]) {
        traced(ctx, args[0], WALK, |ctx| begin_walk(ctx, args, true, WALK))
    }
}

nvs_runtime::nvs_helper! {
    /// `$connection->exists(string $path): bool`.
    fn nvs_core_file_transfer_connection_exists(ctx, args: [2]) {
        let key = connection_key(args[0], EXISTS)?;
        let path = path_arg(args, 1, "path", false, EXISTS)?;
        let found = traced(ctx, args[0], EXISTS, |ctx| {
            with_transport(ctx, key, EXISTS, |transport, ctx| {
                transport.stat(ctx, &path, EXISTS)
            })
        })?;
        Ok(Value::bool(found.is_some()))
    }
}

nvs_runtime::nvs_helper! {
    /// `$connection->metadata(string $path): Core\FileTransfer\Entry`.
    fn nvs_core_file_transfer_connection_metadata(ctx, args: [2]) {
        let key = connection_key(args[0], METADATA)?;
        let path = path_arg(args, 1, "path", false, METADATA)?;
        let item = traced(ctx, args[0], METADATA, |ctx| existing(ctx, key, &path, METADATA))?;
        Ok(entry_value(&item, &path, &path))
    }
}

nvs_runtime::nvs_helper! {
    /// `$connection->readBytes(string $path): tainted bytes` — the size is read first, and a
    /// file larger than the memory the request has left throws before a byte is read.
    fn nvs_core_file_transfer_connection_read_bytes(ctx, args: [2]) {
        let key = connection_key(args[0], READ_BYTES)?;
        let path = path_arg(args, 1, "path", false, READ_BYTES)?;
        traced(ctx, args[0], READ_BYTES, |ctx| read_bytes(ctx, key, &path))
    }
}

/// `readBytes`' body, once its arguments are read: the file at `path` whole.
///
/// The chunks are written into the result itself, so the file is in memory once. A file whose size
/// the server does not say, or says too small, doubles the result's room as it arrives. Each growth
/// is checked first, because the old block is there until the bytes have moved.
fn read_bytes(ctx: &mut Ctx, key: u64, path: &str) -> Result<Value, Fault> {
    let item = existing(ctx, key, path, READ_BYTES)?;
    let room = headroom();
    let size = item.size.unwrap_or(0);
    let Some(mut capacity) = usize::try_from(size).ok().filter(|size| *size <= room) else {
        return Err(io(format!(
            "{READ_BYTES}: the file {} is {} bytes, and the request has {room} bytes of \
             memory left. Read it with `readStream`.",
            shown(path),
            size
        )));
    };
    let mut download = with_transport(ctx, key, READ_BYTES, |transport, ctx| {
        transport.read_from(ctx, path, 0, READ_BYTES)
    })?;
    let mut read = Ok(());
    let whole = nvs_runtime::NvsStr::build(capacity, |out| {
        let mut written = 0_usize;
        read = (|| {
            while let Some(chunk) = download.next(ctx, READ_BYTES)? {
                written = written.saturating_add(chunk.len());
                if written > capacity {
                    // The block the writer moves into.
                    capacity = written.max(capacity.saturating_mul(2));
                    if capacity > headroom() {
                        return Err(io(format!(
                            "{READ_BYTES}: the file {} does not fit in the {room} bytes of \
                             memory the request had left. Read it with `readStream`.",
                            shown(path)
                        )));
                    }
                }
                out.push(&chunk);
            }
            Ok(())
        })();
    });
    read.map(|()| Value::bytes(whole))
}

nvs_runtime::nvs_helper! {
    /// `$connection->readStream(string $path, uint $offset = 0): Core\FileTransfer\Chunks` —
    /// the download begins at the call, so a missing file throws there.
    fn nvs_core_file_transfer_connection_read_stream(ctx, args: [3]) {
        let key = connection_key(args[0], READ_STREAM)?;
        let path = path_arg(args, 1, "path", false, READ_STREAM)?;
        let offset = uint_arg(args, 2, "offset", READ_STREAM)?;
        let download = traced(ctx, args[0], READ_STREAM, |ctx| {
            with_transport(ctx, key, READ_STREAM, |transport, ctx| {
                transport.read_from(ctx, &path, offset, READ_STREAM)
            })
        })?;
        let reading = ctx.hold_open_reader(Box::new(Reading { download }));
        Ok(crate::instance::build(&CHUNKS, [Value::uint(reading), Value::null()]))
    }
}

nvs_runtime::nvs_helper! {
    /// `$connection->write(string $path, Core\Bytes::Source|Core\Bytes::Chunks $content,
    /// bool $atomic = true): uint`.
    fn nvs_core_file_transfer_connection_write(ctx, args: [4]) {
        let key = connection_key(args[0], WRITE)?;
        let path = path_arg(args, 1, "path", false, WRITE)?;
        let atomic = args[3].as_bool().ok_or_else(|| {
            Fault::fatal(format!("{WRITE} expected a `bool` for `$atomic`, got tag {}", args[3].tag_byte()))
        })?;
        let written = traced(ctx, args[0], WRITE, |ctx| {
            send(ctx, key, &path, args[2], WriteMode::Replace, atomic, WRITE)
        })?;
        Ok(Value::uint(written))
    }
}

nvs_runtime::nvs_helper! {
    /// `$connection->append(string $path, Core\Bytes::Source|Core\Bytes::Chunks $content): uint`.
    fn nvs_core_file_transfer_connection_append(ctx, args: [3]) {
        let key = connection_key(args[0], APPEND)?;
        let path = path_arg(args, 1, "path", false, APPEND)?;
        let written = traced(ctx, args[0], APPEND, |ctx| {
            send(ctx, key, &path, args[2], WriteMode::Append, false, APPEND)
        })?;
        Ok(Value::uint(written))
    }
}

nvs_runtime::nvs_helper! {
    /// `$connection->move(string $from, string $to): void`.
    fn nvs_core_file_transfer_connection_move(ctx, args: [3]) {
        let key = connection_key(args[0], MOVE)?;
        let from = path_arg(args, 1, "from", false, MOVE)?;
        let to = path_arg(args, 2, "to", false, MOVE)?;
        traced(ctx, args[0], MOVE, |ctx| {
            with_transport(ctx, key, MOVE, |transport, ctx| transport.rename(ctx, &from, &to, MOVE))
        })?;
        Ok(Value::null())
    }
}

/// The body of the members that change one path and return nothing.
fn change(
    ctx: &mut Ctx,
    args: &[Value],
    member: &str,
    run: impl FnOnce(&mut dyn Transport, &mut Ctx, &str) -> Result<(), Fault>,
) -> Result<Value, Fault> {
    let key = connection_key(args[0], member)?;
    let path = path_arg(args, 1, "path", false, member)?;
    traced(ctx, args[0], member, |ctx| {
        with_transport(ctx, key, member, |transport, ctx| {
            run(transport, ctx, &path)
        })
    })?;
    Ok(Value::null())
}

nvs_runtime::nvs_helper! {
    /// `$connection->remove(string $path): void`.
    fn nvs_core_file_transfer_connection_remove(ctx, args: [2]) {
        change(ctx, args, REMOVE, |transport, ctx, path| transport.remove(ctx, path, REMOVE))
    }
}

nvs_runtime::nvs_helper! {
    /// `$connection->makeDirectory(string $path): void`.
    fn nvs_core_file_transfer_connection_make_directory(ctx, args: [2]) {
        change(ctx, args, MAKE_DIRECTORY, |transport, ctx, path| {
            transport.make_directory(ctx, path, MAKE_DIRECTORY)
        })
    }
}

nvs_runtime::nvs_helper! {
    /// `$connection->removeDirectory(string $path): void`.
    fn nvs_core_file_transfer_connection_remove_directory(ctx, args: [2]) {
        change(ctx, args, REMOVE_DIRECTORY, |transport, ctx, path| {
            transport.remove_directory(ctx, path, REMOVE_DIRECTORY)
        })
    }
}

nvs_runtime::nvs_helper! {
    /// `$connection->setPermissions(string $path, uint $mode): void`.
    fn nvs_core_file_transfer_connection_set_permissions(ctx, args: [3]) {
        let mode = uint_arg(args, 2, "mode", SET_PERMISSIONS)?;
        let Some(mode) = u32::try_from(mode).ok().filter(|bits| *bits <= 0o7777) else {
            return Err(Fault::thrown(format!(
                "{SET_PERMISSIONS}: `$mode` is {mode:#o}, and the permission bits are 0o0 to 0o7777"
            )));
        };
        change(ctx, args, SET_PERMISSIONS, |transport, ctx, path| {
            transport.set_permissions(ctx, path, mode, SET_PERMISSIONS)
        })
    }
}

nvs_runtime::nvs_helper! {
    /// `$connection->setModifiedAt(string $path, Core\Time\Instant $at): void`.
    fn nvs_core_file_transfer_connection_set_modified_at(ctx, args: [3]) {
        let instant = crate::time::instant_of(args, 2, SET_MODIFIED_AT)?;
        // `SystemTime::from` panics for a time the system clock cannot hold, such as one
        // before 1601 on Windows, so the conversion is checked and that time is an `IOError`.
        let since = Duration::new(
            instant.as_second().unsigned_abs(),
            instant.subsec_nanosecond().unsigned_abs(),
        );
        let at = if instant.as_second() >= 0 && instant.subsec_nanosecond() >= 0 {
            SystemTime::UNIX_EPOCH.checked_add(since)
        } else {
            SystemTime::UNIX_EPOCH.checked_sub(since)
        };
        let Some(at) = at else {
            return Err(io(format!(
                "{SET_MODIFIED_AT}: {instant} is outside the times this system can set on a file"
            )));
        };
        change(ctx, args, SET_MODIFIED_AT, |transport, ctx, path| {
            transport.set_modified(ctx, path, at, SET_MODIFIED_AT)
        })
    }
}

nvs_runtime::nvs_helper! {
    /// `$connection->close(): void` — ends the connection now. A second call does nothing.
    fn nvs_core_file_transfer_connection_close(ctx, args: [1]) {
        let key = connection_key(args[0], CLOSE)?;
        ctx.close_open_connection(key);
        Ok(Value::null())
    }
}

nvs_runtime::nvs_helper! {
    /// `$entry->path(): string`.
    fn nvs_core_file_transfer_entry_path(_ctx, args: [1]) {
        crate::instance::read_slot(args, &ENTRY, ENTRY_PATH, "path")
    }
}

nvs_runtime::nvs_helper! {
    /// `$entry->relativePath(): string`.
    fn nvs_core_file_transfer_entry_relative_path(_ctx, args: [1]) {
        crate::instance::read_slot(args, &ENTRY, ENTRY_RELATIVE, "relativePath")
    }
}

nvs_runtime::nvs_helper! {
    /// `$entry->name(): string` — the last part of the path.
    fn nvs_core_file_transfer_entry_name(_ctx, args: [1]) {
        let held = entry_slot(args, ENTRY_PATH, "name")?;
        let path = held.as_text().ok_or_else(|| {
            Fault::fatal(format!("{ENTRY_NAME}::name expected a `string` in its `path` slot"))
        })?;
        Ok(Value::text(last_part(path)))
    }
}

nvs_runtime::nvs_helper! {
    /// `$entry->isFile(): bool`.
    fn nvs_core_file_transfer_entry_is_file(_ctx, args: [1]) {
        entry_is(args, Kind::File, "isFile")
    }
}

nvs_runtime::nvs_helper! {
    /// `$entry->isDirectory(): bool`.
    fn nvs_core_file_transfer_entry_is_directory(_ctx, args: [1]) {
        entry_is(args, Kind::Directory, "isDirectory")
    }
}

nvs_runtime::nvs_helper! {
    /// `$entry->isLink(): bool`.
    fn nvs_core_file_transfer_entry_is_link(_ctx, args: [1]) {
        entry_is(args, Kind::Link, "isLink")
    }
}

nvs_runtime::nvs_helper! {
    /// `$entry->size(): ?uint`.
    fn nvs_core_file_transfer_entry_size(_ctx, args: [1]) {
        entry_slot(args, ENTRY_SIZE, "size")
    }
}

nvs_runtime::nvs_helper! {
    /// `$entry->modifiedAt(): ?Core\Time\Instant`, built from the nanoseconds the slot keeps.
    fn nvs_core_file_transfer_entry_modified_at(_ctx, args: [1]) {
        let held = entry_slot(args, ENTRY_MODIFIED, "modifiedAt")?;
        let Some(nanos) = held.as_int() else {
            return Ok(Value::null());
        };
        let at = if nanos >= 0 {
            SystemTime::UNIX_EPOCH + Duration::from_nanos(nanos.unsigned_abs())
        } else {
            SystemTime::UNIX_EPOCH - Duration::from_nanos(nanos.unsigned_abs())
        };
        Ok(crate::time::instant_at_system_time(at).unwrap_or_else(Value::null))
    }
}

nvs_runtime::nvs_helper! {
    /// `$entry->permissions(): ?uint`.
    fn nvs_core_file_transfer_entry_permissions(_ctx, args: [1]) {
        entry_slot(args, ENTRY_PERMISSIONS, "permissions")
    }
}

nvs_runtime::nvs_helper! {
    /// `iterate()` of a listing: the listing itself, so a second loop goes on where the first
    /// stopped.
    unsafe fn nvs_core_file_transfer_listing_iterate(_ctx, args: [1]) {
        crate::instance::receiver(args[0], &LISTING, nvs_runtime::sequence::ITERATE)?;
        Ok(args[0])
    }
}

nvs_runtime::nvs_helper! {
    /// `advance()` of a listing.
    unsafe fn nvs_core_file_transfer_listing_advance(ctx, args: [1]), releases receiver {
        advance(ctx, args[0], &LISTING, walk_next)
    }
}

nvs_runtime::nvs_helper! {
    /// `current()` of a listing.
    unsafe fn nvs_core_file_transfer_listing_current(_ctx, args: [1]), releases receiver {
        current(args[0], &LISTING)
    }
}

nvs_runtime::nvs_helper! {
    /// `iterate()` of a walk.
    unsafe fn nvs_core_file_transfer_walk_iterate(_ctx, args: [1]) {
        crate::instance::receiver(args[0], &WALK_CLASS, nvs_runtime::sequence::ITERATE)?;
        Ok(args[0])
    }
}

nvs_runtime::nvs_helper! {
    /// `advance()` of a walk: reads the folder the previous step gave first.
    unsafe fn nvs_core_file_transfer_walk_advance(ctx, args: [1]), releases receiver {
        advance(ctx, args[0], &WALK_CLASS, walk_next)
    }
}

nvs_runtime::nvs_helper! {
    /// `current()` of a walk.
    unsafe fn nvs_core_file_transfer_walk_current(_ctx, args: [1]), releases receiver {
        current(args[0], &WALK_CLASS)
    }
}

nvs_runtime::nvs_helper! {
    /// `iterate()` of a download's chunks.
    unsafe fn nvs_core_file_transfer_chunks_iterate(_ctx, args: [1]) {
        crate::instance::receiver(args[0], &CHUNKS, nvs_runtime::sequence::ITERATE)?;
        Ok(args[0])
    }
}

nvs_runtime::nvs_helper! {
    /// `advance()` of a download's chunks: reads the next chunk.
    unsafe fn nvs_core_file_transfer_chunks_advance(ctx, args: [1]), releases receiver {
        advance(ctx, args[0], &CHUNKS, chunk_step)
    }
}

nvs_runtime::nvs_helper! {
    /// `current()` of a download's chunks.
    unsafe fn nvs_core_file_transfer_chunks_current(_ctx, args: [1]), releases receiver {
        current(args[0], &CHUNKS)
    }
}

/// This module's arm of the `Core` symbol table — see [`crate::address`].
pub(crate) fn address(symbol: &str) -> Option<nvs_runtime::Entry> {
    let helper: nvs_runtime::Borrowed = match symbol {
        "nvs_core_file_transfer_open" => nvs_core_file_transfer_open::ENTRY,
        "nvs_core_file_transfer_connection_list" => nvs_core_file_transfer_connection_list::ENTRY,
        "nvs_core_file_transfer_connection_walk" => nvs_core_file_transfer_connection_walk::ENTRY,
        "nvs_core_file_transfer_connection_exists" => {
            nvs_core_file_transfer_connection_exists::ENTRY
        }
        "nvs_core_file_transfer_connection_metadata" => {
            nvs_core_file_transfer_connection_metadata::ENTRY
        }
        "nvs_core_file_transfer_connection_read_bytes" => {
            nvs_core_file_transfer_connection_read_bytes::ENTRY
        }
        "nvs_core_file_transfer_connection_read_stream" => {
            nvs_core_file_transfer_connection_read_stream::ENTRY
        }
        "nvs_core_file_transfer_connection_write" => nvs_core_file_transfer_connection_write::ENTRY,
        "nvs_core_file_transfer_connection_append" => {
            nvs_core_file_transfer_connection_append::ENTRY
        }
        "nvs_core_file_transfer_connection_move" => nvs_core_file_transfer_connection_move::ENTRY,
        "nvs_core_file_transfer_connection_remove" => {
            nvs_core_file_transfer_connection_remove::ENTRY
        }
        "nvs_core_file_transfer_connection_make_directory" => {
            nvs_core_file_transfer_connection_make_directory::ENTRY
        }
        "nvs_core_file_transfer_connection_remove_directory" => {
            nvs_core_file_transfer_connection_remove_directory::ENTRY
        }
        "nvs_core_file_transfer_connection_set_permissions" => {
            nvs_core_file_transfer_connection_set_permissions::ENTRY
        }
        "nvs_core_file_transfer_connection_set_modified_at" => {
            nvs_core_file_transfer_connection_set_modified_at::ENTRY
        }
        "nvs_core_file_transfer_connection_close" => nvs_core_file_transfer_connection_close::ENTRY,
        "nvs_core_file_transfer_entry_path" => nvs_core_file_transfer_entry_path::ENTRY,
        "nvs_core_file_transfer_entry_relative_path" => {
            nvs_core_file_transfer_entry_relative_path::ENTRY
        }
        "nvs_core_file_transfer_entry_name" => nvs_core_file_transfer_entry_name::ENTRY,
        "nvs_core_file_transfer_entry_is_file" => nvs_core_file_transfer_entry_is_file::ENTRY,
        "nvs_core_file_transfer_entry_is_directory" => {
            nvs_core_file_transfer_entry_is_directory::ENTRY
        }
        "nvs_core_file_transfer_entry_is_link" => nvs_core_file_transfer_entry_is_link::ENTRY,
        "nvs_core_file_transfer_entry_size" => nvs_core_file_transfer_entry_size::ENTRY,
        "nvs_core_file_transfer_entry_modified_at" => {
            nvs_core_file_transfer_entry_modified_at::ENTRY
        }
        "nvs_core_file_transfer_entry_permissions" => {
            nvs_core_file_transfer_entry_permissions::ENTRY
        }
        LISTING_ITERATE_SYMBOL => nvs_core_file_transfer_listing_iterate::ENTRY,
        LISTING_ADVANCE_SYMBOL => nvs_core_file_transfer_listing_advance::ENTRY,
        LISTING_CURRENT_SYMBOL => nvs_core_file_transfer_listing_current::ENTRY,
        WALK_ITERATE_SYMBOL => nvs_core_file_transfer_walk_iterate::ENTRY,
        WALK_ADVANCE_SYMBOL => nvs_core_file_transfer_walk_advance::ENTRY,
        WALK_CURRENT_SYMBOL => nvs_core_file_transfer_walk_current::ENTRY,
        CHUNKS_ITERATE_SYMBOL => nvs_core_file_transfer_chunks_iterate::ENTRY,
        CHUNKS_ADVANCE_SYMBOL => nvs_core_file_transfer_chunks_advance::ENTRY,
        CHUNKS_CURRENT_SYMBOL => nvs_core_file_transfer_chunks_current::ENTRY,
        _ => return None,
    };
    Some(nvs_runtime::Entry::borrowed(helper))
}

#[cfg(test)]
mod tests {
    use super::{LONGEST_PATH, judge};

    /// A path over the bound is refused before anything copies it, also into
    /// the error, where each control character would take several bytes.
    #[test]
    fn a_path_over_the_longest_one_is_refused_before_it_is_copied() {
        let longest = "a".repeat(LONGEST_PATH);
        assert!(judge(&longest, false, "member").is_ok_and(|path| path == longest));

        let long = "\u{1}".repeat(4 << 20);
        let past = crate::tests::limit::most_past_the_limit_in(|_| {
            assert!(judge(&long, false, "member").is_err());
        });
        assert!(past < 256 << 10, "bytes past the limit: {past}");
    }

    /// The door asks for the names of a folder as it reads them, and the listing asks for the
    /// items it builds from them.
    // covers: Core\FileTransfer\Connection::list
    #[test]
    #[cfg_attr(miri, ignore = "it makes thousands of files")]
    fn a_listing_of_a_directory_block_stops_at_the_memory_limit() {
        use super::Transport as _;

        let dir = nvs_repo::scratch("directory-block-listing");
        for number in 0..8000 {
            std::fs::write(dir.path().join(format!("{number:0120}")), b"").expect("a file");
        }
        let config = crate::tests::granting("[capabilities.fs]\nread = true\nwrite = []\n");
        let past = crate::tests::limit::most_past_each_limit(Some(&config), |ctx| {
            let root = dir.path().to_path_buf();
            let opened = super::directory::Directory::open(ctx, root, "local", "member");
            let mut folder = opened.expect("the folder is granted");
            drop(folder.list(ctx, "", "member"));
        });
        assert!(past < 256 << 10, "bytes past the limit: {past}");
    }
}
