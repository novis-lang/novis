//! Fully-qualified names: `Foo`, `App\Models\User`, `Core\Str`.

use std::fmt;

/// A fully-qualified, backslash-separated name with no leading backslash.
///
/// Every [`crate::symbol::Symbol`] is keyed by one of these rather than by the
/// short name a declaration was written with, so a class declared inside
/// `namespace App\Models;` and one declared inside `namespace App\Http;` never
/// collide even when both are named `User`.
///
/// Comparison is **case-sensitive**, deliberately: PHP resolves a class or
/// namespace segment case-insensitively, which is what lets a name work on one
/// machine and not another. This is a decided property, not a gap —
/// `rule:classes/names-resolve-case-sensitively` states it, and
/// `rule:programs/autoload` already relies on it to keep an autoloaded file's on-disk name exact.
/// Do not "fix" it back toward PHP.
///
/// **A walk borrows its names, and the type stays a list of owned segments.**
/// [`crate::find_in_ancestors`] and the checker's walks over classes compare
/// borrowed names and clone none. **Declined:** an interned name type, and
/// checking files on several threads. Each is a change across four crates
/// with no measured program behind it.
///
/// **Every constructor sizes the list and each segment exactly**, as a clone
/// does, so a name holds the same bytes as its clone. The language server's
/// class graph is either built fresh or cloned from the one it kept, and which
/// of the two an analysis holds depends on which analysis ran first.
/// `rule:programs/memory-comes-back-to-its-baseline` compares the live heap to
/// the byte, and a list collected from a split held four slots for one
/// segment: 2280 bytes more for the exception tree's names. It is also less
/// work, since no list grows.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct QName {
    segments: Vec<String>,
}

