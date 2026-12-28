//! `rule:config/ownership-is-the-trust-boundary`'s trust boundary: whether any account but this one can write a file the
//! configuration reads.
//!
//! The configuration grants capabilities, so whoever can write **any** file in the tree can grant
//! themselves every one of them. `rule:config/ownership-is-the-trust-boundary` answers that with one rule and no exceptions: every file must
//! be owned by the account the runtime runs as or by root, and writable by nobody else — and so
//! must the directory that contains it, because a directory its owner can write is a standing slot
//! that owner may fill later. That is why the containing directory is checked for its **owner** as
//! well as its mode, and why an absent `optional` include is checked at all rather than skipped:
//! [`resolve`](crate::resolve)'s `include_targets` puts the check on the directory the file would
//! appear in, which is the only place a promise about a file that does not exist yet can be kept.
//!
//! **Unix is the mode bits. Windows is the DACL**, and `rule:config/ownership-is-the-trust-boundary`'s answer for which ACEs it accepts is
//! implemented here: the owner must be this account,
//! `BUILTIN\Administrators`, `NT AUTHORITY\SYSTEM` or a member of `Administrators`, because an
//! administrator can take ownership of any file anyway. No *effective* write right may reach any
//! other account: every trustee in the DACL is one of `platform::trusted`'s list or a member of
//! `Administrators`, or holds no write right. That is Unix's group and world bits, read off an
//! access list with no fixed set of groups to forget one from. Effective rather than by ACE, so a
//! deny entry counts and an inherited grant is seen. The write rights are every one that changes
//! the bytes, the name or the ACL itself, `WRITE_DAC` and `WRITE_OWNER` included, because either
//! of those buys the rest. `platform::walk` computes every trustee's rights in one pass over the
//! DACL rather than through `GetEffectiveRightsFromAclW`, and its own doc owns why.
//!
//! **Canonicalization is part of the check, not a side effect of it.** [`check`] returns the
//! canonical path, and that is what makes the resolver's cycle test compare files rather than
//! spellings — a cycle assembled out of symlinks is invisible to a lexical comparison. It is also
//! the one path comparison `rule:config/every-matching-app-block-applies-least-specific-first`'s `[[app]]` matching is built on, so it is written once
//! here rather than at each site that needs it.
//!
//! **[`exposure`] is the same question asked about reading, and it only ever advises.** `rule:config/a-secret-file-is-checked-for-integrity-and-advised-on-exposure` refuses
//! a secret file another account can write and warns about one another account can read, because a
//! Compose secret is mounted `0444` and a Kubernetes secret volume defaults to `0644`: the mode
//! that is a mistake on a shared host is the norm inside a container, and nothing readable from
//! here says which one this is. Integrity is enforced; confidentiality is advised.
//!
//! Cost: two `stat`s per file on Unix, two security-descriptor reads and one walk of each DACL on
//! Windows, plus one group lookup for an owner that is not this account, `SYSTEM` or
//! `Administrators`, at boot and again at each reload, plus one more of either for each secret
//! file's advisory. Nothing here runs per request. `rule:packaging/an-artifact-is-one-immutable-content-addressed-file`'s artifact cache is the one caller
//! outside boot — it checks its own directory once per process, which is why the Windows half is
//! kept cheap enough to disappear beside the work around it.
//!

use std::path::{Path, PathBuf};

/// Why a path the configuration names is not trusted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Untrusted {
    /// It could not be examined at all: it is absent, or something above it refuses to be read.
    /// The resolver reports this as `E0605`, exactly as it reports any other file it cannot read,
    /// and the message is the underlying reader's own.
    Unreadable(String),
    /// It was examined and it fails `rule:config/ownership-is-the-trust-boundary`.
    Breach {
        /// The path and how it fails, in the platform's own terms: a mode and a gid on Unix, a
        /// principal and a right mask on Windows.
        message: String,
        /// The command that repairs this one failure, with the path, the owner or the group's SID
        /// filled in, so an operator can copy it. Built where the failure is found, because only
        /// there is it known which of the repairs applies.
        help: String,
        /// The change this account may make itself to remove a write right another account has,
        /// when the breach is one: `nvs init` applies it to the folder it writes into. `None` for
        /// an owner, a null DACL, or a mode only `sudo` may change. Boxed, so the error every
        /// trust check returns stays the size it was without it.
        repair: Option<Box<Repair>>,
    },
}

/// A write right that other accounts have on a path, and that this account may take away itself.
/// `help` names the same change as commands, so an operator who declines it can still make it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repair {
    path: PathBuf,
    group: Option<String>,
}

impl Repair {
    /// The path the right is on, as the check examined it.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The group that has the right, as the SID `icacls` takes (`*S-1-5-32-545`), on Windows.
    /// `None` on Unix, where the repair is `chmod go-w`.
    #[must_use]
    pub fn group(&self) -> Option<&str> {
        self.group.as_deref()
    }
}

impl Untrusted {
    /// The message, whichever half this is.
    #[must_use]
    pub fn message(&self) -> &str {
        match self {
            Self::Unreadable(message) | Self::Breach { message, .. } => message,
        }
    }

    /// The repair a [`Breach`](Self::Breach) prints, and `None` for a path that could not be
    /// examined: a repair answers a DACL or a mode that was read.
    #[must_use]
    pub fn help(&self) -> Option<&str> {
        match self {
            Self::Breach { help, .. } => Some(help),
            Self::Unreadable(_) => None,
        }
    }

    /// The [`Repair`] this account may apply itself, when the breach has one.
    #[must_use]
    pub fn repair(&self) -> Option<&Repair> {
        match self {
            Self::Breach { repair, .. } => repair.as_deref(),
            Self::Unreadable(_) => None,
        }
    }

    /// A breach of `message` that `help` repairs.
    pub(crate) fn breach(message: String, help: String) -> Self {
        Self::Breach {
            message,
            help,
            repair: None,
        }
    }

    /// A breach of `message` that `help` repairs, and that this account may repair itself by
    /// taking the write right on `path` away from `group`, or from group and others on Unix.
    pub(crate) fn fixable(message: String, help: String, path: &Path, group: Option<&str>) -> Self {
        Self::Breach {
            message,
            help,
            repair: Some(Box::new(Repair {
                path: path.to_path_buf(),
                group: group.map(str::to_owned),
            })),
        }
    }

    /// The path a [`Breach`](Self::Breach) is about, prefixed onto its message.
    ///
    /// Only a breach gains it: the platform check is handed a path and describes what it found as a
    /// predicate (`is group-writable (mode 0775, gid 1000)`), so the caller decides which path the
    /// sentence is about — the file, or the directory holding it. An [`Unreadable`](Self::Unreadable)
    /// is left alone because the resolver already names the path around it.
    fn about(self, path: &Path) -> Self {
        match self {
            Self::Breach {
                message,
                help,
                repair,
            } => Self::Breach {
                message: format!("`{}` {message}", path.display()),
                help,
                repair,
            },
            unreadable => unreadable,
        }
    }

    /// [`about`](Self::about) for the directory `holder`, naming the `link` in it the path goes
    /// through, so the operator sees why a directory off the file's own path was examined.
    fn holding(self, holder: &Path, link: &Path) -> Self {
        match self {
            Self::Breach {
                message,
                help,
                repair,
            } => Self::Breach {
                message: format!(
                    "`{}`, which holds the link `{}`, {message}",
                    holder.display(),
                    link.display()
                ),
                help,
                repair,
            },
            unreadable => unreadable,
        }
    }
}

/// The canonical path `path` names: symlinks resolved, `.` and `..` removed, in the platform's
/// plainest spelling.
///
/// **This is the only canonicalization in the configuration**, and that is a rule rather than a
/// convenience. Two separate questions rest on it — whether a file the tree reads is the one the
/// boundary was checked against (`rule:config/ownership-is-the-trust-boundary`, [`check`] below) and whether an entry file is inside an
/// `[[app]]` root (`rule:config/an-application-is-its-entry-file-path`, [`mod@crate::app`]) — and both are decided by comparing paths
/// afterwards. A second implementation is how one of them ends up accepting a `..` or a symlink
/// that the other refuses, so the comparison's first half is written once and shared.
///
/// # Errors
///
/// Whatever `std::fs::canonicalize` says, which for a path that does not exist is a "not found"
/// every caller reports as `E0605`.
///
pub fn canonical(path: &Path) -> std::io::Result<PathBuf> {
    Ok(platform::simplified(std::fs::canonicalize(path)?))
}

/// `rule:config/ownership-is-the-trust-boundary`'s check on `path` and on the directory that contains it, and the canonical path it names.
///
/// The directory that contains a **file** gets the same check as the file rather than only the mode
/// half of it: an entry can be replaced by anyone who can write the directory, whatever the file's
/// own bits say, and an account that can add an entry there can add one the configuration reads.
///
/// The directory that contains a **folder** gets the owner test and a narrower write test
/// ([`platform::check_parent`]): it fails only when another account can delete or replace the
/// folder in it. A folder's own contents are covered by the folder's own full test, so a right to
/// add entries beside it changes nothing Novis reads. That is the right Windows gives
/// `Authenticated Users` on a non-system drive's root, and on Unix a sticky world-writable
/// directory such as `/tmp`. Telling the two cases apart costs one `stat` of the canonical path.
///
/// **So does the directory that holds each link on `path` as given.** A reload reads `path` through
/// its links again, so whoever can write the directory a link sits in chooses the file the next
/// reload reads. Every prefix of `path` that is a link has its parent checked: a `current` link
/// above the file as well as the file's own link. A path with no link is checked exactly as
/// before. A link's directory has one waiver more than the file's ([`platform::check_link_holder`]):
/// a root-owned directory on a read-only mount skips the mode test, because that is how the
/// kubelet mounts a ConfigMap, at `0777`.
///
/// Cost: one `lstat` per component of `path`, and one check per link found.
///
/// # Errors
///
/// [`Untrusted`], which [`resolve`](crate::resolve) turns into `E0605` when the path could not be
/// examined and `E0607` when it was and failed.
pub fn check(path: &Path) -> Result<PathBuf, Untrusted> {
    check_as(path, &Account::current()?)
}

