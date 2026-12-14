//! Fully-qualified names: `Foo`, `App\Models\User`, `Core\Str`.

use std::fmt;
use std::sync::Arc;

use rustc_hash::FxHashSet;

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
/// **A name is one shared string.** It holds the whole name, `App\Shop\Cart`,
/// in one `Arc<str>` and nothing else, so a clone is one reference-count
/// increment and [`fmt::Display`] writes the string as it is. A segment is a
/// slice found by searching for `\`, which a name of a few segments makes
/// cheaper than any stored offset. Equality and hashing are on the text, which
/// is equality on the segments, since no segment contains `\`. **Cost:** none
/// in memory, since one allocation of exactly the name's bytes replaces a list
/// and one string per segment; a segment walk is a scan of a short string.
///
/// A name holds the same bytes whether it was built or cloned, which
/// `rule:programs/memory-comes-back-to-its-baseline` needs: the language
/// server's class graph is either built fresh or cloned from the one it kept.
///
/// **Declined:** interning every name in one table for the whole process. The
/// language server would grow it with every name it ever saw. The declared
/// names of the language server's walks share one copy through
/// [`DeclaredNames`], a table each walk's parse cache owns and empties of
/// every name nothing else holds.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct QName {
    text: Arc<str>,
}

impl QName {
    /// The name read from raw source text, `App\Models\User`.
    ///
    /// Nothing arrives here with a leading separator, so nothing strips one.
    /// The parser refuses that spelling
    /// (`rule:statements/a-leading-separator-does-not-parse`,
    /// `E0240`) and, on the recovery path where it reports and keeps going,
    /// leaves it outside the [`nvs_syntax::ast::Name`]'s span — so a name's
    /// text is the name. Every other caller builds from a string this compiler
    /// wrote, and none of those carries one either.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        Self {
            text: Arc::from(text),
        }
    }

    /// Builds a name by appending one short (unqualified) segment onto a
    /// namespace path — the shape every declaration site produces, since
    /// [`nvs_syntax::ast::Name`] at a declaration is never itself qualified.
    #[must_use]
    pub fn join(namespace: &[String], short_name: &str) -> Self {
        let parts = namespace
            .iter()
            .flat_map(|segment| [segment.as_str(), "\\"])
            .chain([short_name]);
        Self {
            text: shared_concat(parts),
        }
    }

    /// Builds a name directly from already-split segments — for a resolver
    /// that has computed the segments itself (e.g. an import's target with a
    /// qualified remainder appended) rather than starting from raw source
    /// text.
    ///
    /// # Panics
    ///
    /// Panics if `segments` is empty, since a name has at least one segment.
    #[must_use]
    pub fn from_segments(segments: Vec<String>) -> Self {
        let (short, namespace) = segments
            .split_last()
            .expect("a name must have at least one segment");
        Self::join(namespace, short)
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
        text.split('\\')
            .all(is_identifier)
            .then(|| Self::parse(text))
    }

    /// The key of an enum declared in `owner`'s body (`rule:enums/class-scoped-enum`):
    /// the owner's path with `::Name` on its last segment, which is also the name a
    /// program sees, `Shop\Order::Status`. No written name resolves to a segment
    /// holding `::`, so the key never equals the namespace path `Shop\Order\Status`,
    /// which is a class `Status` in namespace `Shop\Order`.
    #[must_use]
    pub fn member(owner: &Self, name: &str) -> Self {
        Self {
            text: shared_concat([owner.as_str(), "::", name].into_iter()),
        }
    }

    /// The text `Shop\Cart::total` of member `name` of this class, in one
    /// allocation of exactly its length. `format!("{owner}::{name}")` starts
    /// with no room and grows its buffer twice.
    #[must_use]
    pub fn member_text(&self, name: &str) -> String {
        [self.as_str(), "::", name].concat()
    }

    /// [`Self::member_text`] as a shared string, in one allocation of exactly its
    /// length, for a reader that keeps the text and hands it on with no copy.
    #[must_use]
    pub fn member_shared(&self, name: &str) -> Arc<str> {
        shared_concat([self.as_str(), "::", name].into_iter())
    }

    /// The owner and the member name of a key [`Self::member`] built, or `None`
    /// for a name declared at file scope.
    #[must_use]
    pub fn as_member(&self) -> Option<(Self, &str)> {
        let last = self.text.rfind('\\').map_or(0, |at| at + 1);
        let at = last + self.text[last..].find("::")?;
        Some((Self::parse(&self.text[..at]), &self.text[at + 2..]))
    }

    /// The whole name, `App\Models\User`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The whole name as the shared string the name holds, so a reader that
    /// keeps the text takes one reference-count increment and no copy.
    #[must_use]
    pub fn shared(&self) -> Arc<str> {
        Arc::clone(&self.text)
    }

    /// The path's segments, root to leaf, as slices of the name.
    pub fn segments(&self) -> std::str::Split<'_, char> {
        self.text.split('\\')
    }

    /// How many segments the path has: 1 for `Foo`, 3 for `App\Models\User`.
    #[must_use]
    pub fn segment_count(&self) -> usize {
        self.text.bytes().filter(|&b| b == b'\\').count() + 1
    }

    /// The path's segments, root to leaf, each copied into its own string.
    #[must_use]
    pub fn into_segments(self) -> Vec<String> {
        self.segments().map(str::to_owned).collect()
    }

    /// `text`'s segments, each copied into its own string, with no name built:
    /// `["App", "Models"]` for `App\Models`.
    #[must_use]
    pub fn split_segments(text: &str) -> Vec<String> {
        text.split('\\').map(str::to_owned).collect()
    }

    /// The name `short_name` would have in this name's namespace:
    /// `App\Models\Post` for `App\Models\User` and `Post`.
    #[must_use]
    pub fn sibling(&self, short_name: &str) -> Self {
        let namespace = self.text.rfind('\\').map_or("", |at| &self.text[..=at]);
        Self {
            text: Arc::from([namespace, short_name].concat()),
        }
    }

    /// The last segment — the name a bare, unqualified reference resolves
    /// under once imported.
    #[must_use]
    pub fn short_name(&self) -> &str {
        self.text
            .rfind('\\')
            .map_or(&self.text, |at| &self.text[at + 1..])
    }

    /// Every segment but the last, `App\Models` for `App\Models\User`, and the
    /// empty string for a global name.
    #[must_use]
    pub fn namespace(&self) -> &str {
        self.text.rfind('\\').map_or("", |at| &self.text[..at])
    }

    /// Whether `namespace`'s segments start this name, as a list of segments
    /// would: `App\Models\User` is under `App` and `App\Models`, and not under
    /// `Ap`. The empty namespace starts every name.
    #[must_use]
    pub fn is_under(&self, namespace: &str) -> bool {
        namespace.is_empty()
            || self
                .text
                .strip_prefix(namespace)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
    }

    /// The first segment, `App` for `App\Models\User`.
    #[must_use]
    pub fn root(&self) -> &str {
        self.text
            .find('\\')
            .map_or(&self.text, |at| &self.text[..at])
    }

    /// Whether the name has one segment and no namespace.
    #[must_use]
    pub fn is_global(&self) -> bool {
        !self.text.contains('\\')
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
        Self::text_is_core(&self.text)
    }

    /// [`Self::is_core`] of a name's text, so a caller that would drop a
    /// `Core` name builds none.
    #[must_use]
    pub fn text_is_core(text: &str) -> bool {
        text.split('\\')
            .next()
            .is_some_and(|root| root.eq_ignore_ascii_case("Core"))
    }

    /// Whether this name is one of the handful of global, reserved
    /// interfaces the compiler itself knows about — the same "trusted to
    /// exist, never declared in source" treatment [`Self::is_core`] gives
    /// `Core`. [`crate::interfaces::RESERVED`] is the roster and the one
    /// place a new entry is added.
    #[must_use]
    pub fn is_reserved_global_interface(&self) -> bool {
        self.is_global() && crate::interfaces::is_reserved_interface(&self.text)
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
        self.is_global() && crate::errors::is_exception_class(&self.text)
    }

    /// Orders two names segment by segment, so `A\B` sorts before `AB`, as a
    /// list of segments does.
    #[must_use]
    pub fn cmp_segments(&self, other: &Self) -> std::cmp::Ordering {
        self.segments().cmp(other.segments())
    }
}

