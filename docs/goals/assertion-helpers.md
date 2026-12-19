---
looper: 1
title: "a test checks text, order, absence and a page's elements with one Core call each"
summary: "Reached when Core\\Test has assertFalse, assertNotNull, assertNotSame, assertNotEquals, the four ordering members, assertContainsText, assertNotContainsText, assertHasText and assertNoText, each failure prints the values it judged, Core\\Xml\\Node has find, findAll and textContent over a checked CSS selector subset, Core\\Test\\Response has html, and the repository's own tests use them."
context: [docs/rules/testing/assertions-are-typed.md, docs/reference/core/Test.md, crates/nvs-stdlib/src/test.rs]
stages:
  - id: 1
    title: "assertFalse, assertNotNull, assertNotSame, assertNotEquals and the four text members exist, and each failure prints what it judged"
    status: done
    context: [crates/nvs-stdlib/src/str.rs, crates/nvs-stdlib/src/registry.rs]
  - id: 2
    title: "the four ordering members exist, and a pair the < operator cannot order does not compile"
    status: done
    context: [crates/nvs-types/src/testing.rs, crates/nvs-types/src/expr/operators.rs, crates/nvs-types/src/expr/calls.rs]
  - id: 3
    title: "Core\\Xml\\Node finds elements by a checked selector and reads their text, and Core\\Test\\Response parses its body as HTML"
    status: done
    context: [crates/nvs-stdlib/src/xml.rs, crates/nvs-stdlib/src/html.rs, docs/rules/expressions/intrinsic-constant-arguments.md, docs/rules/expressions/intrinsic-list-is-closed.md]
  - id: 4
    title: "the rules, the reference, the feature proofs and the website say so"
    status: done
    context: [docs/rules/testing/assertions-are-typed.md, website/src/content/docs/syntax/testing/fixtures-and-assertions.mdx, docs/examples/lang/testing/chapter.md, website/src/data/changes.json]
  - id: 5
    title: "the repository's own tests use the new members where one fits"
    status: done
  - id: 6
    title: "the goal is verified once, and every failure is fixed"
    status: open
    gate: true
checks:
  - id: members
    stage: 1
    name: "assertFalse, assertNotNull, assertNotSame, assertNotEquals, assertContainsText, assertNotContainsText, assertHasText and assertNoText each pass and fail on the cases § Standing decisions lists, and each failure text shows the values it judged"
    run: [cargo, test, --lib, --, assert_, an_empty_needle_fails]
    tests: [assert_false_and_assert_not_null_judge_their_one_subject, assert_not_same_and_assert_not_equals_show_both_sides, assert_contains_text_matches_like_str_contains_and_shows_both_sides, an_empty_needle_fails_both_contains_text_members, assert_has_text_counts_unicode_whitespace_as_no_text]
    timeout: 1800
  - id: ordering
    stage: 2
    name: "the four ordering members pass and fail at the boundary, show both values, and an unordered pair is an error at the argument"
    run: [cargo, test, --lib, ordering_members]
    tests: [ordering_members_pass_and_fail_at_the_boundary, ordering_members_show_both_values, ordering_members_refuse_a_pair_the_operator_cannot_order]
    timeout: 1800
  - id: lookup
    stage: 3
    name: "find and findAll match the selector subset in document order, textContent joins descendant text, a malformed literal selector does not compile, a deep tree walks without recursion, and Response::html parses the body"
    run: [cargo, test, --lib, node_lookup]
    tests: [node_lookup_matches_each_simple_selector, node_lookup_matches_descendant_and_child_combinators, node_lookup_returns_matches_in_document_order, node_lookup_text_content_joins_descendant_text, node_lookup_walks_a_tree_at_the_depth_limit, node_lookup_malformed_runtime_selector_throws, node_lookup_response_html_parses_the_body_and_throws_like_json]
    timeout: 1800
  - id: proofs
    stage: 4
    name: "every feature the goal's work reached has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, assertion-helpers]
    timeout: 1800
  - id: close
    stage: 6
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, assertion-helpers]
    timeout: 900
---

