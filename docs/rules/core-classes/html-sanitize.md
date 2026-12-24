`Core\Html::sanitize` answers `Core\Html\Markup`, and it is the one way to obtain one from a
runtime-computed string nobody vouches for. `Core\Html::fromSource` takes a computed string too, but
only a plain one with a written reason, and it trusts the bytes as they are
(`rule:core-classes/html-to-source`).

That is exactly why it must be a parser that **rebuilds the document from a known-good grammar**, and
never a filter that deletes what looks dangerous. A filter answering a carrier would be a generic
sanitizer wearing a type — it would claim a guarantee it cannot establish, because "what looks
dangerous" is a list an attacker gets to extend.

**The rebuild is three steps and only the middle one holds a policy.** The document is parsed by the
WHATWG algorithm, which cannot fail, in no-quirks mode whatever doctype it has or lacks, because its
answer is written into a page with `<!DOCTYPE html>`. In quirks mode `<table>` does not close an open
`<p>`, so `<p>a<table></p>` would rebuild as a `p` inside a `p`, which no parse builds again.
`Core\Html::parse` keeps quirks mode for a document with no doctype, as a browser does for a page. A
new tree is built from a closed list of elements, each with the
attributes it may carry; and that tree is written back out under the serialization rules of the door it
came through. An element the list does not hold contributes no tag — dropped with its content when its
content model is raw text, since a `<script>`'s character data is neither markup nor prose, and
unwrapped otherwise, because `html`, `head` and `body` are elements the algorithm inserts around every
fragment. An attribute the list does not grant is not written, and a `href` or `src` naming a scheme
outside `SCHEMES` is not written either.

**`SCHEMES` is the one list of safe URL schemes: `http`, `https`, `mailto` and `tel`.** The first two
fetch, and the last two open a mail program or a phone's dialer with a message or number the visitor
still has to send. None of them runs code, and `javascript:` and `data:`, the two that do, are never on
it. It is a list of what is allowed, the same shape as the element list. `Core\Markdown`'s renderer and
`Core\Html::attributes` (`rule:core-classes/html-attributes`) read the same constant, so a scheme added
here is allowed by all three, and none of them keeps a list of its own.

**A document that moved a node or lost a wrapper is rebuilt twice.** Foster parenting moves content
out of a table into the element around it, and so builds nesting no source builds:
`<ul><li>a<table><tr><li>b` puts one `li` inside another, and a second parse of the answer closes the
first. The adoption agency, which repairs a misnested formatting end tag, does the same when it moves
a block's children: `<h1><em><h2></em></h1>` puts an `h2` inside the `h1`. Unwrapping an element the
list does not hold, such as an `applet` between two `li`, does too. So when the parse fostered a node
or the adoption agency moved a block's children, or the rebuild unwrapped an element other than
`html`, `head` and `body`, the answer is parsed and rebuilt once more, up to three passes in all. A
document with none of these costs one pass. One with any costs a second parse of its answer, and the
extra latency is spent on the mutation-XSS property below.

**The answer grows in proportion to the document.** The algorithm copies a formatting element left open
into every block after it, with its attributes, and a misnested end tag copies one too. So a `<b>` with
a long `title` and many `<p>` give an answer that grows with the square of the document: 4,023 bytes
gave 6 MB. The memory limit and the deadline stop such a request alone, but a program stores an answer
and sends it to every visitor. So each parse for the sanitizer copies at most 8 bytes per byte of the
document, plus 16 KiB. Past that, a formatting element ends where its block ends, and a misnested end
tag closes its element with every block in it. The same happens where one end tag has moved its element
past eight blocks, the most the algorithm allows. Left open, a link around 200 blocks moved eight blocks
further on each parse, so sanitizing the answer again changed it. No text is lost. This parse then differs from a browser's, which is safe because a
browser reads the answer and never the document. `Core\Html::parse` has no such limit, since its tree is
the browser's, and its memory is under the request's limit. The cost is one addition per copy.

**The answer starts with neither whitespace nor a byte order mark.** A parse ignores whitespace before
a document's first tag and drops a U+FEFF that is its first character, so text the rebuild leaves in
front, such as the `\n` or U+FEFF after a removed `<?…>`, is removed from the answer.

**A relative reference never names a host.** A URL value that starts with two of `/` and `\`, once tab,
line feed and carriage return are removed as a browser removes them, is scheme-relative: `//host`, and
`\\host`, `/\host` and `\/host` because a browser reads a backslash there as a slash. It is not written.
A link to another host keeps its scheme, `https://host`, where whoever reads the document sees it;
`/path`, `?q` and `#frag` stay, since each resolves against the page itself.

**The list is closed in both senses.** It is a list of what is allowed rather than of what is refused,
and the member takes the document and nothing else — no options bag, no policy argument — so a
deployment cannot hold a hole its own configuration opened. An element a real application needs is
added to the list in a commit that says why.

**`Core\Markdown` is the other launderer that rebuilds through this list**
(`rule:core-classes/markdown-to-html`). Its renderer writes only what the list holds, and a document's
raw HTML is rebuilt here. So the list grows by the five value-checked entries Markdown's output needs,
and a Markdown answer sanitized again is unchanged. Neither member has a list of its own.

The acceptance property is **mutation XSS**: sanitizing an answer again changes nothing, which is what
says the approved document is the one a browser will build.
