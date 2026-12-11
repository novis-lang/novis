//! `rule:http-server/a-path-is-never-derived-from-a-url` and `rule:http-server/a-mount-table-expands-at-boot`'s mount table: `[[server.mount]]` blocks read into the literal set of entry
//! files a server may execute, with every glob already expanded against the disk.
//!
//! `rule:http-server/a-path-is-never-derived-from-a-url` is the rule the mount table is built to
//! keep — a request **selects** an entry point from
//! a set enumerated before it arrived, and never **constructs** one. That is what this module is:
//! the one place a `*` in a `scan` meets a directory listing. It runs at boot ([`expand`]) and
//! again off the request path whenever a running server sees a scanned directory change
//! ([`expand_again`]), and never on a request path. The same glob evaluated per request would be
//! `cgi.fix_pathinfo` with a different spelling, which is that rule's own sentence for why the
//! expansion is here rather than in the router.
//!
//! **Two halves, because only one of them needs a disk.** [`check`] is everything a block can be
//! wrong about on its own — naming both `entry` and `scan` or neither, matching on neither `prefix`
//! nor `host`, referring to a `{2}` its glob has no second `*` for, writing a brace that is not a
//! capture reference — and it runs inside
//! [`crate::server::validate`], so `nvs config check` refuses a malformed mount on a machine that
//! holds none of the files. [`expand`] is the other half: it walks the tree under `[server] root`,
//! and it is the server's own boot step rather than the resolver's, because a `nvs run` of a CLI
//! program has no business failing over a `/www` that is not mounted on this host.
//!
//! **A capture that reaches a candidate is refused rather than skipped.**
//! `rule:http-server/a-mount-table-expands-at-boot` bounds a capture to
//! `[A-Za-z0-9._-]+`, forbids a leading dot and refuses a reserved Windows device name
//! (`rule:errors/path-component-refusals` owns that
//! list, and its own reasoning is why it fires on every platform). Only a directory that actually
//! holds the scanned entry ever reaches the test, so `.git` beside a module costs nothing — and a
//! module directory named `CON` that *does* hold one is a boot refusal rather than a mount silently
//! missing from the table, which is `rule:errors/ambiguous-input-refused`'s headline applied to the
//! set of entry points `rule:http-server/a-path-is-never-derived-from-a-url` enumerates.
//!
//! **Where the origin check is.** `rule:routing/an-origin-is-per-mount-and-checked-at-boot` makes a
//! mount whose unit contains a literal `Core\Router::urlAbsolute` call and resolves no `origin` a boot
//! error. That question needs the compiled unit, so it is asked beside whatever compiles a mount's
//! entry — `nvs serve`'s boot loop, over the rows this module resolved — and not here. What is here is
//! the half it reads: [`Mounted::origin`], already substituted.
//!
//! Cost: one directory listing per `*` per scanned segment, at boot and at each later expansion, and one
//! [`Mounted`] per resolved mount held per configuration generation. Nothing here runs per request.
//!

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nvs_diagnostics::{Diagnostic, code};

use crate::resolve::{Files, Origin, origin_note};
use crate::tree::{Config, Mount};

/// One resolved mount — a literal entry file and the key a request selects it by.
///
/// Every field is already substituted: `{1}` is gone by the time one of these exists, because the
/// enumeration `rule:http-server/a-path-is-never-derived-from-a-url` asks for is only worth anything
/// if what it enumerates is what a request matches against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mounted {
    /// The path prefix a request's path must begin with, always beginning with `/` and never
    /// ending with one unless it *is* `/`. Step 2 of
    /// `rule:http-server/a-request-resolves-in-five-steps` strips exactly this.
    pub prefix: String,
    /// The host this mount answers on, in ASCII lower case, or `None` for a host-less mount. Step 1
    /// of `rule:http-server/a-request-resolves-in-five-steps` tries the host mounts before the
    /// host-less ones.
    pub host: Option<String>,
    /// The entry file, canonical and inside `[server] root`.
    pub entry: PathBuf,
    /// The directory the entry sits in — the five steps' "the mount root", which steps 3 and 4
    /// resolve a remainder against. It is the entry's own directory rather than the module's, because
    /// a PHP deployment's document root is the `public/` the entry lives in and step 3's static policy is
    /// "an existing file under the mount root": pointing it a level higher would serve the module's
    /// source tree.
    pub root: PathBuf,
    /// What `Core\Router::urlAbsolute` prepends for a request arriving here
    /// (`rule:routing/an-origin-is-per-mount-and-checked-at-boot`).
    pub origin: Option<String>,
    /// The glob's captures, in order — `{1}` is `captures[0]`. `Core\Request::mount()` returns
    /// these `tainted`, which is how a multi-tenant application learns which tenant it is serving
    /// without the route table naming a host.
    pub captures: Vec<String>,
    /// Which `[[server.mount]]` block produced this row, counted from `0` in the order written.
    /// Every row of one `scan` has the same index, which is what step 1 of [`link`] reads.
    pub block: usize,
    /// The block's `canonical`, `false` where it is not written
    /// (`rule:http-server/a-canonical-mount-breaks-a-tie`).
    pub canonical: bool,
    /// The block's `name` with its captures substituted, an identifier no other row of the table
    /// has, or `None` where the block writes none. `Core\Request::mount()->name()` returns it as
    /// plain text, because the operator wrote it (`rule:http-server/a-mount-carries-no-policy`).
    ///
    /// Cost: one string per named row per expansion. Nothing per request.
    pub name: Option<String>,
    /// Where each link of this row's unit to another module goes
    /// (`rule:routing/a-link-reaches-another-module`). The server fills it in after every row has
    /// compiled, with [`links_of`]. It is `None` for a row whose unit links to no other module, and
    /// [`expand`] leaves it `None`.
    ///
    /// Cost: one table per linking row per expansion, shared by every request of the row and by
    /// every core's copy of the row through the `Arc`.
    pub links: Option<Arc<Links>>,
}