impl QName {
    /// Parses raw source text into its segments.
    ///
    /// Nothing arrives here with a leading separator, so nothing strips one.
    /// The parser refuses that spelling
    /// (`rule:statements/a-leading-separator-does-not-parse`,
    /// `E0240`) and, on the recovery path where it reports and keeps going,
    /// leaves it outside the [`nvs_syntax::ast::Name`]'s span — so a name's
    /// text is the name. Every other caller builds from a string this compiler
    /// wrote, and none of those carries one either.
    ///
    /// # Panics
    ///
    /// Panics if `text` is empty, which would indicate a bug in the caller —
    /// every [`nvs_syntax::ast::Name`] span covers at least one identifier
    /// character.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let segments = split(text);
        assert!(
            !segments.is_empty(),
            "a name must have at least one segment"
        );
        Self { segments }
    }

    /// Builds a name by appending one short (unqualified) segment onto a
    /// namespace path — the shape every declaration site produces, since
    /// [`nvs_syntax::ast::Name`] at a declaration is never itself qualified.
    #[must_use]
    pub fn join(namespace: &[String], short_name: &str) -> Self {
        let mut segments = Vec::with_capacity(namespace.len() + 1);
        segments.extend_from_slice(namespace);
        segments.push(short_name.to_owned());
        Self { segments }
    }

    /// Builds a name directly from already-split segments — for a resolver
    /// that has computed the segments itself (e.g. an import's target with a
    /// qualified remainder appended) rather than starting from raw source
    /// text.
    ///
    /// # Panics
    ///
    /// Panics if `segments` is empty, same as [`Self::parse`].
    #[must_use]
    pub fn from_segments(segments: Vec<String>) -> Self {
        assert!(
            !segments.is_empty(),
            "a name must have at least one segment"
        );
        Self { segments }
    }

    /// The class a string literal under `as class<T>` names
    /// (`rule:types/class-reference`): its cooked text read as the class's
    /// whole name, so no `namespace` and no `use` applies to it. `None` when
    /// the text is not a name at all — empty, a leading or trailing `\`, two
    /// separators in a row, or a segment that is not an identifier.
    ///
    /// The harvest that loads the class ([`crate::requires`]) and the checker
    /// that decides the conversion both read the literal through this, so the
    /// file loaded and the class checked are always the same one.
    #[must_use]
    pub fn from_literal(text: &str) -> Option<Self> {
        let is_identifier = |segment: &str| {
            let mut chars = segment.chars();
            chars
                .next()
                .is_some_and(|first| first == '_' || first.is_alphabetic())
                && chars.all(|c| c == '_' || c.is_alphanumeric())
        };
        let segments = split(text);
        segments
            .iter()
            .all(|segment| is_identifier(segment))
            .then_some(Self { segments })
    }

    /// The key of an enum declared in `owner`'s body (`rule:enums/class-scoped-enum`):
    /// the owner's path with `::Name` on its last segment, which is also the name a
    /// program sees, `Shop\Order::Status`. No written name resolves to a segment
    /// holding `::`, so the key never equals the namespace path `Shop\Order\Status`,
    /// which is a class `Status` in namespace `Shop\Order`.
    #[must_use]
    pub fn member(owner: &Self, name: &str) -> Self {
        let (last, path) = owner
            .segments
            .split_last()
            .expect("a QName always has at least one segment");
        let mut segments = Vec::with_capacity(owner.segments.len());
        segments.extend_from_slice(path);
        segments.push([last.as_str(), "::", name].concat());
        Self { segments }
    }

    /// The owner and the member name of a key [`Self::member`] built, or `None`
    /// for a name declared at file scope.
    #[must_use]
    pub fn as_member(&self) -> Option<(Self, &str)> {
        let last = self.short_name();
        let at = last.find("::")?;
        let path = &self.segments[..self.segments.len() - 1];
        Some((Self::join(path, &last[..at]), &last[at + 2..]))
    }

    /// The path's segments, root to leaf.
    #[must_use]
    pub fn segments(&self) -> &[String] {
        &self.segments
    }

    /// The path's segments, root to leaf, moved out of the name with no copy.
    #[must_use]
    pub fn into_segments(self) -> Vec<String> {
        self.segments
    }

    /// The last segment — the name a bare, unqualified reference resolves
    /// under once imported.
    #[must_use]
    pub fn short_name(&self) -> &str {
        self.segments
            .last()
            .expect("a QName always has at least one segment")
    }

    /// Whether this name's root segment is `Core`, Novis's reserved namespace
    /// for built-ins (`rule:core-api/reserved-namespace`).
    ///
    /// `Core`'s own classes are not declarations `nvs-hir` can see — they
    /// live in `nvs-stdlib`, which this crate does not depend on — so a `use`
    /// importing one and a link to one are checked against the
    /// [`crate::CoreRoster`] the caller passes.
    #[must_use]
    pub fn is_core(&self) -> bool {
        self.segments
            .first()
            .is_some_and(|s| s.eq_ignore_ascii_case("Core"))
    }

    /// Whether this name is one of the handful of global, reserved
    /// interfaces the compiler itself knows about — the same "trusted to
    /// exist, never declared in source" treatment [`Self::is_core`] gives
    /// `Core`. [`crate::interfaces::RESERVED`] is the roster and the one
    /// place a new entry is added.
    #[must_use]
    pub fn is_reserved_global_interface(&self) -> bool {
        self.segments.len() == 1 && crate::interfaces::is_reserved_interface(&self.segments[0])
    }

    /// Whether this name is one of the global exception classes
    /// [`crate::errors::TREE`] declares — trusted to exist without a source
    /// declaration the same way [`Self::is_core`] trusts `Core`, since none
    /// of them has a spelling Novis could declare (see that module's docs).
    /// Kept separate from [`Self::is_reserved_global_interface`]: these are
    /// ordinary classes reached via `extends`/`new`, not interfaces reached
    /// via `implements`.
    ///
    /// PHP's `Exception` and `Error` are deliberately *not* among them.
    ///
    /// [`crate::errors::TREE`]'s one namespaced row, `Core\Test\Failure`, is
    /// deliberately not answered here: it is trusted to exist through
    /// [`Self::is_core`] instead, which every caller of this predicate already
    /// tests beside it.
    #[must_use]
    pub fn is_reserved_global_class(&self) -> bool {
        self.segments.len() == 1 && crate::errors::is_exception_class(&self.segments[0])
    }
}

/// `text` split on `\`, in a list as long as its segments: a collected split
/// starts at four slots, where its clone has one per segment.
fn split(text: &str) -> Vec<String> {
    let mut segments = Vec::with_capacity(text.bytes().filter(|&b| b == b'\\').count() + 1);
    segments.extend(text.split('\\').map(str::to_owned));
    segments
}