/// [`check`] for `account` rather than for this process: the same verdict, with `account` the one
/// whose own files pass the owner test. A command that sets up a service runs it for the account
/// the service will run as, so it names the file the service's boot would name.
///
/// # Errors
///
/// As [`check`].
pub fn check_as(path: &Path, account: &Account) -> Result<PathBuf, Untrusted> {
    let canonical = check_alone_as(path, account)?;
    let parent = canonical.parent();
    if let Some(parent) = parent {
        let verdict = if std::fs::metadata(&canonical).is_ok_and(|meta| meta.is_dir()) {
            platform::check_parent(parent, account)
        } else {
            platform::check(parent, account)
        };
        verdict.map_err(|why| why.about(parent))?;
    }
    for link in path.ancestors().filter(|prefix| {
        std::fs::symlink_metadata(prefix).is_ok_and(|meta| meta.file_type().is_symlink())
    }) {
        let Some(holder) = link.parent().filter(|holder| Some(*holder) != parent) else {
            continue;
        };
        platform::check_link_holder(holder, account).map_err(|why| why.holding(holder, link))?;
    }
    Ok(canonical)
}

/// [`check`] on `path` alone, with the directory that contains it left unexamined, and the
/// canonical path it names.
///
/// One caller has a reason for this, and every other path the configuration names takes [`check`]:
/// [`mod@crate::data`]'s default folder, `.nvsdata` beside the binary. Its parent is the binary's
/// own directory, and an account that can write there can already replace the binary, so checking
/// that directory guards nothing the binary itself does not — and on a Windows drive's stock ACL,
/// which lets `Authenticated Users` modify, it would make the default folder unusable everywhere.
///
/// # Errors
///
/// As [`check`], about `path` only.
pub fn check_alone(path: &Path) -> Result<PathBuf, Untrusted> {
    check_alone_as(path, &Account::current()?)
}

/// [`check_alone`] for `account`, as [`check_as`] is [`check`] for it.
///
/// # Errors
///
/// As [`check`], about `path` only.
pub fn check_alone_as(path: &Path, account: &Account) -> Result<PathBuf, Untrusted> {
    let canonical = canonical(path).map_err(|err| Untrusted::Unreadable(err.to_string()))?;
    platform::check(&canonical, account).map_err(|why| why.about(&canonical))?;
    Ok(canonical)
}

/// [`check_alone_as`] on a file that is already open: the verdict is about the bytes `file` reads,
/// whatever its name leads to by now. `meta` is `file`'s own metadata, and `path` is for the
/// messages, and for the mount question a Unix file of another owner asks.
///
/// Cost: nothing past `meta` on Unix for a file `account` owns. On Windows one read of the security
/// descriptor through the handle and one walk of its DACL.
///
/// # Errors
///
/// As [`check`], about `file` only.
pub fn check_open(
    file: &std::fs::File,
    meta: &std::fs::Metadata,
    path: &Path,
    account: &Account,
) -> Result<(), Untrusted> {
    platform::check_open(file, meta, path, account).map_err(|why| why.about(path))
}

/// The account a check judges for: a file it owns passes the owner test.
///
/// A uid on Unix and a SID on Windows, and never a display name for the comparison, because a name
/// is localized and a rename does not move it. The name it was given by is kept for the messages
/// alone. [`Account::current`] is this process's account, which [`check`] judges for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    /// The uid on Unix, the SID on Windows.
    id: platform::Id,
    /// The name the caller gave, and `None` for this process's own account.
    name: Option<String>,
}

impl Account {
    /// This process's own account.
    ///
    /// # Errors
    ///
    /// [`Untrusted::Unreadable`] when Windows cannot read this process's token.
    pub fn current() -> Result<Self, Untrusted> {
        Ok(Self {
            id: platform::current()?,
            name: None,
        })
    }

    /// The account `name` names on this machine.
    ///
    /// On Unix a number is a uid, and any other name is looked up in the password database. On
    /// Windows `LocalSystem`, `SYSTEM` and `NT AUTHORITY\SYSTEM` are the well-known SID, and
    /// `NT SERVICE\<service>` is computed as Windows computes it, because that account does not
    /// resolve until the service is installed. Any other name is looked up.
    ///
    /// # Errors
    ///
    /// A message that says no such account exists on this machine.
    pub fn named(name: &str) -> Result<Self, String> {
        let name = name.trim();
        Ok(Self {
            id: platform::named(name)?,
            name: Some(name.to_string()),
        })
    }

    /// The name the caller gave, or `None` for this process's own account.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// Whether this account is a member of `BUILTIN\Administrators`, directly or through a nested
    /// group. A lookup that fails answers `false`. It is the test the owner check applies to an
    /// owner that is not the judged account, `SYSTEM` or `Administrators` itself.
    #[cfg(windows)]
    #[must_use]
    pub fn administrator(&self) -> bool {
        platform::in_administrators(&self.id)
    }

    /// The account as a breach message names it.
    fn label(&self) -> String {
        match &self.name {
            None => "this account".to_string(),
            Some(name) => format!("the account `{name}`"),
        }
    }
}

/// `rule:config/a-secret-file-is-checked-for-integrity-and-advised-on-exposure`'s advisory half: how an account other than this one may **read** `path`, or `None`.
///
/// Integrity is enforced and confidentiality is only advised, and the reason is that the two
/// questions have different answers in a container: Compose mounts a secret `0444` and a Kubernetes
/// secret volume defaults to `0644`, so refusing a readable secret file would refuse the normal
/// deployment of every one of them. A path this cannot examine answers `None` — an advisory that
/// cannot be established is not raised, and [`check`] has already refused anything worth refusing
/// about a path that cannot be examined.
#[must_use]
pub fn exposure(path: &Path) -> Option<String> {
    platform::exposure(path)
}

/// This account's SID as SDDL writes it, or `None` if the token cannot be read.
///
/// [`mod@crate::data`] needs it to *build* a security descriptor for the data folder, which is the
/// one thing this module does not otherwise do; the SID lives here because the call that reads it
/// is already here, under the same `#[expect]` and for the same reason. It is the SID and never the
/// display name for `rule:config/ownership-is-the-trust-boundary`'s reason: a name is localized and a rename does not move it.
#[cfg(windows)]
#[must_use]
pub(crate) fn owner_sid() -> Option<String> {
    platform::owner_sid()
}

#[cfg(unix)]
mod platform {
    use std::path::{Path, PathBuf};

    use super::{Account, Untrusted};

    /// Nothing to simplify: `fs::canonicalize` already returns an ordinary absolute path here.
    pub(super) fn simplified(path: PathBuf) -> PathBuf {
        path
    }

    /// The owner is `me` or root, and neither the group nor the world may write.
    ///
    /// **The owner test is waived on a read-only mount** ([`read_only_mount`]): no account on this
    /// host can change the path through that mount, which is what the owner test guards against.
    /// A container's `-v ./app:/app:ro` is that case, and its files belong to the host's account,
    /// not the container's. The mode test still runs there, so a group- or world-writable mode is
    /// refused on a read-only mount too: it says the files are meant to be shared, and a later
    /// read-write mount of the same tree would serve them.
    pub(super) fn check(path: &Path, me: &Account) -> Result<(), Untrusted> {
        judged(path, &stat(path)?, me, || read_only_mount(path))
    }

    /// [`check`] on an open file, from the metadata its handle gave.
    pub(super) fn check_open(
        _file: &std::fs::File,
        meta: &std::fs::Metadata,
        path: &Path,
        me: &Account,
    ) -> Result<(), Untrusted> {
        judged(path, &stat_of(meta), me, || read_only_mount(path))
    }

    /// [`check`] on the directory that contains a checked folder: the owner test unchanged, and
    /// the mode test waived when the sticky bit is set.
    ///
    /// With the sticky bit, only an entry's owner, the directory's owner and root may delete or
    /// rename an entry. The folder inside has already passed its own owner test, and this
    /// directory's owner passes it here, so no other account can replace the folder. Without the
    /// sticky bit, a group or world write bit lets anyone delete it, and [`check`]'s verdict
    /// stands.
    pub(super) fn check_parent(path: &Path, me: &Account) -> Result<(), Untrusted> {
        let found = stat(path)?;
        let sticky = found.mode & 0o1000 != 0;
        let stat = Stat {
            mode: if sticky {
                found.mode & !0o022
            } else {
                found.mode
            },
            ..found
        };
        judged(path, &stat, me, || read_only_mount(path))
    }

    /// An account is its uid.
    pub(super) type Id = u32;

