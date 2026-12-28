Makes the PDF file of a document.

`render` returns a `Rendered`. `bytes` is the PDF file, and `pageCount` is the number of pages.

The result also lists what `render` could not draw:

- `dropped` lists the CSS it does not support. It also lists each name in `font-family` that has no
  font, such as a typo. A font must come from `@font-face` or be a built-in font.
- `missingGlyphs` lists the text that no font has.
- `overflows` lists each text that did not fit in its place. Examples are a header, a footer, a
  `<slot>` in a table row and a box in the margin of the page.

`render` throws no error for these, so check the lists in a test.

A render reads no file and no network. The same document always gives the same bytes. A render has
the memory and time limits of its request. Tables, flex containers and grid containers may be nested
32 levels deep. A deeper document throws a `LogicError`.

An image with more pixels than `[image] max_pixels` in `nvs.toml` throws a `ParseError`. The default
allows about 25 million pixels. A JPEG image in an `<img>` has no such limit.