impl Mounted {
    /// Whether `other` is this row when [`Mounted::links`] is not compared. A row an expansion
    /// just produced has no links yet, and a running server compares it to the row it serves by
    /// this.
    #[must_use]
    pub fn same_row(&self, other: &Self) -> bool {
        let Self {
            prefix,
            host,
            entry,
            root,
            origin,
            captures,
            block,
            canonical,
            name,
            links: _,
        } = self;
        *prefix == other.prefix
            && *host == other.host
            && *entry == other.entry
            && *root == other.root
            && *origin == other.origin
            && *captures == other.captures
            && *block == other.block
            && *canonical == other.canonical
            && *name == other.name
    }
}

/// A row's links to other modules: the handler, `Class::method`, to where [`link`] sent it.
pub type Links = HashMap<String, Link>;

/// `rule:http-server/a-mount-table-expands-at-boot`'s implicit mount, for a tree that writes no
/// `[[server.mount]]` at all. `nvs test` over a
/// folder answers a test request with this file too (`rule:testing/in-process-request`).
pub const IMPLICIT_ENTRY: &str = "public/index.nvs";

/// Why a brace that is not a capture reference is refused rather than kept as text. Step 1 of
/// `rule:http-server/a-request-resolves-in-five-steps` matches a prefix against the path as it was
/// sent, so a brace that survived expansion would be a
/// mount no request reaches.
const UNREACHABLE: &str = "a brace is `{n}` or `{n:lower}` and nothing else. A host name and a \
     URL path never contain a brace, so no request could reach this mount";

/// Everything a `[[server.mount]]` block can be wrong about without asking the disk.
///
/// Called from [`crate::server::validate`], so a tree is refused by `nvs config check` and by every
/// boot alike. [`expand`] runs the same rules before it lists anything, so a caller that only has
/// the disk half still gets all of them.
///
/// # Errors
///
/// `E0621` for a mount table with no `[server] root` written, for a block naming both `entry` and
/// `scan` or neither, for one matching on neither `prefix` nor `host`, for a prefix that does not
/// begin with `/`, for a `{n}` naming a capture the block's glob cannot produce, for a brace
/// that is not a capture reference at all, for a literal `name` that is not an identifier, and for
/// two `entry` blocks with one `name`.
pub fn check(config: &Config, origins: &BTreeMap<String, Origin>) -> Result<(), Diagnostic> {
    let Some(server) = config.server.as_ref() else {
        return Ok(());
    };
    if !server.mount.is_empty() && server.root.is_none() {
        return Err(no_root(origins.get("server.mount.0.prefix")));
    }
    for (index, block) in server.mount.iter().enumerate() {
        shape(index, block, origins)?;
        // Two literal blocks for one file are visible without the disk. Two that meet only
        // through a `scan` are refused by [`expand`].
        let canonical = |block: &Mount| block.canonical == Some(true);
        let first = server.mount[..index].iter().position(|earlier| {
            canonical(block)
                && canonical(earlier)
                && block.entry.is_some()
                && earlier.entry == block.entry
        });
        if let Some(first) = first {
            let entry = PathBuf::from(block.entry.as_deref().unwrap_or_default());
            return Err(two_canonical(first, index, &entry, origins));
        }
        // An `entry` block has no captures, so its name is the name of its one row. Two that
        // meet only through a `scan` are refused by [`expand`].
        if let Some(name) = literal_name(block)
            && let Some(first) = server.mount[..index]
                .iter()
                .position(|earlier| literal_name(earlier) == Some(name))
        {
            return Err(two_named(first, index, name, false, origins));
        }
    }
    Ok(())
}

/// Two rows of the table with one `name`. `first == second` is one `scan` block that gave two of
/// its entries the same name, and `literal` says its `name` has no capture reference.
fn two_named(
    first: usize,
    second: usize,
    name: &str,
    literal: bool,
    origins: &BTreeMap<String, Origin>,
) -> Diagnostic {
    let written_in = origins.get(&format!("server.mount.{second}.name"));
    if first != second {
        return refuse(
            format!(
                "{} and {} both have the name `{name}`",
                ordinal(first),
                ordinal(second)
            ),
            "a program reads the name to know which mount a request came through, so each \
             name belongs to one mount",
            "rename one of the two blocks",
            written_in,
        );
    }
    let (why, help) = if literal {
        (
            "its `scan` matches more than one entry, and its `name` has no capture, so every \
             entry gets the same name",
            "add a capture to the name, as `name = \"shop_{1:lower}\"`",
        )
    } else {
        (
            "two entries its `scan` matches give the same name once the captures are written \
             in",
            "use `{1}` in the name, not `{1:lower}`, or rename one of the two directories",
        )
    };
    refuse(
        format!(
            "{} gives the name `{name}` to more than one entry",
            ordinal(first)
        ),
        why,
        help,
        written_in,
    )
}