    /// This process's effective uid.
    #[expect(
        unsafe_code,
        reason = "`geteuid` has no safe spelling in `std`; it takes no argument, cannot fail, and \
                  returns a plain `uid_t`, so the call is unsafe only because it is `extern`"
    )]
    pub(super) fn current() -> Result<Id, Untrusted> {
        Ok(unsafe { libc::geteuid() })
    }

    /// A number as a uid, and any other name from the password database.
    pub(super) fn named(name: &str) -> Result<Id, String> {
        if let Ok(uid) = name.parse::<u32>() {
            return Ok(uid);
        }
        lookup(name)?.ok_or_else(|| format!("no account named `{name}` exists on this machine"))
    }

    /// The uid `name` has in the password database, or `None` when it has none.
    #[expect(
        unsafe_code,
        reason = "`getpwnam_r` has no spelling in `std`; it writes into a record and a buffer \
                  this function owns, and is unsafe only because it is `extern`"
    )]
    fn lookup(name: &str) -> Result<Option<Id>, String> {
        let Ok(wanted) = std::ffi::CString::new(name) else {
            return Ok(None);
        };
        let mut buffer: Vec<libc::c_char> = vec![0; 4096];
        loop {
            let mut record = std::mem::MaybeUninit::<libc::passwd>::uninit();
            let mut found: *mut libc::passwd = std::ptr::null_mut();
            let status = unsafe {
                libc::getpwnam_r(
                    wanted.as_ptr(),
                    record.as_mut_ptr(),
                    buffer.as_mut_ptr(),
                    buffer.len(),
                    &mut found,
                )
            };
            if status == libc::ERANGE && buffer.len() < 1 << 20 {
                buffer.resize(buffer.len() * 4, 0);
                continue;
            }
            if status != 0 {
                return Err(format!(
                    "the account `{name}` could not be looked up: {}",
                    std::io::Error::from_raw_os_error(status)
                ));
            }
            if found.is_null() {
                return Ok(None);
            }
            // A zero status with a non-null `found` means the call filled `record`.
            return Ok(Some(unsafe { record.assume_init() }.pw_uid));
        }
    }

    /// What [`check`] reads of `path`.
    fn stat(path: &Path) -> Result<Stat, Untrusted> {
        let meta = std::fs::metadata(path).map_err(|err| Untrusted::Unreadable(err.to_string()))?;
        Ok(stat_of(&meta))
    }

    /// The part of `meta` a check judges.
    fn stat_of(meta: &std::fs::Metadata) -> Stat {
        use std::os::unix::fs::MetadataExt;

        Stat {
            owner: meta.uid(),
            gid: meta.gid(),
            mode: meta.mode() & 0o7777,
        }
    }

    /// [`check`] on a directory that holds a link the configuration's path goes through, with one
    /// waiver more: **a root-owned directory on a read-only mount skips the mode test too.**
    ///
    /// That is the kubelet's ConfigMap volume. It mounts the directory `0777 root:root` on a
    /// read-only file system, with each key a link into a timestamped folder it swaps. No account
    /// in the pod can write it, and only the kubelet, as root on the node, changes it. A directory
    /// another account owns, or one on a writable mount, gets [`check`] unchanged.
    pub(super) fn check_link_holder(path: &Path, me: &Account) -> Result<(), Untrusted> {
        judged_link_holder(path, &stat(path)?, me, || read_only_mount(path))
    }

    /// [`check_link_holder`]'s verdict on `stat`, read from `path`, for the account `me`.
    /// `read_only` is asked only of a directory root owns, or, as [`judged`] asks it, of one
    /// another account owns.
    pub(super) fn judged_link_holder(
        path: &Path,
        stat: &Stat,
        me: &Account,
        read_only: impl FnOnce() -> bool,
    ) -> Result<(), Untrusted> {
        if stat.owner != 0 {
            return judged(path, stat, me, read_only);
        }
        if read_only() {
            return Ok(());
        }
        judged(path, stat, me, || false)
    }

    /// What [`check`] reads of a path: its owner, its group and its permission bits.
    pub(super) struct Stat {
        pub(super) owner: u32,
        pub(super) gid: u32,
        pub(super) mode: u32,
    }

    /// [`check`]'s verdict on `stat`, read from `path`, for the account `me`. `read_only` is
    /// asked only of a path another account owns.
    ///
    /// The help is the one command that repairs what was found. `chown` comes first because a
    /// mode is only this account's to change once the path is its own or root's, and `chmod` is
    /// prefixed with `sudo` unless the path is this process's own: when the check is for a named
    /// account, the operator who reads the repair is not that account.
    pub(super) fn judged(
        path: &Path,
        stat: &Stat,
        account: &Account,
        read_only: impl FnOnce() -> bool,
    ) -> Result<(), Untrusted> {
        let Stat { owner, gid, mode } = *stat;
        let me = account.id;
        if owner != me && owner != 0 && !read_only() {
            let quoted = quoted(path);
            let mut help = format!("run `sudo chown root {quoted}`.");
            if me != 0 {
                let who = match account.name() {
                    None => "The account that runs `nvs`".to_string(),
                    Some(name) => format!("The account `{name}`"),
                };
                help.push_str(&format!(
                    " {who} (uid {me}) may own it instead: `sudo chown {me} {quoted}`."
                ));
            }
            return Err(Untrusted::breach(
                format!(
                    "is owned by uid {owner}, which is neither {} (uid {me}) nor root",
                    account.label()
                ),
                help,
            ));
        }
        let who = match (mode & 0o020, mode & 0o002) {
            (0, 0) => return Ok(()),
            (0, _) => "world-writable",
            (_, 0) => "group-writable",
            _ => "group- and world-writable",
        };
        let message = format!("is {who} (mode {mode:04o}, gid {gid})");
        if owner == me && account.name().is_none() {
            let help = format!("run `chmod go-w {}`.", quoted(path));
            return Err(Untrusted::fixable(message, help, path, None));
        }
        Err(Untrusted::breach(
            message,
            format!("run `sudo chmod go-w {}`.", quoted(path)),
        ))
    }

    /// `path` as a POSIX shell reads it back: bare when every byte is one no shell treats
    /// specially, and in single quotes otherwise, with each `'` closed, escaped and reopened.
    fn quoted(path: &Path) -> String {
        let text = path.to_string_lossy();
        let plain = text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"/._-+,:@%".contains(&byte));
        if plain && !text.is_empty() {
            return text.into_owned();
        }
        format!("'{}'", text.replace('\'', r"'\''"))
    }

    /// Whether the file system `path` is on is mounted read-only (`statvfs` reports `ST_RDONLY`).
    /// `false` when it cannot be asked, so a path that cannot be asked keeps the owner test.
    ///
    /// Cost: one `statvfs`, asked only of a path another account owns.
    #[expect(
        unsafe_code,
        reason = "`statvfs` has no safe spelling in `std`; it reads a NUL-terminated path this \
                  function owns and fills a `statvfs` it reads only after the call returned 0"
    )]
    pub(super) fn read_only_mount(path: &Path) -> bool {
        use std::os::unix::ffi::OsStrExt;

        let Ok(name) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
            return false;
        };
        let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
        if unsafe { libc::statvfs(name.as_ptr(), stat.as_mut_ptr()) } != 0 {
            return false;
        }
        let stat = unsafe { stat.assume_init() };
        stat.f_flag & libc::ST_RDONLY != 0
    }

    /// The read half of the same mode bits, as a predicate for the warning to prefix a path onto.
    pub(super) fn exposure(path: &Path) -> Option<String> {
        use std::os::unix::fs::MetadataExt;

        let meta = std::fs::metadata(path).ok()?;
        let mode = meta.mode() & 0o7777;
        let who = match (mode & 0o040, mode & 0o004) {
            (0, 0) => return None,
            (0, _) => "world-readable",
            (_, 0) => "group-readable",
            _ => "group- and world-readable",
        };
        Some(format!("is {who} (mode {mode:04o}, gid {})", meta.gid()))
    }
}

