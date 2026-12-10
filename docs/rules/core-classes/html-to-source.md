`Core\Html::toSource(Core\Html\Markup $markup, string $reason): string` hands back the markup's
source text, and it is the only way out. `Core\Html::fromSource(string $source, string $reason):
Core\Html\Markup` is its mirror: the one way into a `Markup` for text the program trusts but did not
write as a literal. There is **no `Markup as string` conversion**, because one would reopen the hole in
a keystroke: an escape whose result is immediately cast back to `string` and concatenated with tainted
text is the original bug with an extra word in it. And `as Markup` stays a string literal's alone
(`rule:core-classes/html-auto-escape`), so a computed string reaches the carrier only through a member
whose name says what is trusted.

Both take the project's standing escape-hatch form — rare, greppable, and carrying a written reason at
the site rather than a silent cast, the same shape `rule:core-classes/secret-reveal` and
`rule:security/assert-trusted` take. `$reason` must be a string literal written at the call, or a
`const` holding one, with at least one letter or digit: a reason that can be computed is a reason
nobody wrote, and so is one of spaces and punctuation. Either does not compile (`E0805`), and the
member throws on the second as well, for a call the checker cannot see. A method reference to either
member does not compile, because a call through a `callable` writes no reason at its site. An
anonymous function that calls the member writes one.

**`fromSource`'s source is a plain `string`.** A `tainted` one does not compile, through the check every
unclassified parameter makes (`rule:security/unclassified-parameter-refuses-tainted`). A file read
through `Core\IO` is plain (`rule:security/tainted-sources`), so a template or fragment the project
ships needs one call. Text from a database row, a cache or session entry, `Core\Storage`, a job's
arguments or the request is `tainted`, so it passes `Core\Taint::assertTrusted` first, and the site
carries two written reasons. That is deliberate: HTML read back from storage is where stored XSS lives,
and the second reason is the developer saying who wrote it.

**The bytes are not parsed, checked or changed.** `fromSource` trusts them as `as Markup` trusts a
literal, and `toSource` then `fromSource` gives the same bytes. It spends one `Markup` object per call,
charged to the request like any other. The object shares the string's bytes and copies none. There is no `bytes`
form: a program decodes bytes to a string first.

Their legitimate callers are the ones that need the bytes and not the guarantee, or the guarantee back
for bytes they kept — caching a rendered fragment, storing one in a column, writing one to a file,
reading a shipped template or HTML mail body back in. A `Markup` cannot be serialized
(`rule:classes/serialize-is-a-closed-format`), so a program stores `toSource`'s string and calls
`fromSource` when it reads it back. Storing escaped HTML as text therefore costs a call and a written
reason at each end. That is a real restriction, and the case it slows down is usually the bug: escaped
markup kept in a database is a classic one.

The names are deliberate. `to…` and `from…` are the conversion verbs, `source` is spelled out, and
neither is `raw` — which in every template language means the opposite direction — nor `unescape`,
which is reserved for the operation that actually inverts `escape` and which `toSource` is not.

**Declined:**
- **A `tainted` source accepted with one reason.** One call would turn any request field or stored row
  into trusted markup, which is `assertTrusted` and `fromSource` folded into a member that no longer
  says which claim it makes. Stored XSS is the case, so the second reason is worth its keystrokes.
- **A sealed `Markup`, whose bytes only the runtime can write back.** It would cover a value cached in
  one process and nothing else: a template file, a column and an email body written by a person are
  text, and they would still have no way in.
- **Parsing the bytes on the way in.** An HTML parse never fails (`rule:core-classes/html-parsing`), so
  it could only repair, never refuse, and it would put a parse on the request path of every call. A
  program that wants untrusted markup cleaned has `Core\Html::sanitize`.