/// The `name` of an `entry` block, which is the name of its one row because it has no captures.
fn literal_name(block: &Mount) -> Option<&str> {
    block.entry.as_ref().and(block.name.as_deref())
}

/// A mount name a program can use: ASCII letters, digits and `_`, not starting with a digit.
fn is_identifier(name: &str) -> bool {
    name.chars()
        .next()
        .is_some_and(|first| !first.is_ascii_digit())
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

/// A `name` that is not an identifier, as written or with its captures substituted.
fn bad_name(index: usize, name: &str, expanded: bool, written_in: Option<&Origin>) -> Diagnostic {
    let (what, help) = if expanded {
        (
            format!(
                "{}'s `name` becomes `{name}` after its captures are written in, which is not \
                 a valid name",
                ordinal(index)
            ),
            "rename the directory the capture comes from, or write the name without that capture",
        )
    } else {
        (
            format!("{}'s `name` `{name}` is not a valid name", ordinal(index)),
            "write the name with letters, digits and `_` only, as `shop_admin`",
        )
    };
    refuse(
        what,
        "a mount name has only ASCII letters, digits and `_`, and does not start with a digit",
        help,
        written_in,
    )
}

/// Two `canonical = true` blocks that mount one entry
/// (`rule:http-server/a-canonical-mount-breaks-a-tie`).
fn two_canonical(
    first: usize,
    second: usize,
    entry: &Path,
    origins: &BTreeMap<String, Origin>,
) -> Diagnostic {
    refuse(
        format!(
            "{} and {} both set `canonical = true` for `{}`",
            ordinal(first),
            ordinal(second),
            entry.display()
        ),
        "`canonical` marks the one main mount of an entry. A link to another module takes that \
         mount, so only one block may set it",
        "remove `canonical` from one of the two blocks",
        origins.get(&format!("server.mount.{second}.canonical")),
    )
}

/// One block's shape, and the arithmetic between its `{n}` references and its `*`s.
fn shape(
    index: usize,
    block: &Mount,
    origins: &BTreeMap<String, Origin>,
) -> Result<(), Diagnostic> {
    let key = |field: &str| origins.get(&format!("server.mount.{index}.{field}"));
    match (block.scan.as_deref(), block.entry.as_deref()) {
        (Some(_), Some(_)) => {
            return Err(refuse(
                format!("{} names both `scan` and `entry`", ordinal(index)),
                "a mount has one source. `scan` is a glob that is matched against the disk at \
                 boot, and `entry` is one file",
                "keep `scan` to cover a fleet of modules, or drop it and keep `entry` for the one \
                 irregular module this block is for",
                key("scan"),
            ));
        }
        (None, None) => {
            return Err(refuse(
                format!("{} names neither `scan` nor `entry`", ordinal(index)),
                "the server lists every file it may run before it starts, and this block names \
                 no file",
                "add `entry` with the one file this mount serves, or `scan` with the glob that \
                 finds it under `[server] root`",
                key("prefix"),
            ));
        }
        _ => {}
    }
    if block.prefix.is_none() && block.host.is_none() {
        return Err(refuse(
            format!("{} matches on neither `prefix` nor `host`", ordinal(index)),
            "a request finds its mount by host and by prefix, so no request can reach a block \
             with neither",
            "add `prefix = \"/\"` to serve this mount at the root, or `host` for the name it \
             answers on",
            key("prefix"),
        ));
    }
    if let Some(prefix) = block.prefix.as_deref()
        && !prefix.starts_with('/')
    {
        return Err(refuse(
            format!(
                "{}'s prefix `{prefix}` does not begin with `/`",
                ordinal(index)
            ),
            "a request path always begins with `/`, so no request matches this prefix",
            "write the prefix as it appears in a URL, as `/admin`",
            key("prefix"),
        ));
    }
    let captures = block.scan.as_deref().map_or(0, |glob| {
        glob.split(is_separator).filter(|s| *s == "*").count()
    });
    for (field, template) in [
        ("prefix", block.prefix.as_deref()),
        ("host", block.host.as_deref()),
        ("origin", block.origin.as_deref()),
        ("name", block.name.as_deref()),
    ] {
        let Some(template) = template else { continue };
        let (what, why, help) = match pieces(template, captures) {
            Ok(_) => continue,
            Err(Malformed::OutOfRange(reference)) => (
                format!(
                    "{}'s `{field}` refers to `{{{reference}}}`, and its glob has {captures} \
                     capture(s)",
                    ordinal(index)
                ),
                "each `*` in `scan` is one capture, numbered from 1. This reference is past the \
                 last capture",
                "renumber the reference, or add the `*` that captures the segment it means",
            ),
            Err(Malformed::Unknown(written)) => (
                format!(
                    "{}'s `{field}` writes `{{{written}}}`, which is not a capture reference",
                    ordinal(index)
                ),
                UNREACHABLE,
                "write `{1}` for the first captured segment as the disk spells it, or \
                 `{1:lower}` for the same segment in lower case",
            ),
            Err(Malformed::Unpaired(brace)) => (
                format!(
                    "{}'s `{field}` has a `{brace}` that pairs with nothing",
                    ordinal(index)
                ),
                UNREACHABLE,
                "close the reference, as `{1}`, or take the brace out",
            ),
        };
        return Err(refuse(what, why, help, key(field)));
    }
    // A name with no capture is the name of every row, so it is judged here, without the disk.
    // One with a capture is judged once [`mounted`] has written the capture in.
    if let Some(name) = block.name.as_deref()
        && !has_capture(name)
        && !is_identifier(name)
    {
        return Err(bad_name(index, name, false, key("name")));
    }
    Ok(())
}

/// Whether `template` has a `{n}` in it. [`shape`] has already refused one that does not read.
fn has_capture(template: &str) -> bool {
    pieces(template, usize::MAX).is_ok_and(|pieces| {
        pieces
            .iter()
            .any(|piece| matches!(piece, Piece::Capture { .. }))
    })
}

/// One piece of a `prefix`, a `host`, an `origin` or a `name`, as it is written.
#[derive(Debug, PartialEq, Eq)]
enum Piece<'a> {
    /// Text that means itself.
    Text(&'a str),
    /// `{n}` or `{n:lower}`: the nth capture counting from 1, as the disk spells it or ASCII
    /// lower-cased.
    Capture { nth: usize, lower: bool },
}

/// What a template can be wrong about.
#[derive(Debug, PartialEq, Eq)]
enum Malformed<'a> {
    /// A `{n}` the glob has no `*` for. `{0}` is one: captures number from 1, and a `{0}` is an operator
    /// who counted from zero rather than one who meant something this could resolve.
    OutOfRange(usize),
    /// Braces around something that is neither `n` nor `n:lower`.
    Unknown(&'a str),
    /// A `{` nothing closes, or a `}` nothing opened.
    Unpaired(char),
}

/// `template` read into its pieces, against a glob with `captures` `*`s.
///
/// The transform set is closed at `lower`. A module directory is named for the namespace it holds,
/// whose case `autoload` compares exactly, while a URL is conventionally lower case, and `lower` is
/// what lets one glob serve both. Nothing is refused for being mixed case without it: `{n}` stays
/// the capture verbatim.
fn pieces(template: &str, captures: usize) -> Result<Vec<Piece<'_>>, Malformed<'_>> {
    let mut out = Vec::new();
    let mut rest = template;
    while let Some(open) = rest.find(['{', '}']) {
        if rest[open..].starts_with('}') {
            return Err(Malformed::Unpaired('}'));
        }
        if open > 0 {
            out.push(Piece::Text(&rest[..open]));
        }
        rest = &rest[open + 1..];
        let close = rest
            .find(['{', '}'])
            .filter(|at| rest[*at..].starts_with('}'))
            .ok_or(Malformed::Unpaired('{'))?;
        let written = &rest[..close];
        let (number, lower) = match written.split_once(':') {
            Some((number, "lower")) => (number, true),
            Some(_) => return Err(Malformed::Unknown(written)),
            None => (written, false),
        };
        if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(Malformed::Unknown(written));
        }
        // A run of digits too long for a `usize` is past every glob's last capture as well.
        let nth = number.parse::<usize>().unwrap_or(usize::MAX);
        if nth == 0 || nth > captures {
            return Err(Malformed::OutOfRange(nth));
        }
        out.push(Piece::Capture { nth, lower });
        rest = &rest[close + 1..];
    }
    if !rest.is_empty() {
        out.push(Piece::Text(rest));
    }
    Ok(out)
}