impl fmt::Display for QName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

/// A map keyed by `QName` is looked up by the name's text. The derived `Hash`
/// and `Eq` read the one `text` field, so they agree with `str`'s.
impl std::borrow::Borrow<str> for QName {
    fn borrow(&self) -> &str {
        &self.text
    }
}

/// The names the walks over one parse cache declared, so a walk that declares
/// a name an earlier walk declared takes the same shared text.
///
/// The language server keeps the checked output of each file between checks,
/// and an output holds the names its check looked up. A cached output so keeps
/// the names of the walk that checked it, and a file checked again keeps the
/// current walk's. With a copy per walk, how many copies of one name stay
/// alive depends on which check last walked each file, and so the live heap at
/// rest did too (`rule:programs/memory-comes-back-to-its-baseline`). With one
/// copy it does not.
///
/// [`rest`](Self::rest) frees every name nothing else holds, so the table is as
/// large as the names in use, never the names ever seen. **Cost:** one entry per
/// declared name alive, and one hash lookup per declaration. A name declared
/// again is not allocated again, so a walk allocates less than without it.
#[derive(Debug, Default)]
pub struct DeclaredNames {
    names: FxHashSet<QName>,
}

impl DeclaredNames {
    /// [`QName::join`] of `namespace` and `short_name`, as the table already
    /// has it, or made and kept.
    pub fn join(&mut self, namespace: &[String], short_name: &str) -> QName {
        let parts = namespace
            .iter()
            .flat_map(|segment| [segment.as_str(), "\\"])
            .chain([short_name]);
        with_joined(parts, |text| {
            if let Some(name) = self.names.get(text) {
                return name.clone();
            }
            let name = QName {
                text: Arc::from(text),
            };
            self.names.insert(name.clone());
            name
        })
    }

