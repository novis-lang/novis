//! The routes and the tests that reach a method, read off the call graph.
//!
//! `rule:ide/used-by-counts-the-routes-and-tests-that-reach-a-method` is the
//! specification. The call graph is the one reference index read one more way
//! (`rule:ide/five-features-are-one-reference-index`): every
//! [`crate::index::Occurrence`] that resolved to a method names the method it is
//! written in, so it is an edge from that method to the one it calls, and a
//! `Core\Test::request` the route table matched is an edge from the method that
//! sends it to the route's handler ([`SymbolIndex::requests`]). Nothing here
//! walks the front end.
//!
//! [`reach`] walks those edges backwards from one method, each method once, so
//! a recursive chain ends. A method it reaches that handles a route adds the
//! route, and a `#[Test]` method it reaches adds the test.
//!
//! **A count is never too low.** A call is followed to every method it may
//! run, so a count may be too high, and a test it names may never run the
//! method. Beside a method's own callers, the walk follows:
//!
//! - *Dispatch.* The callers of every method the visited method overrides, up
//!   each branch to the top ([`SymbolIndex::overridden`]): a call resolved to
//!   an interface, an abstract or a parent method may run this one. That
//!   includes `$cls::f()` on a `class<T>` value, which resolves to `T`'s
//!   method. A call resolved to an override of the visited method is not
//!   followed, because it never runs this one. A method above is not counted
//!   as reached itself: a test or a route that *is* that method does not run
//!   this one.
//! - *A `mixed` receiver.* The caller of every call by the visited method's
//!   name that the checker did not resolve ([`SymbolIndex::called_by_name`]).
//! - *A constructor.* The caller of every `new` that runs it
//!   ([`SymbolIndex::constructs`]), and through dispatch every `new $cls(...)`
//!   whose bound's constructor it overrides.
//! - *A callable value.* Where the visited method or one it overrides is taken
//!   as a callable value ([`SymbolIndex::taken_as_value`]), the method that
//!   takes it, and the caller of every call of a callable value the visited
//!   method fits ([`SymbolIndex::calls_a_value`]): `$f()` with a plain
//!   `callable`, `$f()` through a signature whose parameter count the method
//!   takes, and a value passed to a `Core` method's `callable` parameter.
//! - *Reflection.* The caller of every `Core\Reflect\ClassInfo` `call` or
//!   `construct` that can name the visited method. A string literal name is
//!   a call by name, as on a `mixed` receiver. A class the index traced
//!   ([`SymbolIndex::reflected`]) names that class's methods, the methods it
//!   inherits and the methods of every class below it, and only the one of
//!   them with the name where that is known too.
//!
//! A direct `T::f()` and a `new T()` also count as calls that may run an
//! override of `T`'s method: the graph does not tell a call that dispatches
//! from one that does not, and the count stays a bound from above. Telling
//! them apart would need a flag on every occurrence on disk and a second kind
//! of edge, for a count that may be too high anyway, so the index keeps one
//! kind of edge (*Simplicity*). For the same reason a traced
//! `Reflect::forClass` also counts the classes below it, though the runtime
//! checks that `call`'s object is exactly that class: only a `forObject` on a
//! variable is a bound.
//!
//! [`Reach::at_least`] is set where a call the walk cannot follow could reach
//! a visited method: a `ClassInfo` `call` whose class and name the index
//! could trace neither of.
//!
//! **What it costs:** one visited set, one set of the methods above and one
//! queue of method names per question, freed with the answer. Each visited
//! method costs its own postings, one lookup per method above it and one for
//! its name, so a walk costs what it visits. A walk that visits a method
//! taken as a value also reads the list of calls of a callable value once,
//! and filters it for each such method. The list of reflection calls with a
//! traced class is read once per walk and checked against each visited
//! method, one walk up the types of each side per entry.

use rustc_hash::FxHashSet;

use crate::index::{Declaration, Occurrence, SymbolIndex};

/// What reaches one method.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reach {
    /// Every route whose handler reaches the method, as its verb and path
    /// (`GET /users/{id}`), sorted.
    pub routes: Vec<String>,
    /// Every `#[Test]` method that reaches it, by symbol, sorted.
    pub tests: Vec<String>,
    /// Whether a call the graph does not follow could reach a method the walk
    /// visited, so either count may be too low.
    pub at_least: bool,
}

/// The routes and the tests that reach `method`, a method's symbol spelled as
/// a [`crate::index::Declaration`] spells one.
///
/// `method` itself is the first link: a route handler reaches itself, and so
/// does a test.
#[must_use]
pub fn reach(index: &SymbolIndex, method: &str) -> Reach {
    let mut seen: FxHashSet<String> = FxHashSet::default();
    let mut above_seen: FxHashSet<String> = FxHashSet::default();
    let mut names: FxHashSet<String> = FxHashSet::default();
    let mut pending = vec![method.to_owned()];
    let mut value_calls: Option<Vec<&Occurrence>> = None;
    let reflected = index.reflected();
    let mut found = Reach {
        at_least: index.named_at_run_time(),
        ..Reach::default()
    };
    while let Some(callee) = pending.pop() {
        if !seen.insert(callee.clone()) {
            continue;
        }
        let declared = index.declaration(&callee);
        if let Some(declared) = declared {
            found.routes.extend(declared.routes.iter().cloned());
            if declared.test {
                found.tests.push(callee.clone());
            }
        }
        // The visited method, and every method it overrides at any height:
        // a call resolved to any of them may run it.
        let mut runs = vec![callee.clone()];
        let mut up = vec![callee.clone()];
        while let Some(below) = up.pop() {
            for above in index.overridden(&below) {
                if above_seen.insert(above.symbol.to_string()) {
                    runs.push(above.symbol.to_string());
                    up.push(above.symbol.to_string());
                }
            }
        }
        let mut edges: Vec<&Occurrence> = Vec::new();
        let mut taken = false;
        for target in &runs {
            if target != &callee && seen.contains(target) {
                // Its callers are already followed, and its takers too.
                taken |= !index.taken_as_value(target).is_empty();
                continue;
            }
            let takers = index.taken_as_value(target);
            taken |= !takers.is_empty();
            edges.extend(takers);
            edges.extend(index.occurrences(target));
            edges.extend(index.constructs(target));
        }
        if taken {
            let calls = value_calls.get_or_insert_with(|| index.calls_a_value());
            edges.extend(calls.iter().copied().filter(|call| fits(declared, call)));
        }
        edges.extend(
            reflected
                .iter()
                .copied()
                .filter(|call| index.reflection_names(call, &callee)),
        );
        edges.extend(index.requests(&callee));
        if let Some((_, name)) = callee.rsplit_once("::")
            && names.insert(name.to_owned())
        {
            edges.extend(index.called_by_name(name));
        }
        pending.extend(
            edges
                .into_iter()
                .filter_map(|edge| edge.caller.as_deref())
                .filter(|caller| !seen.contains(*caller))
                .map(str::to_owned),
        );
    }
    found.routes.sort();
    found.routes.dedup();
    found.tests.sort();
    found
}

/// Whether a call of a callable value, an entry of
/// [`SymbolIndex::calls_a_value`], may run the method `declared` declares.
/// It does unless the call passes more arguments than the method has
/// parameters. A method with a variadic parameter is never a callable value
/// (`E0793`), so a count is the most it takes. A method the index has no
/// declaration of fits every call.
fn fits(declared: Option<&Declaration>, call: &Occurrence) -> bool {
    let Some(count) = SymbolIndex::value_call_arity(call) else {
        return true;
    };
    declared.is_none_or(|declared| count <= declared.parameters.len())
}