# a test checks text, order, absence and a page's elements with one Core call each

## Why

The user found tests in an application written in Novis that build their own helpers for checks
`Core\Test` does not offer. The shape, with neutral names:

```nvs
array<mixed> $found = [];
foreach ($tabClasses as class<TabView> $tab) {
    string $body = self::get(new Settings()->urlForTab($tab), $cookies)->body();
    $found[] = [
        Core\Str::trim(Markup::text(Markup::elementWith($body, 'data-testid', 'section-heading'))) != '',
        Core\Str::trim(Markup::text(Markup::elementWith($body, 'data-testid', 'section-description'))) != '',
    ];
}
Core\Test::assertSame($found, Core\Arr::map($tabClasses, fn(class<TabView> $tab) => [true, true]));
```

Three things are written by hand there: a walker that finds an element by an attribute, a "has
visible text" check, and an array of booleans compared at the end so that one run reports every tab.

The repository's own tracked `.nvs` and `.nvst` files show the same gaps (counted 2026-12-18 with
`git grep -o -E`). There are about 3,000 assertions. `assertTrue(!…)` appears 93 times and
`assertSame(…, false)` 16 times, because there is no `assertFalse`. `assertTrue($a > N)`, `>=`, `<`
and `<=` appear 67 times, `assertTrue(Core\Str::contains(…))` about 30 times and its negation about
6 times. `assertTrue($x != null)` appears 11 times, and checks for a non-empty string about 45 times.

The cost is the failure, not the typing. `assertTrue` fails with "`$actual` is false"
(`crates/nvs-stdlib/src/test.rs:4202`), so a failed `assertTrue($n > 5)` does not show `$n`. A failed
`assertTrue(Core\Str::contains($body, 'x'))` does not show the body. A member per question prints the
values it judged.

`rule:testing/assertions-are-typed` already says the roster is wide on purpose and declines only a
fluent chain, so new static members follow the rule as written.

## Standing decisions

**The members.** All are `static` on `Core\Test`, take the subject first, end with the
`Options(MESSAGE)` bag, return `void`, record a pass with `held` and a failure with `failed` or
`failed_comparison` (`test.rs:4608`, `:4622`, `:4659`), and render values with `shown`
(`test.rs:4931`). Each failure detail names the sides by parameter name, as every existing member
does.

| Member | Parameters | Passes when | Failure detail |
|---|---|---|---|
| `assertFalse` | `bool $actual` | `$actual` is `false` | "`$actual` is true" |
| `assertNotNull` | `mixed $actual` | `$actual` is not `null` | "`$actual` is null" |
| `assertNotSame` | `T $actual, T $expected` | `assertSame` would fail | "`$actual` and `$expected` are both {shown}" |
| `assertNotEquals` | `T $actual, T $expected` | `assertEquals` would fail | as `assertNotSame` |
| `assertGreaterThan` | `T $actual, T $limit` | `$actual > $limit` | "`$actual` is {a}, `$limit` is {l}" |
| `assertGreaterThanOrEqual` | `T $actual, T $limit` | `$actual >= $limit` | as above |
| `assertLessThan` | `T $actual, T $limit` | `$actual < $limit` | as above |
| `assertLessThanOrEqual` | `T $actual, T $limit` | `$actual <= $limit` | as above |
| `assertContainsText` | `string $actual, string $needle` | `Core\Str::contains($actual, $needle)` | "`$actual` does not contain `$needle`: `$actual` is {a}, `$needle` is {n}" |
| `assertNotContainsText` | `string $actual, string $needle` | the negation | "`$actual` contains `$needle` at character {i}: …" |
| `assertHasText` | `?string $actual` | `$actual` is not `null` and has a character that is not whitespace | "`$actual` is null", "`$actual` is empty" or "`$actual` is only whitespace: {shown}" |
| `assertNoText` | `?string $actual` | `$actual` is `null`, empty or only whitespace | "`$actual` has text: {shown}" |