    /// Frees each name that only this table holds, and the room they leave.
    /// The language server calls it when it rests, so the table at rest
    /// contains exactly the names something else still holds.
    pub fn rest(&mut self) {
        self.names.retain(|name| Arc::strong_count(&name.text) > 1);
        self.names.shrink_to_fit();
    }

    /// How many names the table has.
    #[must_use]
    pub fn len(&self) -> usize {
        self.names.len()
    }

    /// Whether the table has no name.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
}

/// The longest text [`with_joined`] joins on the stack.
const STACK_NAME: usize = 256;

/// `parts` joined into one shared string with one allocation.
fn shared_concat<'a>(parts: impl Iterator<Item = &'a str> + Clone) -> Arc<str> {
    with_joined(parts, |text| Arc::from(text))
}

/// Calls `f` with `parts` joined, `Shop\Cart::total` from `["Shop\Cart",
/// "::", "total"]`, and returns what it returns. Text of up to 256 bytes is
/// joined in a stack buffer, so a caller that only looks the text up
/// allocates nothing, and one that keeps it allocates once. A `String` turned
/// into an `Arc<str>` would be copied into a second allocation.
pub fn with_joined<'a, R>(
    parts: impl Iterator<Item = &'a str> + Clone,
    f: impl FnOnce(&str) -> R,
) -> R {
    let len: usize = parts.clone().map(str::len).sum();
    if len > STACK_NAME {
        return f(&parts.collect::<String>());
    }
    let mut buf = [0u8; STACK_NAME];
    let mut at = 0;
    for part in parts {
        buf[at..at + part.len()].copy_from_slice(part.as_bytes());
        at += part.len();
    }
    f(std::str::from_utf8(&buf[..at]).expect("joined text is UTF-8"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_declared_again_shares_the_first_copy_until_the_table_rests() {
        let mut names = DeclaredNames::default();
        let namespace = ["Shop".to_owned()];
        let first = names.join(&namespace, "Cart");
        let again = names.join(&namespace, "Cart");
        assert_eq!(first, QName::parse("Shop\\Cart"));
        assert!(Arc::ptr_eq(&first.text, &again.text));
        let other = names.join(&namespace, "Order");
        drop(other);
        names.rest();
        assert_eq!(names.len(), 1, "only the name still held is kept");
        drop((first, again));
        names.rest();
        assert!(names.is_empty());
    }

    #[test]
    fn parse_splits_on_backslash() {
        let q = QName::parse("App\\Models\\User");
        assert!(q.segments().eq(["App", "Models", "User"]));
        assert_eq!(q.segment_count(), 3);
        assert_eq!(q.short_name(), "User");
        assert_eq!(q.root(), "App");
        assert_eq!(q.sibling("Post"), QName::parse("App\\Models\\Post"));
        assert_eq!(QName::parse("Foo").sibling("Bar"), QName::parse("Bar"));
    }

    #[test]
    fn join_appends_a_short_name_to_a_namespace() {
        let ns = vec!["App".to_owned(), "Models".to_owned()];
        let q = QName::join(&ns, "User");
        assert_eq!(q, QName::parse("App\\Models\\User"));
        assert_eq!(
            QName::from_segments(vec!["App".to_owned(), "User".to_owned()]),
            QName::parse("App\\User")
        );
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
    fn names_sort_segment_by_segment() {
        let mut names = [QName::parse("AB"), QName::parse("A\\B")];
        names.sort_by(QName::cmp_segments);
        assert_eq!(names[0], QName::parse("A\\B"));
    }

    #[test]
    fn a_member_key_is_not_the_namespace_path_and_reads_back() {
        let owner = QName::parse("Shop\\Order");
        let key = QName::member(&owner, "Status");
        assert_eq!(key.to_string(), "Shop\\Order::Status");
        assert_ne!(key, QName::parse("Shop\\Order\\Status"));
        assert_eq!(key.as_member(), Some((owner, "Status")));
        assert_eq!(QName::parse("Shop\\Order").as_member(), None);
        assert_eq!(
            QName::parse("Order::Status").as_member(),
            Some((QName::parse("Order"), "Status"))
        );
    }

    #[test]
    fn a_qname_clone_allocates_nothing() {
        let name = QName::parse("App\\Shop\\Cart");
        let before = nvs_runtime::budget::allocations();
        let copy = name.clone();
        let made = nvs_runtime::budget::allocations() - before;
        assert_eq!(made, 0, "a clone made {made} allocations");
        assert_eq!(copy, name);
    }

    #[test]
    fn a_qname_writes_itself_without_allocating() {
        /// Counts the bytes written to it and keeps none.
        struct Sink(usize);
        impl fmt::Write for Sink {
            fn write_str(&mut self, s: &str) -> fmt::Result {
                self.0 += s.len();
                Ok(())
            }
        }
        let name = QName::parse("App\\Shop\\Cart");
        let mut sink = Sink(0);
        let before = nvs_runtime::budget::allocations();
        fmt::write(&mut sink, format_args!("{name}")).expect("a sink never fails");
        let made = nvs_runtime::budget::allocations() - before;
        assert_eq!(made, 0, "printing a name made {made} allocations");
        assert_eq!(sink.0, "App\\Shop\\Cart".len());
    }

    #[test]
    fn is_core_matches_case_insensitively_on_the_root_segment_only() {
        assert!(QName::parse("Core\\Str").is_core());
        assert!(QName::parse("core\\Str").is_core());
        assert!(QName::parse("Core").is_core());
        assert!(!QName::parse("App\\Core").is_core());
    }

    #[test]
    fn a_literal_names_a_class_only_when_every_segment_is_an_identifier() {
        assert_eq!(
            QName::from_literal("Shop\\Order"),
            Some(QName::parse("Shop\\Order"))
        );
        assert_eq!(QName::from_literal(""), None);
        assert_eq!(QName::from_literal("\\Shop"), None);
        assert_eq!(QName::from_literal("Shop\\\\Order"), None);
        assert_eq!(QName::from_literal("Shop\\1Order"), None);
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
