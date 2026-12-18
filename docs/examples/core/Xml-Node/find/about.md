Returns the first element inside this node that matches a CSS selector, or `null`.

| Selector | The element |
|---|---|
| `h2` | has this tag name |
| `*` | is any element |
| `#main` | has this `id` |
| `.note` | has this class |
| `[href]` | has this attribute |
| `[lang=en]` | has this attribute value |
| `h2.note` | matches both parts |
| `nav a` | is an `a` at any depth inside a `nav` |
| `ul > li` | is an `li` directly inside a `ul` |

Put a value in quotes if it has spaces or starts with a digit: `[id="7"]`. Write HTML tag names in
lower case. A selector has at most 64 parts.

The search does not include the node itself. `$section->find('section > h2')` needs another `section`
inside `$section`.

Any other selector is an error, for example `:first-child`. In a string literal, it does not compile.
A selector built at run time throws a `RuntimeError`. A `tainted` string, which comes from outside the
program, is not allowed.

**The examples below** find a heading, use each kind of selector, and read parts of a web page.
