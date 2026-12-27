`Core\Html::attributes` writes a map of attributes as one `Core\Html\Markup`, every value escaped and
double-quoted, and `Core\Html::mergeAttributes` merges sets of them. They are how a program writes an
attribute whose value comes from data, or whose name the program computes, the position a template
hole does not cover
(`rule:core-classes/html-template`).

```nvs
Core\Html::attributes(array<string, string|int|uint|float|bool|null|array<?string>> $attributes, { allowAnyUrl?: bool }): Core\Html\Markup
Core\Html::mergeAttributes(array<string, string|int|uint|float|bool|null|array<?string>> ...$sets): array<string, string|int|uint|float|bool|null|array<?string>>
```

```nvs
echo html`<input {$attrs}>`;
<a <?= Core\Html::attributes(["href" => $url, "class" => ["link", $active ? "on" : null]]) ?>>
```

**How a value is written.** Each attribute is `name="value"`, in the map's order, and one space
separates two of them, with none before the first or after the last. The template writes the space
after the tag name, `<a <?= … ?>>`, as a page writes it before any attribute. An empty map is an empty
`Markup`, and `<a >` is the tag it leaves, which HTML reads as `<a>`. Every value is escaped by the code `Core\Html::escape` runs and is always in double quotes;
an `int`, `uint` or `float` is written as `echo` writes it.

- `true` writes the bare name, and `false` and `null` leave the attribute out. A name starting with
  `aria-`, and `contenteditable`, `draggable` and `spellcheck`, write `"true"` and `"false"` instead,
  because those attributes take the word, and `null` still leaves them out.
- A list is joined with one space, a `null` entry is left out, and a repeated entry is written once.
  `class` is the common case; `rel` and `aria-describedby` are written the same way. An empty list,
  or one of only `null`, leaves the attribute out.
- `style` is a string, or a list whose entries are each one CSS declaration, `"color: red"`. The
  entries are joined with `; `, a `null` entry is left out, and a trailing `;` on an entry is removed.
- A `Markup` value is not accepted: its bytes may hold a `"` that ends the attribute, and escaping it
  would print its tags as text.

**What is checked.** The checks are HTML's grammar for a name and the shape of a CSS declaration,
never a list of known names, so a framework's own attributes — `x-data`, `@click`, `:class`, `hx-get`
— are written like any other.

- **A name** is not empty and has no ASCII whitespace, control character, `"`, `'`, `<`, `>`, `/`,
  `=` or `` ` ``.
- **`on*` and `srcdoc`**, compared without case, are never written. An `on*` value is JavaScript and a
  `srcdoc` value is a whole HTML document, and escaping makes neither safe. An attribute a framework
  runs as code, such as `@click`, is that framework's sink, and nothing here can tell it from data.
- **A `tainted` name** is refused where the compiler sees it. A name picks what its value is, code or
  data, so it is a sink (`rule:security/sink-predicate`) and only the value is laundered. A `tainted`
  key of a map written as an array literal at a call to `attributes` or `mergeAttributes`, or of a
  literal spread into one, is `E0401`. So is a `mixed` key there, because text out of `mixed` is `tainted`. **The bound:** a map in a variable is not refused. Its type,
  `array<tainted string>`, does not say whether its keys or its values are `tainted`
  (`rule:security/taint-propagation`), and the common map with a visitor's `href` has that same type.
  So a program that passes a map filled from outside, such as `Core\Request::queryParameters()`, lets
  a visitor choose names, and only the checks of a name above are made.
- **A class**, each token of a `class` string or each list entry, is not empty and has no ASCII
  whitespace or control character, so a list entry with a space throws: an entry is one class. CSS
  identifier rules do not apply, because `md:flex`, `w-1/2` and `2xl:p-4` are valid HTML classes.
- **An `id`** is not empty and has no ASCII whitespace or control character, as HTML requires.
- **A `style` declaration**, each list entry or each part of a string split on `;` outside quotes and
  parentheses, is a property name, a `:` and a value that is not empty. The property name is a CSS
  identifier or a custom property, `--gap`. A `{` or `}` outside quotes throws.

An invalid name, `on*` or `srcdoc` throws `LogicError`, because a name is always the program's own.
An invalid class, `id` or `style` value throws `RuntimeError`, because a value may come from data;
the message names the attribute and the first character that is wrong. That is the split
`rule:core-classes/ldap-error` already makes. An entry of a map written as an array literal, whose
key is a literal, is checked at compile time by the same code, and one that would throw is `E1023`
with the same message. A computed key or value is checked when the call runs.

**URL attributes.** `href`, `src`, `action`, `formaction`, `cite`, `poster`, `background`, `data`,
`codebase`, `manifest`, `icon`, `ping`, `xlink:href` and `srcset` hold URLs, and `ping` and `srcset`
hold several, each checked. A URL whose scheme is not on `SCHEMES` — `http`, `https`, `mailto`, `tel`,
the one list `Core\Html::sanitize` and `Core\Markdown` read (`rule:core-classes/html-sanitize`) —
leaves the whole attribute out, so a visitor's bad input never fails the request. The scheme is read as
`sanitize` reads it: tab, line feed and carriage return are removed first, and a `:` after `/`, `?` or
`#` is not a scheme. A relative URL and a scheme-relative `//host/x` are written, because
`https://host/x` is written too; only `sanitize` refuses a URL that names a host.