/// `rule:http-server/a-mount-table-expands-at-boot`'s globs expanded against the disk: the literal
/// table this configuration lets a server run.
///
/// Step 1 of `rule:http-server/a-request-resolves-in-five-steps` wants nothing in particular from
/// the order — it sorts by host and then
/// by prefix so that two boots of the same tree over the same disk produce the same table, which is
/// what makes `nvs config check --mounts`'s printing of it worth reading.
///
/// # Errors
///
/// `E0621` for everything [`check`] refuses, plus what only a disk can answer: a `[server] root`
/// that is not there, an entry that resolves outside it, a capture the rule's charset forbids, an
/// explicit `entry` naming a file that does not exist, two mounts answering at one key, a `name`
/// that is not an identifier once its captures are written in, and two rows with one `name`.
pub fn expand(
    config: &Config,
    origins: &BTreeMap<String, Origin>,
    files: &dyn Files,
) -> Result<Vec<Mounted>, Diagnostic> {
    expanding(config, origins, files, &mut Err::<(), Diagnostic>)
}

/// [`expand`] as a running server repeats it: a match [`expand`] would refuse is left out, and
/// the rest of the table is returned beside every refusal that left one out.
///
/// This is `rule:http-server/a-mount-table-expands-at-boot`'s later expansion. A boot that meets a
/// bad match has served nothing yet, so refusing the start costs nothing. A server that meets one
/// is already serving every other module, and refusing the whole table would take them all down
/// for one directory. So each resolved path is still checked against `[server] root` and against
/// its capture rules, and one that fails is not in the table. Two mounts at one key leave the
/// later one out.
///
/// # Errors
///
/// `E0621` for what is wrong with the configuration and not with one match: a block [`check`]
/// refuses, and a `[server] root` that is not there.
pub fn expand_again(
    config: &Config,
    origins: &BTreeMap<String, Origin>,
    files: &dyn Files,
) -> Result<(Vec<Mounted>, Vec<Diagnostic>), Diagnostic> {
    let mut left_out = Vec::new();
    let mounts = expanding(config, origins, files, &mut |refused| {
        left_out.push(refused);
        Ok(())
    })?;
    Ok((mounts, left_out))
}