**Names.** The four ordering names are PHPUnit's and JUnit's, which a programmer already knows. Two
members (`assertAtLeast`, `assertAtMost`) were weighed. A strict `$x > 0` would then be written
`assertAtLeast($x, 1)`, which is wrong for a `float`. `assertContainsText` is separate from the array
member `assertContains`, because a registry row has one signature and `assertContains` takes
`array<T>`. `bun nv names --check` must pass on every new name.

**What "text" means.** `assertHasText` and `assertNoText` count Unicode whitespace (Rust's
`char::is_whitespace`, the `White_Space` property) as no text. So `"\u{A0}"` and `" \n\t"` are no
text. This is wider than `Core\Str::trim`'s default set, which is ASCII only (`str.rs:1802`). A
heading of non-breaking spaces looks empty on screen, so a test that checks for visible text must
fail on it. The reference card says this in one sentence. `null` is no text, so the parameter is
`?string`.

**Text qualifiers.** Every text parameter of the new members is `Text(Qual::Neutral)`, as
`assertMatchesInline`'s is. It accepts `tainted`: `Core\Xml\Node::text()` returns `tainted string`
(`xml.rs:373`), and a test reads page text that way. A conformance case asserts on a `tainted`
subject. It refuses `secret` with `E0401`, because a failure prints its subject and
`rule:security/secret-sinks-refuse` names a test report as a sink. Security ranks above the
convenience of one call, and a test that must check a secret's text writes `Core\Secret::reveal()`
with its reason.

**The `Not` members record no comparison.** `assertNotSame` and `assertNotEquals` use `failed`, not
`failed_comparison`. The two values are the same, so an editor has no difference to show.

**Substring matching.** `assertContainsText` and `assertNotContainsText` call `find_from` the way
`nvs_core_str_contains` does (`str.rs:2306`), with the default case setting. So the match is
case-sensitive and on grapheme boundaries, the same as `Core\Str::contains`. An empty `$needle` fails
both members with "`$needle` is empty". `Core\Str::contains` returns `true` for an empty needle, so
without this rule `assertContainsText($x, '')` would always pass, and a test that checks nothing
would look like a check.

**Long values in a failure.** The new members print `$actual` exactly as `shown` prints it for
`assertSame`. Shortening a long body in a failure is `shown`'s question, for every member at once,
and is not decided here.

**The ordering members' type.** Both operands are one `T`, as the equality members are. A pair the
`<` operator cannot order (a string, an array, an object that is not `Comparable`, two objects of
different classes) is an error at the arguments. Two `bool`s pass, because the operator orders them.
The check is the operator's own (`reject_unordered_pair` in `crates/nvs-types/src/expr/operators.rs`),
called by `reject_unordered_arguments` in `crates/nvs-types/src/testing.rs`. It is not a second list
of ordered types in a `Bounded` union, which would drift from the operator. At run time two objects
are compared with `compareTo`, and only when their run-time classes are the same. Otherwise the member
throws a `LogicError`, as `<` does (`rule:classes/comparable-is-same-class-only`). Every other pair
takes `nvs_runtime::value_ordering`, which `<` on two `mixed` operands uses. A failure uses `failed`
and records no comparison, because `$limit` is a bound and not an expected value.

**`assertNotNull` does not narrow.** After `Core\Test::assertNotNull($x)`, `$x` keeps its `?T` type.
Narrowing after a call is a new checker mechanism, and `rule:types/narrowing` says nothing else
narrows. This goal does not add it. The reference card does not suggest it narrows.

**`find`, `findAll` and `textContent` on `Core\Xml\Node`.**
- `find(string $selector): ?Core\Xml\Node` returns the first matching element under this node in
  document order, or `null`. `findAll(string $selector): array<Core\Xml\Node>` returns every match
  in document order. The node itself is not a candidate, only its descendants. These are the names
  `Core\Arr::find` already uses for "first match or `null`".
- `textContent(): tainted string` joins the text of every text and CDATA descendant in document
  order. Comments and processing instructions are skipped, as in the DOM. For a text node it is the
  node's own text. `text()` keeps its meaning (an element returns `''`, `xml.rs:471`).
