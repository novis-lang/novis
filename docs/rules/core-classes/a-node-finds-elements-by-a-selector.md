`Core\Xml\Node::find` returns the first element under a node that matches a CSS selector, or `null`,
and `findAll` returns every match in document order. Both work on either door's tree
(`rule:core-classes/html-parsing`). The node itself is never a result, and every part of the selector
matches under it: `$section->find('section > h2')` does not count `$section`, because a node does not
know its parent and could count no element above itself.

**The grammar is a closed subset of CSS.** A tag name, `*`, `#id`, `.class`, `[name]` and
`[name=value]`, joined with no space to test one element, and joined by a space or `>` to test its
ancestors or its parent. **Every selector it accepts is valid CSS with the same meaning**, so a form
added later changes no selector already written. That is why a name may not start with a digit, why a
backslash is refused, and why an XML name with a prefix cannot be written. Names and values compare
exactly. The HTML parse already lower-cases its names.

**A selector written as a string literal is checked while compiling**, as a row of
`rule:expressions/intrinsic-list-is-closed`. A malformed one is `E0769`, underlined at the character
it is about. One built at run time is parsed at the call, by the same parser, and throws a
`RuntimeError`. The parameter refuses `tainted` and `secret`, as a regex pattern's does: a selector a
request wrote would choose which element the program reads.

**A lookup is one walk down the subtree, and never back up.** Each open element carries one bit per
step its ancestors and its parent reached, so a node costs at most one test per part, whatever the
combinators are. A selector has at most 64 parts, which lets that set be one word and bounds the work
between two reads of the deadline. The walk keeps its own stack on the heap, because a tree may be
about a thousand levels deep.

**Memory:** a call holds its parsed selector, one entry per open element and its result. All but the
result is freed when it returns, and nothing is held per request. There is no index, so a parse pays
nothing for lookups its program never makes. A literal is parsed again at each call.

`textContent` joins the text and CDATA under a node in document order and skips comments and
processing instructions, as the DOM does. It is `tainted`, as every string of a node is. `text` stays
the text of one node alone.

**Declined:**
- **The `selectors` crate.** It brings pseudo-classes, `:has` and sibling combinators: a larger
  grammar to audit and to check while compiling, and an adapter over runtime object slots. The
  grammar here finds an element by tag, id, class and attribute, which is what tests and scrapers need.
- **XPath.** A second query language on the same tree.
- **A `first(selector)` that throws when nothing matches.** A `null` from `find` composes with `?->`,
  and `Core\Test::assertHasText` already fails on `null` with a clear detail.
- **An index built while parsing.** Every `parse` caller would pay for a few lookups.