impl fmt::Display for QName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.segments.join("\\"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_splits_on_backslash() {
        let q = QName::parse("App\\Models\\User");
        assert_eq!(q.segments(), ["App", "Models", "User"]);
        assert_eq!(q.short_name(), "User");
    }

    #[test]
    fn join_appends_a_short_name_to_a_namespace() {
        let ns = vec!["App".to_owned(), "Models".to_owned()];
        let q = QName::join(&ns, "User");
        assert_eq!(q, QName::parse("App\\Models\\User"));
    }

    #[test]
    fn join_onto_the_global_namespace_is_just_the_short_name() {
        let q = QName::join(&[], "Foo");
        assert_eq!(q, QName::parse("Foo"));
    }

    #[test]
    fn display_joins_segments_with_backslashes() {
        assert_eq!(QName::parse("App\\User").to_string(), "App\\User");
    }

    #[test]
    fn a_member_key_is_not_the_namespace_path_and_reads_back() {
        let owner = QName::parse("Shop\\Order");
        let key = QName::member(&owner, "Status");
        assert_eq!(key.to_string(), "Shop\\Order::Status");
        assert_ne!(key, QName::parse("Shop\\Order\\Status"));
        assert_eq!(key.as_member(), Some((owner, "Status")));
        assert_eq!(QName::parse("Shop\\Order").as_member(), None);
    }

    /// Whether `name`'s list and every segment are as long as they hold, which is what a clone
    /// allocates.
    fn exact(name: &QName) -> bool {
        name.segments.capacity() == name.segments.len()
            && name.segments.iter().all(|s| s.capacity() == s.len())
    }

    #[test]
    fn every_constructor_sizes_a_name_as_its_clone_is() {
        let owner = QName::parse("Shop\\Order");
        let key = QName::member(&owner, "Status");
        let built = [
            QName::parse("Throwable"),
            QName::parse("Core\\Test\\Failure"),
            QName::parse("A\\B\\C\\D\\E\\F"),
            QName::join(&["App".to_owned()], "User"),
            QName::join(&[], "Foo"),
            QName::from_literal("Shop\\Order").expect("a class name"),
            key.as_member().expect("a member key").0,
            key,
        ];
        for name in &built {
            assert!(exact(name), "{name} holds more room than its clone");
            assert!(exact(&name.clone()), "{name}'s clone is exact");
        }
    }

    #[test]
    fn is_core_matches_case_insensitively_on_the_root_segment_only() {
        assert!(QName::parse("Core\\Str").is_core());
        assert!(QName::parse("core\\Str").is_core());
        assert!(!QName::parse("App\\Core").is_core());
    }

    #[test]
    fn is_reserved_global_interface_recognizes_every_rostered_name() {
        assert!(QName::parse("Comparable").is_reserved_global_interface());
        assert!(QName::parse("Stringable").is_reserved_global_interface());
        assert!(QName::parse("Iterable").is_reserved_global_interface());
        assert!(QName::parse("Iterator").is_reserved_global_interface());
        assert!(QName::parse("PropertyObserver").is_reserved_global_interface());
        assert!(QName::parse("PropertyGuard").is_reserved_global_interface());
        assert!(QName::parse("LateInit").is_reserved_global_interface());
        assert!(QName::parse("Parses").is_reserved_global_interface());
        assert!(!QName::parse("Countable").is_reserved_global_interface());
        assert!(!QName::parse("App\\Comparable").is_reserved_global_interface());
    }

    #[test]
    fn is_reserved_global_class_recognizes_the_exception_tree_and_nothing_else() {
        assert!(QName::parse("Throwable").is_reserved_global_class());
        assert!(QName::parse("LogicError").is_reserved_global_class());
        assert!(QName::parse("TimeoutError").is_reserved_global_class());
        assert!(!QName::parse("Exception").is_reserved_global_class());
        assert!(!QName::parse("Error").is_reserved_global_class());
        assert!(!QName::parse("Comparable").is_reserved_global_class());
        assert!(!QName::parse("App\\LogicError").is_reserved_global_class());
    }
}