- **The selector subset:** a type selector (`h2`), `*`, `#id`, `.class` (one token of the
  whitespace-separated `class` value), `[attr]`, `[attr=value]` with the value bare or in single or
  double quotes. A compound joins these with no space (`section.note[data-testid=heading]`). The
  combinators are descendant (whitespace) and child (`>`). Nothing else is accepted: no comma list,
  no pseudo-class, no `~` or `+`, no attribute operators other than `=`.
- **Matching.** Names compare by the tree's own name: `Core\Html::parse` already lower-cases HTML
  names, and an XML tree compares exactly. An attribute value compares exactly.
- **A malformed selector.** A selector given as a string literal is parsed while checking, under
  `rule:expressions/intrinsic-constant-arguments`. A malformed one does not compile, as a regex
  literal does not (`rule:core-classes/regex-compile-time-tiering`). Both members join the closed
  list of `rule:expressions/intrinsic-list-is-closed`, and that fragment names them. A selector built
  at run time is parsed at the call, and a malformed one throws the same error class a malformed
  run-time regex throws, a `RuntimeError`. The compile error is `E0769`, the code every malformed
  literal of the closed list already has. A code of its own would give one kind of mistake two
  numbers. The message names the problem, and the underline is at the character it is about.
- **The parameter refuses `tainted` and `secret`.** It is `Text(Qual::Sink)`, as
  `Core\Regex::compile`'s pattern is. A selector a request wrote would choose which element the
  program reads. A program that needs one writes `Core\Taint::assertTrusted` with its reason.
- **Every accepted selector is valid CSS with the same meaning.** So a name may not start with a
  digit (`[id="7"]` needs its quotes), a backslash is refused, and an XML name with a prefix
  (`x:item`) cannot be written. A form added later then changes no selector already written.
- **Every part matches under the node.** `$section->find('section > h2')` does not count
  `$section` itself, because a node does not know its parent and could count no element above it.
- **At most 64 parts.** The steps an element reached are one bit each in a `u64` that each open
  element carries down, so a node costs at most one test per part and the walk never looks back up.
  The bound also limits the work between two reads of the deadline.
- **The walk is iterative**, with an explicit stack, because a tree may be 1000 levels deep
  (`html.rs:662`) and `Parsed`'s `Drop` is iterative for the same reason (`xml.rs:1261`). An
  element's children are an array of `Core\Xml\Node` objects in its slot `CHILDREN_SLOT`
  (`xml.rs:316`), filled by `built` (`:2563`).
- **Cost.** One walk over the subtree per call, with no index. A test or a page scraper calls it a
  handful of times per document, so an index built at parse time would make every
  `Core\Html::parse` caller pay for a few lookups. Memory: the result array and the walk's stack, both
  freed when the call returns, nothing per request beyond that. The selector is parsed once per call.
  For a literal, the parse while checking validates it and the run-time parse is repeated. Caching it
  is left for a measured need.
- **Hand-written, no dependency.** `selectors` 0.43 and `cssparser` 0.38 are in `Cargo.lock` for
  `extensions/pdf` only. They are declined (§ *Declined*).

**`Core\Test\Response::html(): Core\Xml\Node`** parses the body with the same parse
`Core\Html::parse` uses. It reads the body with `response_text`, as `json()` does. An empty body throws
a `ParseError`, and a body that is not UTF-8 throws a `RuntimeError`. Each call parses again.

**The screenshot test afterwards**, as the reference card's example for `find` shows it, with
neutral names:

```nvs
foreach ($tabClasses as class<TabView> $tab) {
    var $page = self::get(new Settings()->urlForTab($tab), $cookies)->html();
    Core\Test::assertHasText($page->find('[data-testid=section-heading]')?->textContent(), { message: $tab });
    Core\Test::assertHasText($page->find('[data-testid=section-description]')?->textContent(), { message: $tab });
}
```

`#[TestWith]` would report each tab as its own case, but a row value must be a literal and
`Foo::class` is `E0738` (`docs/reference/lang/95-testing.md:1113`). This goal does not change that.
The loop with `{ message: }` stops at the first failing tab, and the message names it.