#[cfg(windows)]
mod platform {
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::sync::OnceLock;

    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_SUCCESS, GENERIC_ALL, GENERIC_READ, GENERIC_WRITE, HANDLE, LocalFree,
    };
    use windows_sys::Win32::NetworkManagement::NetManagement::{
        LG_INCLUDE_INDIRECT, LOCALGROUP_USERS_INFO_0, MAX_PREFERRED_LENGTH, NERR_Success,
        NetApiBufferFree, NetUserGetLocalGroups,
    };
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, GetNamedSecurityInfoW, GetSecurityInfo, SE_FILE_OBJECT,
    };
    use windows_sys::Win32::Security::{
        ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, CreateWellKnownSid, DACL_SECURITY_INFORMATION, GetAce,
        GetLengthSid, GetTokenInformation, INHERIT_ONLY_ACE, LookupAccountNameW, LookupAccountSidW,
        OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SECURITY_MAX_SID_SIZE,
        SID_NAME_USE, SidTypeUser, TOKEN_QUERY, TOKEN_USER, TokenUser, WELL_KNOWN_SID_TYPE,
        WinBuiltinAdministratorsSid, WinCreatorOwnerRightsSid, WinCreatorOwnerSid,
        WinLocalServiceSid, WinLocalSystemSid,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        DELETE, FILE_ALL_ACCESS, FILE_APPEND_DATA, FILE_DELETE_CHILD, FILE_GENERIC_READ,
        FILE_GENERIC_WRITE, FILE_READ_DATA, FILE_WRITE_ATTRIBUTES, FILE_WRITE_DATA, FILE_WRITE_EA,
        WRITE_DAC, WRITE_OWNER,
    };
    use windows_sys::Win32::System::SystemServices::{
        ACCESS_ALLOWED_ACE_TYPE, ACCESS_ALLOWED_CALLBACK_ACE_TYPE, ACCESS_DENIED_ACE_TYPE,
        ACCESS_DENIED_CALLBACK_ACE_TYPE, ACCESS_DENIED_CALLBACK_OBJECT_ACE_TYPE,
        ACCESS_DENIED_OBJECT_ACE_TYPE, SYSTEM_ACCESS_FILTER_ACE_TYPE, SYSTEM_ALARM_ACE_TYPE,
        SYSTEM_ALARM_OBJECT_ACE_TYPE, SYSTEM_AUDIT_ACE_TYPE, SYSTEM_AUDIT_CALLBACK_ACE_TYPE,
        SYSTEM_AUDIT_OBJECT_ACE_TYPE,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    use super::{Account, Untrusted};

    /// The `Administrators` group as `icacls` takes it.
    const ADMINISTRATORS: &str = "*S-1-5-32-544";

    /// The help for an owner outside the boundary: make `Administrators` the owner.
    ///
    /// That owner passes whichever account runs `nvs`, a service's included. Only an elevated
    /// prompt may give a path to a group the caller's filtered token holds as deny-only, so the
    /// help says which prompt. Its last sentence is the case that sends people here: a file an
    /// administrator creates in a normal prompt is owned by their own account, which passes only
    /// while that account is the one running `nvs`.
    fn owner_help(path: &Path) -> String {
        let quoted = quoted(path);
        format!(
            "run `icacls {quoted} /setowner {ADMINISTRATORS}` in a prompt started with \
             \"Run as administrator\". `{ADMINISTRATORS}` is the `Administrators` group. \
             A file you create in a normal prompt is owned by your own account. That owner is \
             allowed only while your account runs `nvs`."
        )
    }

    /// The help for a write right that reaches `sid`: remove the group the breach named.
    ///
    /// By the SID the breach printed, because `icacls` resolves a name in the language Windows is
    /// installed in, so the English one maps to no account anywhere else. `/inheritance:d` comes
    /// first because an inherited entry is not the path's to remove until it is copied. And
    /// `/remove:g` takes every right that group was granted, read included, which is why the grant
    /// that gives reading back is the last thing this says: a directory holding the binary has to
    /// stay runnable by the accounts that were only ever refused *write*.
    fn group_help(path: &Path, sid: &str) -> String {
        let quoted = quoted(path);
        let read = if is_directory(path) {
            "(OI)(CI)RX"
        } else {
            "RX"
        };
        format!(
            "run `icacls {quoted} /inheritance:d`, then `icacls {quoted} /remove:g {sid}`. \
             The second command also removes the right to read. To let every account read again, \
             run `icacls {quoted} /grant *S-1-5-32-545:{read}`."
        )
    }

    /// The help for a null DACL: replace it with one that gives full control to `Administrators`,
    /// `SYSTEM` and `me`, and to nobody else.
    fn null_dacl_help(path: &Path, me: &str) -> String {
        let quoted = quoted(path);
        let full = if is_directory(path) { "(OI)(CI)F" } else { "F" };
        format!(
            "run `icacls {quoted} /inheritance:r /grant:r {ADMINISTRATORS}:{full} \
             *S-1-5-18:{full} *{me}:{full}` in a prompt started with \"Run as administrator\". \
             This gives full control to administrators, `SYSTEM` and the account that runs `nvs`."
        )
    }

    /// `path` as `cmd` and PowerShell both read it back as one argument. A Windows path cannot
    /// contain `"`, so the quotes need no escape.
    fn quoted(path: &Path) -> String {
        format!("\"{}\"", path.display())
    }

    /// Whether `path` is a directory, which takes the inheritance flags `(OI)(CI)` a file does not.
    fn is_directory(path: &Path) -> bool {
        std::fs::metadata(path).is_ok_and(|meta| meta.is_dir())
    }

    /// A SID, held in `u32` words because a `SID` is `DWORD`-aligned.
    ///
    /// The words past the SID's own length are zero, and a SID says its own length. So `==` on two
    /// of them says whether they name the same account.
    ///
    /// **Memory:** 68 bytes, the longest a SID can be, and no allocation. The compile cache checks
    /// up to 256 folders in one command, and each check compares about ten of these.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) struct Sid([u32; SID_WORDS]);

    /// The words of the longest SID.
    const SID_WORDS: usize = (SECURITY_MAX_SID_SIZE as usize).div_ceil(size_of::<u32>());

    impl Sid {
        /// A buffer with no SID in it yet, for a call that writes one.
        const EMPTY: Self = Self([0; SID_WORDS]);

        /// The buffer as the pointer a call that writes a SID takes. It has room for
        /// `SECURITY_MAX_SID_SIZE` bytes.
        fn as_mut_psid(&mut self) -> PSID {
            self.0.as_mut_ptr().cast()
        }
    }

    /// Every right that lets a principal change the bytes, the name or the ACL. `WRITE_DAC` and
    /// `WRITE_OWNER` are in it because either one buys all the others in a second step.
    const WRITE_RIGHTS: u32 = FILE_WRITE_DATA
        | FILE_APPEND_DATA
        | FILE_WRITE_EA
        | FILE_WRITE_ATTRIBUTES
        | DELETE
        | WRITE_DAC
        | WRITE_OWNER;

    /// Every right on a directory that lets a principal delete or replace a folder inside it:
    /// `FILE_DELETE_CHILD` deletes any entry whatever the entry's own DACL says, and `WRITE_DAC`
    /// and `WRITE_OWNER` buy that right in a second step. Adding entries is not in it, so the
    /// `Modify` right Windows gives `Authenticated Users` on a non-system drive's root passes.
    const REPLACE_RIGHTS: u32 = FILE_DELETE_CHILD | WRITE_DAC | WRITE_OWNER;

    /// The trustees `rule:config/ownership-is-the-trust-boundary` lets hold a write right, besides
    /// a member of `Administrators`: the path's owner when it has one, the judged account,
    /// `SYSTEM`, `Administrators`, `NT SERVICE\TrustedInstaller`, `OWNER RIGHTS`, which is the
    /// owner, and `CREATOR OWNER`, which matches no account when access is checked. Every other
    /// trustee is "another account", which is the Windows half of Unix's group and world bits.
    ///
    /// Cost: a copy of seven SIDs per checked path, and no allocation.
    fn trusted(owner: Option<Sid>, account: &Account) -> Result<[Sid; 7], Untrusted> {
        let [
            administrators,
            system,
            owner_rights,
            creator_owner,
            installer,
        ] = *fixed()?;
        Ok([
            account.id,
            owner.unwrap_or(account.id),
            administrators,
            system,
            owner_rights,
            creator_owner,
            installer,
        ])
    }

    /// The trusted SIDs that are the same on every machine: `Administrators`, `SYSTEM`,
    /// `OWNER RIGHTS`, `CREATOR OWNER` and `NT SERVICE\TrustedInstaller`, in that order.
    ///
    /// They are built once per process. A failure is not kept, so the next check tries again.
    /// **Memory:** 340 bytes per process.
    fn fixed() -> Result<&'static [Sid; 5], Untrusted> {
        static FIXED: OnceLock<[Sid; 5]> = OnceLock::new();
        if let Some(sids) = FIXED.get() {
            return Ok(sids);
        }
        let sids = [
            well_known(WinBuiltinAdministratorsSid)?,
            well_known(WinLocalSystemSid)?,
            well_known(WinCreatorOwnerRightsSid)?,
            well_known(WinCreatorOwnerSid)?,
            service_sid("TrustedInstaller"),
        ];
        Ok(FIXED.get_or_init(|| sids))
    }

    /// One trustee's entries in a DACL, folded in the order Windows evaluates them.
    struct Grant {
        trustee: Sid,
        allowed: u32,
        denied: u32,
    }

    /// What one walk of a DACL finds: each trustee's effective rights in the order the trustees
    /// first appear, and the rights that entries of a kind the walk cannot read allow.
    struct Walk {
        grants: Vec<Grant>,
        unknown: Option<(u32, u32)>,
    }

    impl Walk {
        /// The first trustee that holds a right in `refused` and is neither in `trusted` nor a
        /// member of `Administrators`, with its rights. Each trustee is one [`Grant`], so the
        /// group lookup runs at most once per distinct trustee, and only for one that holds a
        /// refused right.
        fn untrusted(&self, trusted: &[Sid], refused: u32) -> Option<(&Sid, u32)> {
            self.grants
                .iter()
                .filter(|grant| grant.allowed & refused != 0)
                .find(|grant| {
                    !trusted.contains(&grant.trustee) && !in_administrators(&grant.trustee)
                })
                .map(|grant| (&grant.trustee, grant.allowed))
        }
    }

    /// The English names of the well-known groups a breach most often names. Windows gives these
    /// names in the installed language, so a message and its search on the web differ by machine.
    /// Every other account keeps the name this machine gives it.
    const WELL_KNOWN: [(&str, &str); 6] = [
        ("S-1-1-0", "Everyone"),
        ("S-1-5-7", "NT AUTHORITY\\ANONYMOUS LOGON"),
        ("S-1-5-11", "NT AUTHORITY\\Authenticated Users"),
        ("S-1-5-19", "NT AUTHORITY\\LOCAL SERVICE"),
        ("S-1-5-32-545", "BUILTIN\\Users"),
        ("S-1-5-32-546", "BUILTIN\\Guests"),
    ];

    /// `sid` as a breach names it: its name and its SID always, and the SID as `icacls` takes it
    /// (`*S-1-5-32-545`), when Windows can write it as text. A group on [`WELL_KNOWN`] has its
    /// English name, and any other has the name this machine gives it.
    fn trustee(sid: &Sid) -> (String, Option<String>) {
        let text = sid_text(sid);
        let bare = text.trim_matches('`');
        let star = bare.starts_with("S-").then(|| format!("*{bare}"));
        let english = WELL_KNOWN
            .iter()
            .find(|(known, _)| *known == bare)
            .map(|(_, name)| (*name).to_owned());
        let name = english.or_else(|| account_name(sid).map(|(name, _)| name));
        let label = match (name, &star) {
            (Some(name), Some(star)) => format!("`{name}` (`{star}`)"),
            (_, Some(star)) => format!("`{star}`"),
            (_, None) => text,
        };
        (label, star)
    }

    /// `fs::canonicalize` returns a verbatim `\\?\` path, and the rest of the tree — a diagnostic,
    /// the boot log, `rule:config/every-matching-app-block-applies-least-specific-first`'s prefix
    /// match — wants the ordinary one, which [`nvs_diagnostics::plain_path`] gives.
    pub(super) fn simplified(path: PathBuf) -> PathBuf {
        nvs_diagnostics::plain_path(&path).into_owned()
    }

    /// [`check`] alone: Windows has no read-only mount, so a directory that holds a link has no
    /// waiver the file's own directory lacks.
    pub(super) fn check_link_holder(path: &Path, me: &Account) -> Result<(), Untrusted> {
        check(path, me)
    }

    /// An account is its SID.
    pub(super) type Id = Sid;

    /// This process's own user SID.
    pub(super) fn current() -> Result<Id, Untrusted> {
        token_user()
    }

    /// The SID `name` names: the well-known one for `LocalSystem`, the computed one for
    /// `NT SERVICE\<service>`, and `LookupAccountNameW`'s for any other name.
    pub(super) fn named(name: &str) -> Result<Id, String> {
        if is_local_system(name) {
            return well_known(WinLocalSystemSid).map_err(|why| why.message().to_string());
        }
        if is_local_service(name) {
            return well_known(WinLocalServiceSid).map_err(|why| why.message().to_string());
        }
        let prefix = r"NT SERVICE\";
        if name.len() > prefix.len()
            && name.is_char_boundary(prefix.len())
            && name[..prefix.len()].eq_ignore_ascii_case(prefix)
        {
            return Ok(service_sid(&name[prefix.len()..]));
        }
        lookup(name)
    }

    /// Whether `name` is one of the ways to write `LocalSystem`.
    fn is_local_system(name: &str) -> bool {
        [
            "LocalSystem",
            "SYSTEM",
            r"NT AUTHORITY\SYSTEM",
            r".\LocalSystem",
        ]
        .iter()
        .any(|known| name.eq_ignore_ascii_case(known))
    }

    /// Whether `name` is one of the ways the service manager writes `LocalService`. Its display
    /// name is localized, so a lookup by name finds it only on an English system.
    fn is_local_service(name: &str) -> bool {
        [
            "LocalService",
            "LOCAL SERVICE",
            r"NT AUTHORITY\LocalService",
            r"NT AUTHORITY\LOCAL SERVICE",
        ]
        .iter()
        .any(|known| name.eq_ignore_ascii_case(known))
    }

    /// The SID of the virtual account `NT SERVICE\<service>`, computed as Windows computes it:
    /// `S-1-5-80-`, then the SHA-1 of the upper-case service name in UTF-16LE as five
    /// sub-authorities. The SCM resolves the name only once the service is installed, and an
    /// install checks before that.
    pub(super) fn service_sid(service: &str) -> Sid {
        use sha1::{Digest, Sha1};

        let name: Vec<u8> = service
            .to_uppercase()
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let digest = Sha1::digest(&name);
        // Revision 1, six sub-authorities, and the NT authority, 5, in the layout a `SID` has.
        let mut sid = Sid::EMPTY;
        sid.0[..3].copy_from_slice(&[
            u32::from_ne_bytes([1, 6, 0, 0]),
            u32::from_ne_bytes([0, 0, 0, 5]),
            80,
        ]);
        let (hash, _) = digest.as_chunks::<4>();
        for (word, bytes) in sid.0[3..].iter_mut().zip(hash) {
            *word = u32::from_le_bytes(*bytes);
        }
        sid
    }

    /// The SID `LookupAccountNameW` gives for `name` on this machine.
    #[expect(
        unsafe_code,
        reason = "the two-call size-then-read shape `LookupAccountNameW` requires, into buffers \
                  this function owns. `sid` has the documented maximum, and `sid_len` says so. \
                  `domain` has the size the first call said"
    )]
    fn lookup(name: &str) -> Result<Sid, String> {
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let missing = || format!("no account named `{name}` exists on this machine");
        let mut sid_len = 0u32;
        let mut domain_len = 0u32;
        let mut kind: SID_NAME_USE = 0;
        // The first call is the size query and is expected to fail with a too-small buffer.
        unsafe {
            LookupAccountNameW(
                std::ptr::null(),
                wide.as_ptr(),
                std::ptr::null_mut(),
                &mut sid_len,
                std::ptr::null_mut(),
                &mut domain_len,
                &mut kind,
            )
        };
        if sid_len == 0 {
            return Err(missing());
        }
        let mut sid = Sid::EMPTY;
        sid_len = SECURITY_MAX_SID_SIZE;
        let mut domain: Vec<u16> = vec![0; domain_len.max(1) as usize];
        domain_len = domain_len.max(1);
        let found = unsafe {
            LookupAccountNameW(
                std::ptr::null(),
                wide.as_ptr(),
                sid.as_mut_psid(),
                &mut sid_len,
                domain.as_mut_ptr(),
                &mut domain_len,
                &mut kind,
            )
        };
        if found == 0 {
            return Err(missing());
        }
        Ok(sid)
    }

    /// The owner is trusted and no untrusted principal has an effective write right.
    pub(super) fn check(path: &Path, me: &Account) -> Result<(), Untrusted> {
        checked(path, me, WRITE_RIGHTS)
    }

    /// [`check`] on the directory that contains a checked folder: the owner is trusted and no
    /// untrusted principal has an effective [`REPLACE_RIGHTS`] right. The folder's own `DELETE`
    /// right is in the folder's own test.
    pub(super) fn check_parent(path: &Path, me: &Account) -> Result<(), Untrusted> {
        checked(path, me, REPLACE_RIGHTS)
    }

    /// [`check`] on an open file, through its handle. A handle opened for reading has the right to
    /// read the descriptor.
    #[expect(
        unsafe_code,
        reason = "the handle is borrowed for the whole call of `GetSecurityInfo`, which writes \
                  three pointers this function owns. A failed call allocates nothing. After a \
                  successful one, `owner` and `dacl` are null or point into `descriptor`, which is \
                  freed once, after `examine` has returned a verdict that borrows nothing from it"
    )]
    pub(super) fn check_open(
        file: &std::fs::File,
        _meta: &std::fs::Metadata,
        path: &Path,
        me: &Account,
    ) -> Result<(), Untrusted> {
        use std::os::windows::io::AsRawHandle as _;

        let mut owner: PSID = std::ptr::null_mut();
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        let status = unsafe {
            GetSecurityInfo(
                file.as_raw_handle(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                std::ptr::null_mut(),
                &mut dacl,
                std::ptr::null_mut(),
                &mut descriptor,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(Untrusted::Unreadable(format!(
                "its security descriptor could not be read (win32 error {status})"
            )));
        }
        let verdict = unsafe { examine(path, owner, dacl, me, WRITE_RIGHTS) };
        unsafe { LocalFree(descriptor) };
        verdict
    }

    /// The owner is trusted and no untrusted principal has an effective right in `rights`.
    #[expect(
        unsafe_code,
        reason = "`GetNamedSecurityInfoW` reads the null-terminated path and writes three \
                  pointers this function owns. A failed call allocates nothing. After a \
                  successful one, `owner` and `dacl` are null or point into `descriptor`, which is \
                  freed once, after `examine` has returned a verdict that borrows nothing from it"
    )]
    fn checked(path: &Path, me: &Account, rights: u32) -> Result<(), Untrusted> {
        let wide = wide(path);
        let mut owner: PSID = std::ptr::null_mut();
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        let status = unsafe {
            GetNamedSecurityInfoW(
                wide.as_ptr(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                std::ptr::null_mut(),
                &mut dacl,
                std::ptr::null_mut(),
                &mut descriptor,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(Untrusted::Unreadable(format!(
                "its security descriptor could not be read (win32 error {status})"
            )));
        }
        let verdict = unsafe { examine(path, owner, dacl, me, rights) };
        unsafe { LocalFree(descriptor) };
        verdict
    }

    /// The path as the null-terminated wide string every `advapi32` entry point takes.
    fn wide(path: &Path) -> Vec<u16> {
        let path = path.as_os_str();
        // The length in bytes is never less than the length in `u16`s, so this is one allocation.
        let mut wide = Vec::with_capacity(path.len() + 1);
        wide.extend(path.encode_wide());
        wide.push(0);
        wide
    }

    /// `rule:config/a-secret-file-is-checked-for-integrity-and-advised-on-exposure`'s advisory: the first untrusted principal with an effective *read* right, if any.
    ///
    /// The DACL alone, since the owner is not the question here — an owner outside the boundary has
    /// already failed [`check`], and nothing is advised about a path this cannot examine.
    #[expect(
        unsafe_code,
        reason = "the same read as in `checked`. A failed call allocates nothing. After a \
                  successful one, `owner` and `dacl` are null or point into `descriptor`, which is \
                  freed once, after `readable_by_others` has returned text of its own"
    )]
    pub(super) fn exposure(path: &Path) -> Option<String> {
        let me = Account {
            id: token_user().ok()?,
            name: None,
        };
        let wide = wide(path);
        let mut owner: PSID = std::ptr::null_mut();
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        let status = unsafe {
            GetNamedSecurityInfoW(
                wide.as_ptr(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                std::ptr::null_mut(),
                &mut dacl,
                std::ptr::null_mut(),
                &mut descriptor,
            )
        };
        if status != ERROR_SUCCESS {
            return None;
        }
        let found = unsafe { readable_by_others(owner, dacl, &me) };
        unsafe { LocalFree(descriptor) };
        found
    }

    /// The first trustee outside [`trusted`] with `FILE_READ_DATA`, which is the one right that
    /// hands over the credential itself.
    ///
    /// # Safety
    ///
    /// `owner` is null or points to a valid SID, and `dacl` is null or points to a valid ACL. Both
    /// stay in place and unchanged until this returns.
    #[expect(
        unsafe_code,
        reason = "both pointers are the caller's to answer for, and each is read only after the \
                  test that it is not null"
    )]
    unsafe fn readable_by_others(owner: PSID, dacl: *const ACL, me: &Account) -> Option<String> {
        if dacl.is_null() {
            return Some("has a null DACL, which grants every account every right".to_string());
        }
        let walk = unsafe { walk(dacl) }.ok()?;
        if let Some((kind, rights)) = walk
            .unknown
            .filter(|(_, rights)| rights & FILE_READ_DATA != 0)
        {
            return Some(format!(
                "has an access entry of type {kind}, which this check cannot read, granting \
                 rights {rights:#010x}"
            ));
        }
        let owner = if owner.is_null() {
            None
        } else {
            Some(unsafe { copy_sid(owner) }.ok()?)
        };
        let trusted = trusted(owner, me).ok()?;
        let (sid, rights) = walk.untrusted(&trusted, FILE_READ_DATA)?;
        let (label, _) = trustee(sid);
        Some(format!(
            "grants read access to {label}, rights {rights:#010x}"
        ))
    }

    /// `rule:config/ownership-is-the-trust-boundary` against one descriptor of `path`: the owner
    /// first, then one walk of the DACL for a trustee outside [`trusted`] with a right in
    /// `refused`, which is [`WRITE_RIGHTS`] or [`REPLACE_RIGHTS`]. Each breach carries the
    /// `icacls` command that repairs it, with `path` filled in. The help is built only for a
    /// breach, so a path that passes costs nothing more than the check.
    ///
    /// # Safety
    ///
    /// `owner` is null or points to a valid SID, and `dacl` is null or points to a valid ACL. Both
    /// stay in place and unchanged until this returns.
    #[expect(
        unsafe_code,
        reason = "both pointers are the caller's to answer for, and each is read only after the \
                  test that it is not null"
    )]
    unsafe fn examine(
        path: &Path,
        owner: PSID,
        dacl: *const ACL,
        account: &Account,
        refused: u32,
    ) -> Result<(), Untrusted> {
        if owner.is_null() {
            return Err(Untrusted::breach(
                "has no owner in its security descriptor".to_string(),
                owner_help(path),
            ));
        }
        let owner = unsafe { copy_sid(owner) }?;
        let [administrators, system, ..] = *fixed()?;
        if owner != account.id
            && ![administrators, system].contains(&owner)
            && !in_administrators(&owner)
        {
            return Err(Untrusted::breach(
                format!(
                    "is owned by {}, which is neither {} nor an administrator",
                    sid_text(&owner),
                    account.label()
                ),
                owner_help(path),
            ));
        }
        if dacl.is_null() {
            // A null DACL is not an empty one: it grants every account every right.
            let me = sid_text(&account.id);
            return Err(Untrusted::breach(
                "has a null DACL, which grants every account every right".to_string(),
                null_dacl_help(path, me.trim_matches('`')),
            ));
        }
        let what = if refused == WRITE_RIGHTS {
            "write access"
        } else {
            "the right to delete the folders in it"
        };
        let walk = unsafe { walk(dacl) }?;
        if let Some((kind, rights)) = walk.unknown.filter(|(_, rights)| rights & refused != 0) {
            let me = sid_text(&account.id);
            return Err(Untrusted::breach(
                format!(
                    "has an access entry of type {kind}, which this check cannot read, granting \
                     {what} (rights {rights:#010x})"
                ),
                null_dacl_help(path, me.trim_matches('`')),
            ));
        }
        let trusted = trusted(Some(owner), account)?;
        let Some((sid, rights)) = walk.untrusted(&trusted, refused) else {
            return Ok(());
        };
        let message = |label: &str| format!("grants {what} to {label}, rights {rights:#010x}");
        match trustee(sid) {
            (label, Some(star)) => Err(Untrusted::fixable(
                message(&label),
                group_help(path, &star),
                path,
                Some(&star),
            )),
            (label, None) => {
                let me = sid_text(&account.id);
                Err(Untrusted::breach(
                    message(&label),
                    null_dacl_help(path, me.trim_matches('`')),
                ))
            }
        }
    }

    /// Every trustee's effective rights on the object this ACL protects, in one pass: for each
    /// trustee, every deny entry ahead of a grant subtracted, and every inherited entry seen,
    /// because the DACL a security descriptor hands over already carries them materialized.
    ///
    /// **This is the answer `GetEffectiveRightsFromAclW` gives for each trustee, computed here
    /// instead, and the reason is the clock.** That call costs on the order of a millisecond per
    /// principal, and `rule:packaging/an-artifact-is-one-immutable-content-addressed-file`'s
    /// artifact cache checks its directory on every `nvs run`. The walk is orders of magnitude
    /// cheaper: the entries are evaluated in order, so a `DENY` removes the bits it names from
    /// anything a later `ALLOW` for the same trustee grants. An `INHERIT_ONLY` entry is skipped,
    /// because it describes what children get and not this object, and a generic bit is mapped to
    /// the file rights it stands for.
    ///
    /// Every error is on the refusing side. A deny entry for a group the trustee is in is not
    /// subtracted, so a grant it would cancel still counts. A conditional or object deny entry is
    /// skipped for the same reason. An entry of an allowing kind whose trustee this cannot read is
    /// folded into [`Walk::unknown`], and the caller treats it as another account's grant. Audit,
    /// alarm and label entries belong in a SACL and grant nothing.
    ///
    /// # Safety
    ///
    /// `dacl` is not null. It points to a valid ACL that stays in place and unchanged until this
    /// returns.
    #[expect(
        unsafe_code,
        reason = "the caller gives a valid ACL, so each entry `GetAce` returns is inside it. The \
                  mask is read once the entry's size has room for it, and the trustee only for the \
                  entry types that put a valid SID right after the mask"
    )]
    unsafe fn walk(dacl: *const ACL) -> Result<Walk, Untrusted> {
        let count = unsafe { (*dacl).AceCount };
        let mut walk = Walk {
            grants: Vec::with_capacity(usize::from(count)),
            unknown: None,
        };
        for index in 0..u32::from(count) {
            let mut ace: *mut core::ffi::c_void = std::ptr::null_mut();
            if unsafe { GetAce(dacl, index, &mut ace) } == 0 {
                return Err(Untrusted::Unreadable(format!(
                    "entry {index} of its DACL could not be read"
                )));
            }
            let header = unsafe { *ace.cast::<ACE_HEADER>() };
            if u32::from(header.AceFlags) & INHERIT_ONLY_ACE != 0 {
                continue;
            }
            if usize::from(header.AceSize) < size_of::<ACE_HEADER>() + size_of::<u32>() {
                return Err(Untrusted::Unreadable(format!(
                    "entry {index} of its DACL is shorter than an access mask"
                )));
            }
            // Every entry type puts its access mask right after the header, so the mask is read
            // through the one layout before the type is known.
            let entry = ace.cast::<ACCESS_ALLOWED_ACE>();
            let mask = specific(unsafe { (*entry).Mask });
            let kind = u32::from(header.AceType);
            let allow = match kind {
                ACCESS_ALLOWED_ACE_TYPE | ACCESS_ALLOWED_CALLBACK_ACE_TYPE => true,
                ACCESS_DENIED_ACE_TYPE => false,
                ACCESS_DENIED_OBJECT_ACE_TYPE
                | ACCESS_DENIED_CALLBACK_ACE_TYPE
                | ACCESS_DENIED_CALLBACK_OBJECT_ACE_TYPE
                | SYSTEM_AUDIT_ACE_TYPE
                | SYSTEM_ALARM_ACE_TYPE
                | SYSTEM_AUDIT_OBJECT_ACE_TYPE
                | SYSTEM_ALARM_OBJECT_ACE_TYPE
                | SYSTEM_AUDIT_CALLBACK_ACE_TYPE..=SYSTEM_ACCESS_FILTER_ACE_TYPE => continue,
                _ => {
                    let (_, rights) = walk.unknown.get_or_insert((kind, 0));
                    *rights |= mask;
                    continue;
                }
            };
            // A denied and a callback entry put the SID in the same place as an allowed one.
            // `addr_of!` rather than a reference: the SID runs past the end of the struct that
            // names its first word.
            let sid = unsafe { std::ptr::addr_of!((*entry).SidStart) }
                .cast::<core::ffi::c_void>()
                .cast_mut();
            let trustee = unsafe { copy_sid(sid) }?;
            let at = match walk
                .grants
                .iter()
                .position(|grant| grant.trustee == trustee)
            {
                Some(at) => at,
                None => {
                    walk.grants.push(Grant {
                        trustee,
                        allowed: 0,
                        denied: 0,
                    });
                    walk.grants.len() - 1
                }
            };
            let grant = &mut walk.grants[at];
            if allow {
                grant.allowed |= mask & !grant.denied;
            } else {
                grant.denied |= mask & !grant.allowed;
            }
        }
        Ok(walk)
    }

    /// A right mask with every generic bit replaced by the file rights it stands for.
    ///
    /// Most ways of writing an ACE map them when it is written, but nothing requires it, and a
    /// `GENERIC_WRITE` left unmapped would read as granting nothing at all — the one direction a
    /// trust check may not be wrong in.
    fn specific(mask: u32) -> u32 {
        let mut mapped = mask;
        if mask & GENERIC_ALL != 0 {
            mapped |= FILE_ALL_ACCESS;
        }
        if mask & GENERIC_WRITE != 0 {
            mapped |= FILE_GENERIC_WRITE;
        }
        if mask & GENERIC_READ != 0 {
            mapped |= FILE_GENERIC_READ;
        }
        mapped
    }

    /// This process's own user SID, copied out of its token.
    #[expect(
        unsafe_code,
        reason = "the two-call size-then-read shape `GetTokenInformation` requires, with the \
                  handle closed on both paths. A successful read wrote a `TOKEN_USER` at the \
                  front of the buffer, whose `u64` words have the alignment of its pointer, and \
                  its SID is in the same buffer and copied before that is dropped"
    )]
    fn token_user() -> Result<Sid, Untrusted> {
        let mut token: HANDLE = std::ptr::null_mut();
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return Err(Untrusted::Unreadable(
                "this process's own token could not be opened".to_string(),
            ));
        }
        // The first call is the size query and is expected to fail with a too-small buffer.
        let mut needed = 0u32;
        unsafe { GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut needed) };
        let mut buffer: Vec<u64> = vec![0; (needed as usize).div_ceil(size_of::<u64>())];
        let read = unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                buffer.as_mut_ptr().cast(),
                needed,
                &mut needed,
            )
        };
        unsafe { CloseHandle(token) };
        if read == 0 {
            return Err(Untrusted::Unreadable(
                "this process's own user could not be read out of its token".to_string(),
            ));
        }
        let user = unsafe { &*buffer.as_ptr().cast::<TOKEN_USER>() };
        unsafe { copy_sid(user.User.Sid) }
    }

    /// One of the SIDs every Windows installation defines, built rather than parsed so that a
    /// localized account name never enters the comparison.
    #[expect(
        unsafe_code,
        reason = "`CreateWellKnownSid` writes into a buffer this function owns, which has the \
                  documented maximum, and `len` says so"
    )]
    fn well_known(kind: WELL_KNOWN_SID_TYPE) -> Result<Sid, Untrusted> {
        let mut sid = Sid::EMPTY;
        let mut len = SECURITY_MAX_SID_SIZE;
        let built =
            unsafe { CreateWellKnownSid(kind, std::ptr::null_mut(), sid.as_mut_psid(), &mut len) };
        if built == 0 {
            return Err(Untrusted::Unreadable(
                "a well-known SID could not be built".to_string(),
            ));
        }
        Ok(sid)
    }

    /// The SID at `sid`, copied.
    ///
    /// # Errors
    ///
    /// [`Untrusted::Unreadable`] for one longer than Windows allows.
    ///
    /// # Safety
    ///
    /// `sid` points to a valid SID, which stays in place and unchanged until this returns.
    #[expect(
        unsafe_code,
        reason = "`GetLengthSid` gives the exact byte count of the valid SID the caller gives, and \
                  the copy is that many bytes into a buffer tested to have room for them"
    )]
    unsafe fn copy_sid(sid: PSID) -> Result<Sid, Untrusted> {
        let len = unsafe { GetLengthSid(sid) } as usize;
        let mut out = Sid::EMPTY;
        if len > size_of_val(&out.0) {
            return Err(Untrusted::Unreadable(
                "its security descriptor has a SID that is too long".to_string(),
            ));
        }
        unsafe {
            std::ptr::copy_nonoverlapping(sid.cast::<u8>(), out.as_mut_psid().cast::<u8>(), len)
        };
        Ok(out)
    }

    /// A SID as `S-1-5-…`, which is what a refusal names: the display name is localized and a
    /// rename does not change the SID.
    #[expect(
        unsafe_code,
        reason = "`ConvertSidToStringSidW` only reads the borrowed SID. It allocates the text with \
                  `LocalAlloc` and ends it with a null, so it is measured, copied and freed here"
    )]
    fn sid_text(sid: &Sid) -> String {
        let mut text: *mut u16 = std::ptr::null_mut();
        if unsafe { ConvertSidToStringSidW(as_psid(sid), &mut text) } == 0 {
            return "an account it could not name".to_string();
        }
        let mut len = 0;
        while unsafe { *text.add(len) } != 0 {
            len += 1;
        }
        let out = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, len) });
        unsafe { LocalFree(text.cast()) };
        format!("`{out}`")
    }

    /// This process's own user SID as SDDL writes it — [`super::owner_sid`]'s result.
    ///
    /// [`sid_text`] is the shared half and it brackets its result in backticks, because every other
    /// caller is writing a sentence for an operator. A security descriptor is not a sentence, so
    /// the brackets come off here rather than being made optional there.
    pub(super) fn owner_sid() -> Option<String> {
        let user = token_user().ok()?;
        let text = sid_text(&user);
        let bare = text.trim_matches('`');
        bare.starts_with("S-").then(|| bare.to_string())
    }

    /// Whether the user `sid` names is a member of `BUILTIN\Administrators`, directly or through a
    /// nested group. This is what the owner test asks about an owner that is not the judged
    /// account, `SYSTEM` or `Administrators`, and an administrator can take ownership of any file,
    /// so trusting one as owner gives nobody a new right.
    ///
    /// The groups are what `NetUserGetLocalGroups` lists with `LG_INCLUDE_INDIRECT`, so a domain
    /// account in a domain group that is a member counts. That call names each group, and
    /// `Administrators`'s name is localized, so the name compared is the one this machine gives
    /// the well-known SID. A SID that is not a user's, or any lookup that fails, answers `false`,
    /// so the check fails closed.
    ///
    /// Cost: two `LookupAccountSidW` and one `NetUserGetLocalGroups`, which may ask a domain
    /// controller. It runs only for a path whose owner none of the three cheap tests accepts, and
    /// only at boot and at reload.
    pub(super) fn in_administrators(sid: &Sid) -> bool {
        let Some((user, kind)) = account_name(sid) else {
            return false;
        };
        if kind != SidTypeUser {
            return false;
        }
        let Ok(administrators) = well_known(WinBuiltinAdministratorsSid) else {
            return false;
        };
        let Some((group, _)) = account_name(&administrators) else {
            return false;
        };
        let group = group.rsplit('\\').next().unwrap_or(&group).to_lowercase();
        local_groups(&user).is_some_and(|groups| groups.iter().any(|g| g.to_lowercase() == group))
    }

    /// The account `sid` names as `DOMAIN\name`, and what kind of account it is, or `None` when
    /// this machine cannot name it.
    #[expect(
        unsafe_code,
        reason = "the two-call size-then-read shape `LookupAccountSidW` requires, into buffers \
                  this function owns and sized as the first call said. It only reads the borrowed \
                  SID"
    )]
    fn account_name(sid: &Sid) -> Option<(String, SID_NAME_USE)> {
        let sid = as_psid(sid);
        let mut name_len = 0u32;
        let mut domain_len = 0u32;
        let mut kind: SID_NAME_USE = 0;
        // The first call is the size query and is expected to fail with a too-small buffer.
        unsafe {
            LookupAccountSidW(
                std::ptr::null(),
                sid,
                std::ptr::null_mut(),
                &mut name_len,
                std::ptr::null_mut(),
                &mut domain_len,
                &mut kind,
            )
        };
        if name_len == 0 {
            return None;
        }
        let mut name: Vec<u16> = vec![0; name_len as usize];
        let mut domain: Vec<u16> = vec![0; domain_len.max(1) as usize];
        domain_len = domain_len.max(1);
        let found = unsafe {
            LookupAccountSidW(
                std::ptr::null(),
                sid,
                name.as_mut_ptr(),
                &mut name_len,
                domain.as_mut_ptr(),
                &mut domain_len,
                &mut kind,
            )
        };
        if found == 0 {
            return None;
        }
        let name = String::from_utf16_lossy(&name[..name_len as usize]);
        let domain = String::from_utf16_lossy(&domain[..domain_len as usize]);
        let full = if domain.is_empty() {
            name
        } else {
            format!("{domain}\\{name}")
        };
        Some((full, kind))
    }

    /// The local groups `user` is a member of, directly or through another group, by name, or
    /// `None` when the call fails.
    #[expect(
        unsafe_code,
        reason = "`NetUserGetLocalGroups` allocates its result, which is read as the count of \
                  entries it reports and freed with `NetApiBufferFree` on every path"
    )]
    fn local_groups(user: &str) -> Option<Vec<String>> {
        let wide: Vec<u16> = user.encode_utf16().chain(std::iter::once(0)).collect();
        let mut buffer: *mut u8 = std::ptr::null_mut();
        let (mut read, mut total) = (0u32, 0u32);
        let status = unsafe {
            NetUserGetLocalGroups(
                std::ptr::null(),
                wide.as_ptr(),
                0,
                LG_INCLUDE_INDIRECT,
                &mut buffer,
                MAX_PREFERRED_LENGTH,
                &mut read,
                &mut total,
            )
        };
        if buffer.is_null() {
            return None;
        }
        let groups = (status == NERR_Success).then(|| {
            let entries = unsafe {
                std::slice::from_raw_parts(buffer.cast::<LOCALGROUP_USERS_INFO_0>(), read as usize)
            };
            entries
                .iter()
                .map(|entry| {
                    let text = entry.lgrui0_name;
                    let mut len = 0;
                    while unsafe { *text.add(len) } != 0 {
                        len += 1;
                    }
                    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, len) })
                })
                .collect()
        });
        unsafe { NetApiBufferFree(buffer.cast()) };
        groups
    }

    /// A SID buffer as the pointer every one of these calls takes. The calls only read it.
    fn as_psid(sid: &Sid) -> PSID {
        sid.0.as_ptr().cast::<core::ffi::c_void>().cast_mut()
    }

    #[cfg(test)]
    mod tests {
        use std::path::Path;

        use windows_sys::Win32::Foundation::LocalFree;
        use windows_sys::Win32::Security::Authorization::{
            ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
        };
        use windows_sys::Win32::Security::{
            GetSecurityDescriptorDacl, GetSecurityDescriptorOwner, PSECURITY_DESCRIPTOR,
        };

        use super::super::Account;
        use super::{
            WRITE_RIGHTS, account_name, copy_sid, examine, lookup, service_sid, sid_text,
            token_user,
        };

        /// An ordinary local user's SID, made up: no machine has to know it.
        const USER: &str = "S-1-5-21-1-2-3-1001";

        /// [`examine`]'s verdict on the descriptor `sddl` describes, built in memory, for the
        /// account `account` gives. `account` is handed the descriptor's owner, so a test can judge
        /// for the account that owns it.
        #[expect(
            unsafe_code,
            reason = "a descriptor `ConvertStringSecurityDescriptorToSecurityDescriptorW` \
                      allocated, read through two getters and freed once `examine` returned"
        )]
        fn verdict(sddl: &str, account: impl FnOnce(Account) -> Account) -> Result<(), String> {
            let wide: Vec<u16> = sddl.encode_utf16().chain(std::iter::once(0)).collect();
            let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
            let built = unsafe {
                ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    wide.as_ptr(),
                    SDDL_REVISION_1,
                    &mut descriptor,
                    std::ptr::null_mut(),
                )
            };
            assert_ne!(built, 0, "`{sddl}` is a descriptor");
            let mut owner = std::ptr::null_mut();
            let mut dacl = std::ptr::null_mut();
            let (mut present, mut defaulted) = (0, 0);
            unsafe {
                GetSecurityDescriptorOwner(descriptor, &mut owner, &mut defaulted);
                GetSecurityDescriptorDacl(descriptor, &mut present, &mut dacl, &mut defaulted);
            }
            let owners = Account {
                id: unsafe { copy_sid(owner) }.expect("the descriptor's owner"),
                name: Some("Blog".to_string()),
            };
            let path = Path::new(r"C:\ProgramData\novis\nvs.toml");
            let verdict = unsafe { examine(path, owner, dacl, &account(owners), WRITE_RIGHTS) }
                .map_err(|why| why.message().to_string());
            unsafe { LocalFree(descriptor) };
            verdict
        }

        /// A file an ordinary user owns passes for that user and fails for `LocalSystem`, with a
        /// message that names `LocalSystem`.
        #[test]
        fn a_users_file_passes_for_that_user_and_not_for_local_system() {
            let sddl = format!("O:{USER}D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FA;;;{USER})");
            verdict(&sddl, |owner| owner).expect("the owner's own file");
            let why = verdict(&sddl, |_| {
                Account::named("LocalSystem").expect("well known")
            })
            .expect_err("`LocalSystem` does not trust an ordinary user's file");
            assert!(
                why.contains("neither the account `LocalSystem` nor an administrator"),
                "{why}"
            );
        }

        /// A file `Administrators` owns passes for every account a service may run as.
        #[test]
        fn an_administrators_file_passes_for_a_user_and_for_local_system() {
            let sddl = "O:BAD:P(A;;FA;;;SY)(A;;FA;;;BA)";
            verdict(sddl, |owner| owner).expect("an ordinary user trusts administrators");
            verdict(sddl, |_| Account::named("SYSTEM").expect("well known"))
                .expect("so does `LocalSystem`");
        }

        /// The virtual account's SID is the one `sc showsid Shop` prints, whatever case the name
        /// is written in, and `Account::named` computes it without the service existing.
        #[test]
        fn a_service_accounts_sid_is_the_one_windows_computes() {
            let pinned = "`S-1-5-80-1634301681-1672949335-233545464-2934124745-3671813728`";
            assert_eq!(sid_text(&service_sid("Shop")), pinned);
            let account = Account::named(r"nt service\shop").expect("computed, never looked up");
            assert_eq!(sid_text(&account.id), pinned);
            assert_eq!(account.name(), Some(r"nt service\shop"));
        }

        /// This process's own account, looked up by the name Windows gives its SID, is the same
        /// SID word for word. A word past the SID's end that is not zero would make the two differ.
        #[test]
        fn an_account_looked_up_by_its_name_has_the_sid_of_the_token() {
            let me = token_user().expect("this process's own token");
            let (name, _) = account_name(&me).expect("the account this test runs as has a name");
            assert_eq!(lookup(&name), Ok(me), "{name}");
        }

        /// The ways to write `LocalSystem` all give `S-1-5-18`, and a name no machine has is an
        /// error that names it.
        #[test]
        fn local_system_is_well_known_and_an_unknown_name_is_an_error() {
            for name in ["LocalSystem", "system", r"NT AUTHORITY\SYSTEM"] {
                let account = Account::named(name).expect("well known");
                assert_eq!(sid_text(&account.id), "`S-1-5-18`", "{name}");
            }
            let why = Account::named("no-such-account-anywhere").expect_err("nobody has it");
            assert!(why.contains("`no-such-account-anywhere`"), "{why}");
        }

        /// `NT SERVICE\TrustedInstaller`, which owns the system's own files.
        const TRUSTED_INSTALLER: &str =
            "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";

        /// A write entry for any trustee outside the trusted list is a breach that names its SID:
        /// a made-up user no machine knows, `INTERACTIVE` and `Account Operators` alike.
        #[test]
        fn a_write_entry_for_any_other_trustee_is_a_breach_that_names_its_sid() {
            for other in ["S-1-5-21-9-9-9-2002", "S-1-5-4", "S-1-5-32-548"] {
                let sddl = format!("O:BAD:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FW;;;{other})");
                let why = verdict(&sddl, |owner| owner).expect_err("another account may write");
                assert!(
                    why.starts_with("grants write access to ")
                        && why.contains(&format!("`*{other}`")),
                    "{why}"
                );
            }
        }

        /// The owner, the judged account, `SYSTEM`, `Administrators`, `TrustedInstaller`,
        /// `OWNER RIGHTS` and `CREATOR OWNER` may all hold full control.
        #[test]
        fn full_control_for_every_trusted_trustee_passes() {
            let sddl = format!(
                "O:{USER}D:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FA;;;{USER})(A;;FA;;;OW)(A;;FA;;;CO)\
                 (A;;FA;;;{TRUSTED_INSTALLER})"
            );
            verdict(&sddl, |owner| owner).expect("the owner judges its own file");
            let service = "O:BAD:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;FA;;;LS)";
            verdict(service, |_| {
                Account::named("LocalService").expect("well known")
            })
            .expect("a folder granted to the account it is judged for");
            verdict(service, |owner| owner)
                .expect_err("the same folder, judged for another account");
        }

        /// A deny entry ahead of a grant for the same trustee cancels it. A deny entry after the
        /// grant does not, because Windows stops at the grant.
        #[test]
        fn only_a_deny_entry_ahead_of_the_grant_cancels_it() {
            let other = "S-1-5-4";
            let ahead = format!("O:BAD:P(A;;FA;;;BA)(D;;FA;;;{other})(A;;FA;;;{other})");
            verdict(&ahead, |owner| owner).expect("the deny comes first");
            let behind = format!("O:BAD:P(A;;FA;;;BA)(A;;FA;;;{other})(D;;FA;;;{other})");
            verdict(&behind, |owner| owner).expect_err("the grant comes first");
        }

        /// An allowing entry of a kind the walk cannot read counts as another account's grant.
        #[test]
        fn an_entry_of_an_unknown_kind_counts_as_a_grant() {
            let sddl = "O:BAD:P(A;;FA;;;BA)(OA;;FA;00000000-0000-0000-0000-000000000001;;WD)";
            let why = verdict(sddl, |owner| owner).expect_err("an object entry allows");
            assert!(why.contains("type 5"), "{why}");
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::path::Path;

    use super::platform::{Stat, judged, judged_link_holder, read_only_mount};
    use super::{Account, Untrusted};

    /// The account a container runs as, and the host account whose checkout it mounts.
    const SERVER: u32 = 65532;
    const HOST: u32 = 1000;

    /// [`SERVER`] as the account this process runs as.
    fn server() -> Account {
        Account {
            id: SERVER,
            name: None,
        }
    }

    /// A file uid 1000 owns passes for uid 1000 and fails for any other uid, and the refusal
    /// names the account the check was for.
    #[test]
    fn a_file_passes_for_its_owner_and_not_for_another_named_account() {
        let stat = Stat {
            owner: HOST,
            gid: HOST,
            mode: 0o644,
        };
        let host = Account::named("1000").expect("a number is a uid");
        judged(config(), &stat, &host, || false).expect("the owner's own file");
        let other = Account::named("1001").expect("a number is a uid");
        let why = judged(config(), &stat, &other, || false).expect_err("another account's file");
        assert!(
            why.message()
                .contains("neither the account `1001` (uid 1001) nor root"),
            "{why:?}"
        );
        let help = why.help().expect("a breach carries its repair");
        assert!(
            help.contains("The account `1001` (uid 1001) may own it instead"),
            "{help}"
        );
    }

    /// `root` is in every password database, and a name nobody has is an error that names it.
    #[cfg_attr(
        miri,
        ignore = "`getpwnam_r` reads the password database, which Miri cannot"
    )]
    #[test]
    fn a_name_is_looked_up_and_an_unknown_one_is_an_error() {
        assert_eq!(Account::named("root").expect("root exists").id, 0);
        let why = Account::named("no-such-account-anywhere").expect_err("nobody has it");
        assert!(why.contains("`no-such-account-anywhere`"), "{why}");
    }

    /// The path every verdict here is about. Nothing reads it: the verdict only names it.
    fn config() -> &'static Path {
        Path::new("/etc/novis/nvs.toml")
    }

    /// A file another account owns passes on a read-only mount, and the same file on a writable
    /// mount is a breach that names the owner. Mounting a file system needs root, so the mount's
    /// answer is handed to the verdict here, and the Docker smoke test's `:ro` mount asks the
    /// real `statvfs`.
    #[test]
    fn another_accounts_file_passes_on_a_read_only_mount_and_not_on_a_writable_one() {
        let stat = Stat {
            owner: HOST,
            gid: HOST,
            mode: 0o644,
        };
        judged(config(), &stat, &server(), || true)
            .expect("nobody on this host can write through the mount");
        let why = judged(config(), &stat, &server(), || false)
            .expect_err("the owner can rewrite this file");
        assert!(
            matches!(&why, Untrusted::Breach { message, .. } if message.contains("uid 1000")),
            "the refusal names the owner: {why:?}"
        );
        let help = why.help().expect("a breach carries its repair");
        assert!(
            help.contains("`sudo chown root /etc/novis/nvs.toml`")
                && help.contains("`sudo chown 65532 /etc/novis/nvs.toml`"),
            "the repair is the `chown` to root or to this account, with the path: {help}"
        );
    }

    /// A writable mode is repaired by `chmod go-w` on the named path, with `sudo` only where
    /// another account owns it.
    #[test]
    fn a_writable_mode_is_repaired_by_chmod_with_sudo_only_for_another_owner() {
        let mine = Stat {
            owner: SERVER,
            gid: SERVER,
            mode: 0o664,
        };
        let why = judged(config(), &mine, &server(), || false).expect_err("the group may write");
        assert_eq!(why.help(), Some("run `chmod go-w /etc/novis/nvs.toml`."));
        let roots = Stat { owner: 0, ..mine };
        let why = judged(config(), &roots, &server(), || false).expect_err("the group may write");
        assert_eq!(
            why.help(),
            Some("run `sudo chmod go-w /etc/novis/nvs.toml`.")
        );
    }

    /// A path with a space or a quote in it is quoted, so the printed command runs as printed.
    #[test]
    fn a_path_a_shell_would_split_is_quoted_in_the_repair() {
        let stat = Stat {
            owner: SERVER,
            gid: SERVER,
            mode: 0o666,
        };
        let why = judged(Path::new("/srv/my app/it's.toml"), &stat, &server(), || {
            false
        })
        .expect_err("the world may write");
        assert_eq!(
            why.help(),
            Some(r"run `chmod go-w '/srv/my app/it'\''s.toml'`.")
        );
    }

    /// The waiver covers the owner alone. A group- or world-writable mode on a read-only mount is
    /// still a breach, and a file this account owns never asks the mount at all.
    #[test]
    fn a_writable_mode_on_a_read_only_mount_is_still_a_breach() {
        for (mode, who) in [
            (0o664, "group-writable"),
            (0o646, "world-writable"),
            (0o777, "group- and world-writable"),
        ] {
            let stat = Stat {
                owner: HOST,
                gid: HOST,
                mode,
            };
            let why = judged(config(), &stat, &server(), || true)
                .expect_err("the mode says others may write");
            assert!(
                why.message().contains(who),
                "mode {mode:o} on a read-only mount: {why:?}"
            );
        }
        let mine = Stat {
            owner: SERVER,
            gid: SERVER,
            mode: 0o600,
        };
        judged(config(), &mine, &server(), || {
            panic!("the mount is asked only of another account's file")
        })
        .expect("this account's own private file");
    }

    /// A ConfigMap volume's directory, `0777 root:root` on a read-only mount, passes as the holder
    /// of a link. The same mode on a writable mount is a breach, and so is another account's
    /// `0777` directory on a read-only mount.
    #[test]
    fn a_root_owned_link_holder_on_a_read_only_mount_skips_the_mode_test() {
        let volume = Stat {
            owner: 0,
            gid: 0,
            mode: 0o777,
        };
        let dir = Path::new("/etc/novis");
        judged_link_holder(dir, &volume, &server(), || true)
            .expect("the kubelet's ConfigMap volume");
        let why = judged_link_holder(dir, &volume, &server(), || false)
            .expect_err("anyone on this host could swap the link");
        assert!(
            why.message().contains("group- and world-writable"),
            "{why:?}"
        );
        let hosts = Stat {
            owner: HOST,
            ..volume
        };
        let why = judged_link_holder(dir, &hosts, &server(), || true)
            .expect_err("the waiver is root's alone");
        assert!(why.message().contains("mode 0777"), "{why:?}");
        judged(dir, &volume, &server(), || true)
            .expect_err("the file's own directory keeps the mode test");
    }

    /// A scratch directory under `target/` is on a writable file system, and a path that is not
    /// there cannot be asked, so neither is waived.
    #[test]
    fn a_writable_file_system_and_a_missing_path_are_not_read_only() {
        let dir = nvs_repo::scratch_private("trust-read-only-mount");
        assert!(!read_only_mount(&dir), "a scratch directory is writable");
        assert!(!read_only_mount(&dir.join("not-there")));
    }
}