/// Where a link to another module's route goes, from one row of the table
/// (`rule:routing/a-link-reaches-another-module`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// The prefix of the row that serves the target, put in front of the route's own path.
    pub prefix: String,
    /// The origin of the target's row when it is on another host. `Core\Router::url` then writes
    /// an absolute link with it. `None` when the target is on the linking row's own host.
    pub elsewhere: Option<String>,
    /// What `Core\Router::urlAbsolute` puts in front: [`Link::elsewhere`] when it is set, and the
    /// linking row's own origin otherwise.
    pub origin: Option<String>,
    /// The row that serves the target, as an index into the rows [`link`] read.
    pub row: usize,
}

/// Why [`link`] found no row for a handler.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unlinked {
    /// No row serves the handler as an ordinary route, or each one that does is on another host
    /// and has no origin.
    Unserved,
    /// Two or more rows serve it at the same step, and `canonical` does not pick one. Each is an
    /// index into the rows [`link`] read.
    Tie(Vec<usize>),
}

impl Unlinked {
    /// The sentence a boot failure, a log line and a thrown error all use, naming the handler and
    /// the blocks.
    #[must_use]
    pub fn describe(&self, handler: &str, rows: &[Mounted]) -> String {
        match self {
            Self::Unserved => format!("no mount serves `{handler}`"),
            Self::Tie(tied) => {
                let named: Vec<String> = tied
                    .iter()
                    .filter_map(|&at| rows.get(at))
                    .map(|row| format!("{} at `{}`", ordinal(row.block), row.prefix))
                    .collect();
                format!(
                    "a link to `{handler}` could go through {}. Set `canonical = true` on the one \
                     block the link should take",
                    named.join(" or ")
                )
            }
        }
    }
}

/// Which row a link from row `from` to `handler` goes through
/// (`rule:http-server/a-canonical-mount-breaks-a-tie`).
///
/// A row `from` that serves `handler` itself is the row the link goes through, so a program that
/// both serves and links a route never links it through another mount.
///
/// Otherwise the candidates are the rows `serves` says hold `handler` as an ordinary route. A row
/// whose unit did not compile serves nothing. The first step with a candidate decides:
///
/// 1. rows from the same `[[server.mount]]` block as `from`, so every row of one `scan` counts;
/// 2. rows on the same host as `from`, or with no host where `from` has none;
/// 3. rows on another host that have an origin.
///
/// Two candidates at one step are a tie, and the one row from a `canonical` block among them wins.
/// Boot, reload, `nvs config check` and `Core\Test::request` all call this, so they agree.
///
/// Cost: one pass over the rows per handler, off the request path.
///
/// # Errors
///
/// [`Unlinked::Unserved`] when no step has a candidate, and [`Unlinked::Tie`] when the deciding
/// step has two or more and not exactly one of them is canonical.
pub fn link(
    rows: &[Mounted],
    serves: &dyn Fn(usize, &str) -> bool,
    from: usize,
    handler: &str,
) -> Result<Link, Unlinked> {
    let Some(here) = rows.get(from) else {
        return Err(Unlinked::Unserved);
    };
    if serves(from, handler) {
        return Ok(Link {
            prefix: here.prefix.clone(),
            origin: here.origin.clone(),
            elsewhere: None,
            row: from,
        });
    }
    let candidates: Vec<usize> = (0..rows.len()).filter(|&at| serves(at, handler)).collect();
    let steps: [&dyn Fn(&Mounted) -> bool; 3] = [
        &|row| row.block == here.block,
        &|row| row.host == here.host,
        &|row| row.host != here.host && row.origin.is_some(),
    ];
    for (step, matches) in steps.iter().enumerate() {
        let found: Vec<usize> = candidates
            .iter()
            .copied()
            .filter(|&at| matches(&rows[at]))
            .collect();
        let chosen = match found.as_slice() {
            [] => continue,
            [one] => *one,
            many => {
                let canonical: Vec<usize> = many
                    .iter()
                    .copied()
                    .filter(|&at| rows[at].canonical)
                    .collect();
                match canonical.as_slice() {
                    [one] => *one,
                    _ => return Err(Unlinked::Tie(found)),
                }
            }
        };
        let target = &rows[chosen];
        let elsewhere = if step == 2 {
            target.origin.clone()
        } else {
            None
        };
        return Ok(Link {
            prefix: target.prefix.clone(),
            origin: elsewhere.clone().or_else(|| here.origin.clone()),
            elsewhere,
            row: chosen,
        });
    }
    Err(Unlinked::Unserved)
}

/// The links of row `from`: [`link`] asked for each handler in `handlers`, the handlers its unit
/// links to in a folder with `links` and no `code`. The table holds each handler that found a row, and
/// each one that found none comes back beside it with the reason.
///
/// Cost: one [`link`] per handler, off the request path. The table is O(handlers).
#[must_use]
pub fn links_of(
    rows: &[Mounted],
    serves: &dyn Fn(usize, &str) -> bool,
    from: usize,
    handlers: &[String],
) -> (Links, Vec<(String, Unlinked)>) {
    let mut table = Links::with_capacity(handlers.len());
    let mut unlinked = Vec::new();
    for handler in handlers {
        match link(rows, serves, from, handler) {
            Ok(found) => {
                table.insert(handler.clone(), found);
            }
            Err(why) => unlinked.push((handler.clone(), why)),
        }
    }
    (table, unlinked)
}

/// What happens to a refused match: [`expand`] returns it as the error, and [`expand_again`]
/// keeps it and goes on without the match.
type Refusal<'a> = &'a mut dyn FnMut(Diagnostic) -> Result<(), Diagnostic>;