**`allowAnyUrl: true` writes every URL attribute as given**, still escaped: `javascript:`, `data:`,
`blob:` and an application's own `myapp:` alike, because they carry the same risk and one switch is
simpler than one per scheme. Two compile-time limits keep it explicit, both `E1024`:

- The option takes a literal `true` or `false`; a computed value does not compile, so a reader sees
  the choice at the call.
- A map whose type has a `tainted` element does not compile with `allowAnyUrl: true`. A visitor's
  `javascript:` URL is the attack the default stops. Element qualifiers are part of the array type,
  `array<string, tainted string>`, so the checker reads them from the argument's type. A map written
  as an array literal is read entry by entry, so a literal of the program's own text takes the option.

**How `mergeAttributes` merges.** The sets are read in order, and the answer keeps the order in which
each name first appears. For `class` and `style` the values join: a string and a list both become
list entries, written by `attributes` as above, and a later `null` adds nothing and removes nothing.
For every other name the later set's value replaces the earlier one, `false` and `null` included, so
`["disabled" => false]` after `["disabled" => true]` leaves it out. `mergeAttributes` checks nothing;
`attributes` checks the merged map, so each check has one home.

**What it costs** (`rule:programs/memory-priority`). `attributes` is one pass over the map that writes
the answer's bytes, and the checks are one scan of each name and value. `mergeAttributes` makes one new
array per call and copies no value but the classes it cuts out of a string. Each asks the memory limit
before it grows, because an escaped value is up to six times as long as its text. Both are per request
and freed with it; nothing is cached and nothing grows with traffic.

**Declined:**
- **A template that tracks HTML positions and checks `href="{$url}"` itself.**
  `rule:core-classes/html-template` declines it: the compiler would have to learn HTML.
- **CSS identifier rules for a class or an `id`.** They reject valid HTML that real pages use.
- **Refusing every map variable with a `tainted` element.** It would refuse every component that takes
  its caller's attributes and one visitor's link among them.
- **A stricter check at run time of the names in such a map.** Only a list of framework prefixes could
  tell `x-init` from `x-label`, and a framework it misses would look safe.
- **A list of known attribute names.** It breaks custom elements and every framework's attributes.
- **Checking CSS values**, such as `url(...)` inside `style`. Browsers run no script from CSS, and
  checking values needs a CSS parser.
- **Throwing on an unsafe URL.** A visitor's input would fail the whole request.
- **A `Core\Html\Attributes` class.** A map is what a program already builds, and the class would
  need its own sink row next to `Markup`.
- **`Markup` as a value.** Its bytes can end the attribute they are written into.
- **A leading space on the answer, so it goes straight after the tag name.** `<a<?= … ?>>` reads as
  a missing space, and an editor's HTML grammar reads `a<?=` as the tag's name and colours the rest
  of the tag as errors. The only output it saves is the space in `<a >` for an empty map.
- **`allowAnyUrl` as a list of allowed schemes.** A list moves the choice of which schemes are safe
  into every call, and a scheme a call allows carries the risk of all of them. One boolean keeps the
  choice to a single literal a reader sees at the call.
