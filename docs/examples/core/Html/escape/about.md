Makes a text safe to show on an HTML page.

`Core\Html::escape` writes the five characters `&`, `<`, `>`, `"` and `'` as character references.
A browser shows them as text and never reads them as tags. It always escapes all five, so the
result is safe inside an element and inside an attribute value. A direction control (a Unicode
character that changes the direction of the text) that is never closed is replaced with `�`. So it
cannot reverse the text after it.

The result is a `Core\Html\Markup` value, not a `string`. A page writes a `Markup` value exactly as
it is. So a page does not escape the result a second time. Text from a visitor is `tainted` (it came from outside the
program), and `escape` is how such a text goes into a page.

To write a whole attribute, use `Core\Html::attributes`. It writes the name and the quoted value.
It also checks URL attributes such as `href`, and leaves out a link that starts with `javascript:`.
`escape` does not check URLs.

**Good to know:** a text that already contains `&amp;` is escaped again, and becomes `&amp;amp;`.
