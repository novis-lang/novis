Returns the first element inside this node that matches a CSS selector. The search goes in the order
of the document. If nothing matches, the result is `null`.

These selectors are allowed:

| Selector | What it finds |
|---|---|
| `h2` | an element with this tag name |
| `*` | any element |
| `#main` | an element whose `id` is `main` |
| `.note` | an element with the class `note` |
| `[href]` | an element that has the attribute `href` |
| `[lang=en]` | an element whose attribute `lang` is `en` |
| `h2.note` | an element that matches both parts |
| `nav a` | an `a` at any depth inside a `nav` |
| `ul > li` | an `li` directly inside a `ul` |

Other CSS selectors, such as `:first-child` or a list with a comma, are not allowed. Put a value in
quotes if it has spaces or starts with a digit: `[id="7"]`. A selector has at most 64 parts. Upper
and lower case are different, so write HTML tag names in lower case.

The node you search in is never a result. Every part of the selector must match an element inside
it. `$section->find('section > h2')` does not count `$section` itself.

A wrong selector in a string literal does not compile. A wrong selector that your program builds
while it runs throws a `RuntimeError`. The selector cannot be a `tainted` string, which is text from
outside the program.

**The examples below** find the first heading of a page and use each kind of selector. The last one
reads the title and the description of a web page.