**The ranking sentence in the rule.** `rule:testing/assertions-are-typed` says ranking the right
member by the subject's type is the language server's job. No such ranking exists in `crates/nvs-lsp`
(`completion.rs` ranks by tier and match only). A rule is always currently true, so stage 4
rewrites that sentence to say what is true: the roster is wide, and completion lists every member.
Ranking by subject type is not built here.

**Registry tests in `test.rs`.** `every_predicate_declares_the_one_subject_its_question_admits`
(`test.rs:6158`) gets an arm for each new member with a fixed subject type (`assertFalse` →
`Bool`, `assertNotNull` → `Mixed`, the text members → their text type). A member left out is
skipped silently, so all are added. `equality_members()` (`test.rs:6079`) grows to the two `Not`
members, so the test at `:6131` holds them to `[T, T, Options]` too. The ordering members get the
same shape check.

**Feature proofs.** Sixteen new features: twelve `Core\Test` members, `Core\Xml\Node::find`,
`::findAll`, `::textContent`, and `Core\Test\Response::html`.
`bun nv proofs --owed --goal assertion-helpers` names each and every feature the work reached. The
paths follow `Core\Test::assertCount`'s: `docs/examples/core/Test/<member>/about.md` with three
examples, `benches/members/core/Test/<member>.nvs`, `tests/hostile/core/Test/<member>/01-….nvs`, a
conformance case under `tests/conformance/core/`, and the Rust test. `Core\Xml\Node`'s go under
`docs/examples/core/Xml-Node/<member>/`, `benches/members/core/Xml-Node/`,
`tests/hostile/core/Xml-Node/<member>/`, and `Core\Test\Response::html`'s under `Test-Response`. The
attacks: a 1000-level-deep page searched with a descendant selector stops at its ceiling without
running out of stack. A body far larger than the request limit passed to `html()` stops at its
ceiling. A selector of many thousands of compound parts is rejected or bounded by the ceiling. An
`assertContainsText` over a multi-megabyte `$actual` finishes within its ceiling.

**Website.** One `website/src/data/changes.json` entry of kind `added` per new feature, written to
AGENTS.md § *Text an end user reads*. The handwritten table at
`website/src/content/docs/syntax/testing/fixtures-and-assertions.mdx:35` gains the new rows. The
chapter source `docs/examples/lang/testing/chapter.md` adds the new names to its keywords and its
assertion list, and `bun nv render && bun nv render --website` regenerates `95-testing.md`,
`website/src/data/core.json` and `llms-full.txt`. `docs/reference/core/Test.md` and
`docs/reference/core/Test-Response.md` are hand-written intros: one sentence each about the new
groups, and the `keywords:` lines.

**The corpus.** Stage 5 rewrites the repository's own uses to the new members: `assertTrue(!x)` and
`assertSame(x, false)` to `assertFalse`, `assertTrue(x != null)` to `assertNotNull`,
`assertTrue(x == null)` to `assertNull`, the comparisons to the ordering members,
`assertTrue(Core\Str::contains(…))` to `assertContainsText`, and the non-empty string checks to
`assertHasText`. Only where the new member checks exactly the same thing. `assertTrue(!$a || $b)`
and other compound conditions stay. A published example that changes keeps its comments within
AGENTS.md § *Text an end user reads*, and `bun nv site --check stale` names the pages to restamp.

**Trade-offs.** Performance: none on the request path. The members run only under `nvs test`.
`find`/`findAll` walk the subtree once per call with no index, so a parse costs nothing more.
Memory: nothing per request. A lookup holds its result array and walk stack until it returns.
Usability: a failure prints its values, and a page test needs no hand-written walker. Simplicity: the
roster grows by twelve members on a surface the rule makes wide on purpose. `Core\Xml\Node` grows
by three members and a five-form selector language with a closed grammar.

**Declined, written into the rule fragments' Declined lists.**
- **`assertAtLeast` and `assertAtMost` alone.** Two members cover `int`, but a strict `>` on a
  `float` has no form. The four known names cost two more members.
- **An `assertEmpty` for arrays.** `assertCount($a, 0)` already reads plainly, prints the count and
  appears 70 times in the corpus.
