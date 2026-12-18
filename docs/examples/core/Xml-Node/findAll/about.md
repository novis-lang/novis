Returns every element inside this node that matches a CSS selector, as an array. The elements are in
the order of the document, and each one is in the array once. If nothing matches, the array is empty.

The selectors are the same as for `find`. You can use a tag name, `*`, `#id`, `.class`, `[name]` and
`[name=value]`. A space finds an element at any depth inside another one. `>` finds an element
directly inside another one. A selector has at most 64 parts.

The search does not include the node itself. Every part of the selector must match an element inside
it.

Any other selector is an error. In a string literal, it does not compile. A selector that your program
builds while it runs throws a `RuntimeError`. A `tainted` string, which is text from outside the
program, is not allowed.

Use `find` if you need only the first match. It stops there and does not read the rest of the
document.

**The examples below** list the headings of a page, compare a space with `>`, and read the links in
the navigation of a page.
