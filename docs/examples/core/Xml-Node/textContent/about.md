Returns all the text inside a node, at every depth, as one string. The texts are joined in the order
of the document. For `<p>Hello <b>world</b></p>`, the result is `Hello world`.

`text` is different. It returns the text of one node only, so for an element it returns an empty
string.

The spaces and line breaks of the document are kept. Use `Core\Str::trim` to remove them at the start
and the end. Text in a CDATA section is included. CDATA is a way to write `<` and `&` without entities
such as `&amp;`. The content of a `<script>` or `<style>` element is included too. Comments and
processing instructions such as `<?print fast?>` inside the element are left out.

You can also call it on a text node, a comment or a processing instruction. Then the result is the
same as `text`. The result is `tainted`, which means that it came from outside the program.

**The examples below** compare `textContent` with `text`, show what is kept and what is left out, and
read the titles of a news feed.