/// The expansion both [`expand`] and [`expand_again`] run, with a refused match handed to `refused`.
fn expanding(
    config: &Config,
    origins: &BTreeMap<String, Origin>,
    files: &dyn Files,
    refused: Refusal<'_>,
) -> Result<Vec<Mounted>, Diagnostic> {
    let root = root_of(config, origins, files)?;
    let blocks = config
        .server
        .as_ref()
        .map_or(&[][..], |server| server.mount.as_slice());
    // With nothing written there is exactly one mount, and it is the shape every single-module
    // deployment has anyway. Spelled as a block rather than as a special case so that it is refused
    // by the same sentences a written one would be.
    let implicit = Mount {
        prefix: Some("/".to_string()),
        entry: Some(IMPLICIT_ENTRY.to_string()),
        ..Mount::default()
    };
    let written: Vec<(usize, &Mount)> = if blocks.is_empty() {
        vec![(0, &implicit)]
    } else {
        blocks.iter().enumerate().collect()
    };

    // Each holder carries whether it was written literally, because that — and not the order the
    // blocks were read in — is what the explicit-over-scanned override is decided by.
    let mut table: Vec<(bool, Mounted)> = Vec::new();
    for (index, block) in written {
        shape(index, block, origins)?;
        let literal = block.entry.is_some();
        let resolved = if let Some(glob) = block.scan.as_deref() {
            scanned(index, block, glob, &root, origins, files, refused)?
        } else {
            let entry = block.entry.as_deref().unwrap_or_default();
            match mounted(
                index,
                block,
                &root,
                &crate::resolve::absolute(&root, Path::new(entry)),
                Vec::new(),
                origins,
                files,
            ) {
                Ok(one) => vec![one],
                Err(diagnostic) => {
                    refused(diagnostic)?;
                    Vec::new()
                }
            }
        };
        for one in resolved {
            let at = table
                .iter()
                .position(|(_, held)| held.prefix == one.prefix && held.host == one.host);
            match at {
                None => table.push((literal, one)),
                // An explicit mount overrides a scanned one at the same key, so one irregular
                // module costs one block and not a second glob. Both orders are the same override,
                // because a scan reaching a key an `entry` already claimed is the same case read
                // from the other end.
                Some(at) if literal && !table[at].0 => table[at] = (true, one),
                Some(at) if !literal && table[at].0 => {}
                Some(_) => refused(duplicate(index, &one.prefix, one.host.as_deref(), origins))?,
            }
        }
    }
    // Two canonical blocks for one entry name two main doors, and a link could take either. That
    // is refused whether or not a link needs it, because `canonical` says nothing else. Two rows
    // with one name are refused for the same reason: a program could not tell them apart.
    let mut kept: Vec<Mounted> = Vec::with_capacity(table.len());
    for (_, one) in table {
        let first = kept.iter().find(|held| {
            one.canonical && held.canonical && held.entry == one.entry && held.block != one.block
        });
        if let Some(first) = first {
            refused(two_canonical(first.block, one.block, &one.entry, origins))?;
            continue;
        }
        if let Some(name) = one.name.as_deref()
            && let Some(first) = kept.iter().find(|held| held.name.as_deref() == Some(name))
        {
            let literal = blocks
                .get(one.block)
                .and_then(|block| block.name.as_deref())
                .is_some_and(|template| !has_capture(template));
            refused(two_named(first.block, one.block, name, literal, origins))?;
            continue;
        }
        kept.push(one);
    }
    let mut table = kept;
    table.sort_by(|left, right| (&left.host, &left.prefix).cmp(&(&right.host, &right.prefix)));
    Ok(table)
}

/// `[server] root`, canonical — the one directory every mount path must resolve inside.
///
/// **The root is always written.** A server is told which directory it serves out of, as every web
/// server is, and a mount only maps a URL onto a file under it: a root that defaulted to wherever
/// the process was started would make the executable set a property of the shell. One that is
/// relative resolves against the file it was written in, which is
/// `rule:config/a-relative-path-resolves-against-the-file-it-is-written-in`'s rule for every
/// relative path in the tree.
fn root_of(
    config: &Config,
    origins: &BTreeMap<String, Origin>,
    files: &dyn Files,
) -> Result<PathBuf, Diagnostic> {
    let beside = origins
        .get("server.root")
        .and_then(|origin| origin.path.parent())
        .unwrap_or(Path::new("."));
    let Some(written) = config
        .server
        .as_ref()
        .and_then(|server| server.root.as_deref())
    else {
        return Err(no_root(None));
    };
    let root = crate::resolve::absolute(beside, Path::new(written));
    files.canonical(&root).map_err(|why| {
        refuse(
            format!(
                "`server.root` names `{}`, which is not there",
                root.display()
            ),
            format!(
                "the server lists every file it may run before it starts, and the list starts \
                 here: {why}"
            ),
            "point `server.root` at the directory the mounted modules live under",
            origins.get("server.root"),
        )
    })
}

/// The refusal for a mount table with no `[server] root` to be under.
fn no_root(written_in: Option<&Origin>) -> Diagnostic {
    refuse(
        "`[server] root` is not written".to_string(),
        "every mounted file is under `[server] root`. Without it, the root would be the \
         directory the server was started in",
        "write `root` in the `[server]` block: the directory the mounted modules live under",
        written_in,
    )
}