- **`assertStartsWith`, `assertEndsWith`, `assertMatchesRegex`, `assertArrayHasKey`.** Three or fewer
  uses each in the corpus. `assertContainsText` and `assertTrue` cover them until a need is counted.
- **`assertNotNull` narrowing its argument.** A checker mechanism for every throwing call, not an
  assertion feature. It needs its own goal.
- **The `selectors` crate for `find`.** It would bring full CSS: pseudo-classes, `:has`, sibling
  combinators. That is a larger grammar to audit and to keep the compile-time check for, plus an
  `Element` adapter over runtime object slots. The five forms cover finding an element by tag, id,
  class and attribute, which is what tests and scrapers ask for.
- **XPath.** A second query language on the same tree.
- **A `first(selector)` that throws when nothing matches.** `find` returning `null` composes with
  `?->` and `assertHasText`, which already fails on `null` with a clear detail.
- **`Foo::class` as a `#[TestWith]` row value.** A separate change to the row grammar, not needed for
  the loop above.

**What stops it.** One attempt per item and two sessions per stage. An item that cannot land in one
attempt is written to `### Backlog` with what blocked it.

**Lanes.** It runs on the chain and depends on no other goal. Stages 1 and 2 share
`crates/nvs-stdlib/src/test.rs` and run in order. Stage 3 touches `xml.rs`, `html.rs` and the
`Response` part of `test.rs`, so it runs after stage 2. Stage 5 edits only `.nvs` and `.nvst` files
and needs stages 1 to 3 built.

## Stages

### 1. assertFalse, assertNotNull, assertNotSame, assertNotEquals and the four text members exist, and each failure prints what it judged

- [x] `crates/nvs-stdlib/src/test.rs:682`: the eight registry rows of § *The members*, beside
  `assertTrue` and `assertNull` (`:712`, `:722`), each with its `symbol` and its `MethodDoc` card
  (models `ASSERT_NULL_DOC` `:2317`, `ASSERT_COUNT_DOC` `:2342`), written to AGENTS.md § *Text an end
  user reads*. `rule:core-api/reference-card`.
- [x] `crates/nvs-stdlib/src/test.rs:4217`: the eight `nvs_helper!` bodies per § *The members*,
  § *What "text" means* and § *Substring matching*, with `args: [N]` counting the options bag.
- [x] `crates/nvs-stdlib/src/test.rs:3230`: an `address()` arm per symbol.
- [x] `crates/nvs-stdlib/src/test.rs:6079` and `:6158`: the registry tests per § *Registry tests*.
- [x] `crates/nvs-stdlib/src/test.rs` (the `mod tests`, beside `:8688`): the five tests of the check
  `members`, each with a `// covers:` line naming its members. Then the check `members` once.

### 2. the four ordering members exist, and a pair the < operator cannot order does not compile

- [x] An `Explore` subagent finds the runtime ordering `<` uses on two `mixed` operands, as
  `file.rs:NN`. The answer is in the handoff.
- [x] `crates/nvs-stdlib/src/test.rs`: the four rows, cards, bodies and `address()` arms per
  § *The members*.
- [x] `crates/nvs-types/src/testing.rs:1537` and `crates/nvs-types/src/expr/calls.rs:968`: the
  argument check per § *The ordering members' type*, reusing `reject_unordered_operand`
  (`operators.rs:1228`).
- [x] The three tests of the check `ordering`: the first two in `test.rs`'s `mod tests`, the third
  where `assertThrows`'s argument check is tested (find it by `E0865`). Then
  `cargo test --lib ordering_members` once.

### 3. Core\Xml\Node finds elements by a checked selector and reads their text, and Core\Test\Response parses its body as HTML

- [x] `crates/nvs-stdlib/src/xml.rs:~1459`: read how an element's children are kept in the runtime
  object, and write it under § *Standing decisions* in one line.
- [x] `crates/nvs-stdlib/src/xml/selector.rs` (new): the parser for the five forms and two
  combinators, and the iterative matcher, per § *`find`, `findAll` and `textContent`*.