/// One `scan` glob, walked segment by segment from `root`.
///
/// A `*` lists a directory and a fixed segment joins; a candidate that does not exist drops out
/// as the walk passes through it, so nothing is ever asked about a path the disk does not hold. The
/// capture rules are applied to the survivors and not to the listings, because a name only has to
/// spell what it resolves to once it is a path the server could execute. A survivor that fails
/// them goes to `refused`, and the walk goes on without it when `refused` allows that.
fn scanned(
    index: usize,
    block: &Mount,
    glob: &str,
    root: &Path,
    origins: &BTreeMap<String, Origin>,
    files: &dyn Files,
    refused: Refusal<'_>,
) -> Result<Vec<Mounted>, Diagnostic> {
    let mut frontier = vec![(root.to_path_buf(), Vec::new())];
    for segment in glob
        .split(is_separator)
        .filter(|segment| !segment.is_empty())
    {
        let mut next = Vec::new();
        for (dir, captures) in &frontier {
            if segment == "*" {
                let mut names: Vec<String> = files
                    .list(dir)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|path| path.file_name())
                    .map(|name| name.to_string_lossy().into_owned())
                    .collect();
                names.sort();
                for name in names {
                    let mut captured = captures.clone();
                    captured.push(name.clone());
                    next.push((dir.join(&name), captured));
                }
            } else {
                let path = dir.join(segment);
                if files.exists(&path) {
                    next.push((path, captures.clone()));
                }
            }
        }
        frontier = next;
    }
    let mut resolved = Vec::new();
    for (path, captures) in frontier {
        if !files.exists(&path) {
            continue;
        }
        if let Some(capture) = captures.iter().find(|capture| !spells_itself(capture)) {
            refused(refuse(
                format!("`{capture}` is not a name a mount capture may take"),
                format!(
                    "a capture contains only `[A-Za-z0-9._-]`. It may not start with a dot or \
                     be a reserved device name. `{}` under `server.root` matched it",
                    path.display()
                ),
                "rename the directory, or narrow the glob so it does not reach this one",
                origins.get(&format!("server.mount.{index}.scan")),
            ))?;
            continue;
        }
        match mounted(index, block, root, &path, captures, origins, files) {
            Ok(one) => resolved.push(one),
            Err(diagnostic) => refused(diagnostic)?,
        }
    }
    Ok(resolved)
}

/// One candidate path, checked against `root` and read into a [`Mounted`].
fn mounted(
    index: usize,
    block: &Mount,
    root: &Path,
    path: &Path,
    captures: Vec<String>,
    origins: &BTreeMap<String, Origin>,
    files: &dyn Files,
) -> Result<Mounted, Diagnostic> {
    let entry = files.canonical(path).map_err(|why| {
        refuse(
            format!(
                "{}'s entry `{}` is not there",
                ordinal(index),
                path.display()
            ),
            format!(
                "the server lists every file it may run before it starts, and this file is not \
                 on disk: {why}"
            ),
            "correct the path, or drop the block until the module it names is deployed",
            origins.get(&format!("server.mount.{index}.entry")),
        )
    })?;
    // Every resolved path is checked to resolve inside `[server] root` — once, here, and never
    // per request. Both sides are canonical, so a `..` and a symlink out of the tree are the same
    // answer as a path written outside it.
    if !entry.starts_with(root) {
        return Err(refuse(
            format!(
                "{}'s entry resolves to `{}`, outside `server.root`",
                ordinal(index),
                entry.display()
            ),
            format!("every mount must be inside `{}`", root.display()),
            "move the module under `server.root`, or widen `server.root` to the directory that \
             holds them all",
            origins.get(&format!("server.mount.{index}.entry")),
        ));
    }
    let root_of_mount = entry.parent().unwrap_or(root).to_path_buf();
    let name = block
        .name
        .as_deref()
        .map(|name| substitute(name, &captures));
    if let Some(name) = name.as_deref()
        && !is_identifier(name)
    {
        return Err(bad_name(
            index,
            name,
            true,
            origins.get(&format!("server.mount.{index}.name")),
        ));
    }
    Ok(Mounted {
        prefix: prefix_of(block.prefix.as_deref().unwrap_or("/"), &captures),
        // `rule:http-server/host-matching-is-on-the-host-part-only` folds ASCII case when a request
        // is matched, so the table holds the folded spelling: two blocks whose hosts differ only
        // in case are then one key to the duplicate check and to the explicit-over-scanned override, as they are to
        // a request.
        host: block
            .host
            .as_deref()
            .map(|host| substitute(host, &captures).to_ascii_lowercase()),
        entry,
        root: root_of_mount,
        origin: block
            .origin
            .as_deref()
            .map(|origin| substitute(origin, &captures)),
        captures,
        block: index,
        canonical: block.canonical.unwrap_or(false),
        name,
        links: None,
    })
}

/// A written prefix with its captures in it, normalized to the one spelling step 2 of
/// `rule:http-server/a-request-resolves-in-five-steps` strips.
///
/// A trailing separator is dropped so that `/admin/` and `/admin` are one mount rather than two
/// that never both match; `/` itself keeps its slash, being the whole of what it names.
fn prefix_of(written: &str, captures: &[String]) -> String {
    let substituted = substitute(written, captures);
    let trimmed = substituted.trim_end_matches('/');
    if trimmed.is_empty() {
        "/".to_string()
    } else {
        trimmed.to_string()
    }
}

/// `{n}` replaced by the nth capture, counting from 1, and `{n:lower}` by the same capture ASCII
/// lower-cased.
///
/// [`shape`] has already refused every template [`pieces`] refuses, and [`expand`] runs it before
/// anything reaches here, so the unread template is returned only to keep this total.
fn substitute(template: &str, captures: &[String]) -> String {
    let Ok(pieces) = pieces(template, captures.len()) else {
        return template.to_string();
    };
    let mut out = String::with_capacity(template.len());
    for piece in pieces {
        match piece {
            Piece::Text(text) => out.push_str(text),
            Piece::Capture { nth, lower } => {
                let capture = captures.get(nth - 1).map_or("", String::as_str);
                if lower {
                    out.push_str(&capture.to_ascii_lowercase());
                } else {
                    out.push_str(capture);
                }
            }
        }
    }
    out
}

/// `rule:http-server/a-mount-table-expands-at-boot`'s rule for a captured segment, which is
/// `rule:errors/path-component-refusals`'s on every platform.
fn spells_itself(capture: &str) -> bool {
    !capture.is_empty()
        && !capture.starts_with('.')
        && capture
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
        && !crate::capability::is_reserved_device(capture)
}

/// Two mounts answering the same request, which `rule:http-server/a-mount-table-expands-at-boot`
/// makes a boot error rather than a race.
fn duplicate(
    index: usize,
    prefix: &str,
    host: Option<&str>,
    origins: &BTreeMap<String, Origin>,
) -> Diagnostic {
    let key = host.map_or_else(
        || format!("`{prefix}`"),
        |host| format!("`{prefix}` on `{host}`"),
    );
    refuse(
        format!(
            "{} answers at {key}, and so does an earlier one",
            ordinal(index)
        ),
        "one `entry` may replace one scanned mount at the same key. Any other pair would make \
         the result depend on which block was read first",
        "give one of them its own `prefix` or `host`, or drop it if the other already covers the \
         module",
        origins.get(&format!("server.mount.{index}.prefix")),
    )
}

/// One `E0621`, in the shape every refusal in this crate takes.
fn refuse(
    message: impl Into<String>,
    why: impl Into<String>,
    help: impl Into<String>,
    written_in: Option<&Origin>,
) -> Diagnostic {
    Diagnostic::error(code::E_BAD_MOUNT, message.into())
        .with_note(format!("{}{}", why.into(), origin_note(written_in)))
        .with_help(help.into())
}

/// `the first [[server.mount]]`, and so on — a block has no name to be refused by.
fn ordinal(index: usize) -> String {
    let word = match index {
        0 => "first",
        1 => "second",
        2 => "third",
        3 => "fourth",
        4 => "fifth",
        _ => return format!("`[[server.mount]]` number {}", index + 1),
    };
    format!("the {word} `[[server.mount]]`")
}

/// A glob's separator, on either host: a `scan` is written with `/` and Windows spells the same tree
/// with `\`, and a mount table that read only one of them would be two configurations.
fn is_separator(ch: char) -> bool {
    ch == '/' || ch == '\\'
}

/// What a request says its host is, read the way
/// `rule:http-server/host-matching-is-on-the-host-part-only` compares a host
/// mount by.
///
/// It is here, beside the rows it is compared with, because two crates pick a
/// row by it: the server's door and `Core\Test::request`'s
/// (`rule:testing/in-process-request`). One reading keeps a test request on
/// the row a served one reaches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Host<'a> {
    /// The host part: no port, ASCII lower case, and one trailing dot removed.
    /// Those three are equivalences the specifications define, so this is the
    /// value as written rather than a repair of it, and punycode is compared
    /// as the letters it is.
    Named(std::borrow::Cow<'a, str>),
    /// The request names no authority: no `Host` line, or an empty one, and
    /// no authority in its target. On HTTP/1.1 the door answers it `400`.
    Absent,
    /// A host no mount may match: a byte that is not ASCII, or more than one
    /// `Host` line. The door answers it `400` and gives it no mount, because a
    /// host-less mount taking it would answer a request for a tenant the
    /// deployment never named.
    Refused,
}

/// One authority as a [`Host`]: the port stripped, then one trailing dot,
/// then ASCII case folded.
#[must_use]
pub fn folded_host(authority: &str) -> Host<'_> {
    use std::borrow::Cow;
    if !authority.is_ascii() {
        return Host::Refused;
    }
    let host = named(authority.trim_ascii());
    let host = host
        .strip_suffix('.')
        .filter(|rest| !rest.is_empty())
        .unwrap_or(host);
    if host.is_empty() {
        Host::Absent
    } else if host.bytes().any(|byte| byte.is_ascii_uppercase()) {
        Host::Named(Cow::Owned(host.to_ascii_lowercase()))
    } else {
        Host::Named(Cow::Borrowed(host))
    }
}

/// An authority's host, without the port a client is entitled to send with it.
///
/// A `Host` header carries `name:port` and a mount's `host` is a name, so a
/// comparison against the header as it arrived would never match the very
/// deployment `rule:http-server/a-mount-table-expands-at-boot`'s
/// `host = "{1}.example.com"` is written for — a development
/// server on `:8123`. A bracketed IPv6 literal keeps its colons, since the port
/// is the one after the `]`.
fn named(authority: &str) -> &str {
    let after = authority.rfind(']').map_or(0, |at| at + 1);
    match authority[after..].find(':') {
        Some(at) => &authority[..after + at],
        None => authority,
    }
}