- [x] `crates/nvs-stdlib/src/xml.rs:338`: the rows, cards and runtime functions for `find`,
  `findAll` and `textContent`. The taint guard tests at `xml.rs:4875` and `:4932` hold the new text
  member to `tainted` and admit a `Node` return.
- [x] The compile-time check of a literal selector, under `rule:expressions/intrinsic-constant-arguments`,
  beside the regex literal's, with `E0769` and the selector parser's message.
- [x] `crates/nvs-stdlib/src/test.rs:1145`: `Response::html` per § *`Core\Test\Response::html`*, and
  the class prose at `:1263` and `:1563`.
- [x] The seven tests of the check `lookup`, in `xml.rs`'s and `test.rs`'s `mod tests`, each named
  with the `node_lookup_` prefix. Then `cargo test --lib node_lookup` once.

### 4. the rules, the reference, the feature proofs and the website say so

**Split:** once the rule fragments are written, the feature proofs go to writing subagents in four
batches with disjoint files: the eight stage-1 members, the four ordering members, the three
`Core\Xml\Node` members, and `Response::html`. Each brief names AGENTS.md § *Text an end user
reads*, `Core\Test::assertCount`'s proofs as the model, and § *Feature proofs*' attacks. The session
builds once all four end.

- [x] `docs/rules/testing/assertions-are-typed.md`: the new members in one paragraph, the ranking
  sentence rewritten per § *The ranking sentence in the rule*, and the Declined items about the
  roster. Then `bun nv rules`.
- [x] A new fragment under `docs/rules/core-classes/` for the selector subset, its compile-time check
  and its cost, with the Declined items about `selectors`, XPath and `first`.
  `docs/rules/expressions/intrinsic-list-is-closed.md` names `find` and `findAll`. Then `bun nv rules`.
- [x] `docs/reference/core/Test.md`, `docs/reference/core/Test-Response.md`: per § *Website*.
- [x] The feature proofs `bun nv proofs --owed --goal assertion-helpers` names, per § *Feature proofs*.
  - [x] The examples, `about.md`, benches and attacks of all sixteen features, and six conformance cases.
  - [x] The `.out` files, with `bun nv proofs --bless`, and every attack run once.
  - [x] The bench sizes, the budget shares and the perf records, with nothing else running.
  - [x] The newcomer review of every text, and the stamps of all but the benches.
  - [x] The review stamps of the 24 benches, once their sizes are final.
- [x] `docs/examples/lang/testing/chapter.md` and
  `website/src/content/docs/syntax/testing/fixtures-and-assertions.mdx:35`: per § *Website*, then
  `bun nv render && bun nv render --website`.
- [x] `website/src/data/changes.json:1`: one `added` entry per new feature. Then `bun nv site --check
  stale`, `changes` and `review` green.

### 5. the repository's own tests use the new members where one fits

**Split:** an `Explore` subagent lists every call § *The corpus* names, as `file:line` grouped by
top-level directory. Writing subagents then take one directory each (`tests/`, `docs/examples/`,
`apps/`, `website/snippets/`, `benches/`, and the rest), each with § *The corpus* as its brief. The
session builds once all end.

- [x] The listing, with a count per pattern.
- [x] The rewrites per directory, only where the new member checks exactly the same thing.
- [x] `bun nv nvs-fmt` over the changed files, then `bun nv site --check stale` and a restamp of each
  page it names.

### 6. the goal is verified once, and every failure is fixed

- [x] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [x] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.
- [ ] `bun nv ci --check` is green: wasmtime is 51.0.2 and cranelift 0.138.2, and `looper verify` is green over the bump.

## Handoff

### State

Stages 1 to 5 are done. The members are in `crates/nvs-stdlib/src/test.rs` and `xml.rs`, and the
selector parser is in `crates/nvs-stdlib/src/xml/selector.rs`.

Stage 6 is open on one item, the wasmtime advisories. `looper verify` is green at `b1d8578a9f`, 23 of 23
steps, on the gate's fourth run. `bun nv verify --doc` and `bun nv close --goal assertion-helpers` are
green too. The second and third runs were red on four tests, and each has its own commit:

- `crates/nvs-stdlib/tests/capability.rs`: `OPENED_BY` checks `Core\Zip\Writer::finish`'s rename
  against the row of `createForFile`, which opened the file.
- `crates/nvs-cli/tests/whole_hit.rs` waits for the `program loaded` record or the server's exit, and
  no clock ends the wait.
- `crates/nvs-ext/tests/spreadsheet.rs`: the flat-peak test compares 64,000 rows with 256,000. The
  reader's peak is the same at every size measured from 64,000 to 384,000 rows.
- `crates/nvs-stdlib/src/imap/session/tests.rs`: the fake server reads to the client's close, so its
  close is not a reset that discards the greeting.

`bun nv ci --check` was red on two checks:

- `api names`: fixed. `Core\Compress::compressor` and `Core\Zip::stream` are on the `reads` list of
  `tools/data/api-names.json`.
- `advisories`: open. wasmtime 51.0.1 has RUSTSEC-2026-0691, -0692 and -0693, and 51.0.2 fixes them.
  Nothing of the bump is in the tree.

Nightly run `50262283050` needs nothing here: its commit lacks `4e44743ab8`, which bounds the Windows
failure, and the macOS one, of unknown cause, is in `release-backlog`.

### Next

Stage 6, the bump. `810cb8d392` is the last one and shows every file such a bump touches.

1. `Cargo.toml:112-121`: the five cranelift rows to 0.138.2. `Cargo.toml:427`, `:474` and `:628`: the
   three wasmtime rows to 51.0.2. Change all eight before `cargo update`: the two families pin each
   other exactly, so `cargo update -p wasmtime` alone reports nothing to update or a conflict.
2. The comment at `Cargo.toml:413` names the minimum and its advisories. The `HOLD` lines at `:125`,
   `:448`, `:455`, `:465` and `:633` name the versions. Check in `Cargo.lock` that wasmtime still
   parses with 0.263 before they are rewritten.
3. `Cargo.lock` and `fuzz/Cargo.lock` both resolve cranelift or wasmtime. Update each, then run
   `bun nv gen-attribution` for `THIRD-PARTY-LICENSES.txt`.
4. `cargo build` and clippy. The fixture components change only if `wit-component` moves. If it does,
   run `NVS_WRITE_FIXTURES=1 cargo test --test fixtures` and update each `sha256` pin.
5. `looper verify`, because the bump changes the engine, then `bun nv ci --check` and
   `bun nv close --goal assertion-helpers`. Then set stage 6 to `done`.

Before `DONE`, move the `### Backlog` below to `release-backlog`, because this file is deleted. No test
is expected red.

### Backlog

- `Core\Test::assertSame` takes a `secret` string and prints it when it fails, and `assertNotSame`
  does the same, because `T` is bound to any type. `rule:security/secret-sinks-refuse` names a test
  report as a sink. Decide for every member over `T` or `mixed` at once: refuse it, or redact it in
  `shown`.
- A failed ordering check on two objects prints only their class names, as `shown` does for every
  member. The cards and the rule say so.
- `Reader::part` in `xml/selector.rs` prints a refused backslash as `'\\'`, because it formats with
  `{ch:?}`. `xml-a-node-finds-elements-by-a-selector.nvst` pins that text.
- `benches/members/core/Html/parse.nvs` seems never to parse its third input: `$total % 3` is only
  0 or 1. This was read from the code and not run.
- `docs/examples/core/Test-Response/json/02-a-body-that-is-not-json.nvs` calls its body an HTML page,
  and the plain string it echoes is sent escaped. Its output is right.
- `assertLessThanOrEqual` on two `Core\Time\Duration` values makes two allocations of 66 bytes in all
  per check, and the members on numbers make none. The cause is not known.
- The perf record of `lang:testing/assertions` says `growth: unclear`. Its bench has `iterations 256`.
  `assertFalse` and `assertNotSame` settled only with 2048.
- `bun nv scaling --budget` is red on benches this goal does not touch, most of them in
  `benches/members/novis/Spreadsheet-*`: each runs more statements than its share. No check runs it.
