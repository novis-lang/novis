Makes the PDF file of a document, and returns it with its page count.

`render` returns a `Rendered`. `bytes` is the PDF file, which you can send, save or attach to an
email. `pageCount` is the number of pages.

The result also lists what `render` could not draw:

- `dropped` lists the CSS it does not support. It also lists each name in `font-family` that has no
  font, such as a typo. A font must come from `@font-face` or be a built-in font.
- `missingGlyphs` lists the text that no font has.
- `overflows` lists each text that did not fit in its place. The place can be a header or a footer. It can be
  a `<slot>` in a table row, a place that the function you give to `withSlots` fills. It can also be a box that `@page` puts in the margin of
  the page, such as `@top-right`.

`render` does not throw an error for these, so check the lists in a test.

A render reads no file, no network and no clock. The same document always gives the same bytes. A
render has the memory and time limits of its request. Tables, flex containers and grid containers
may be nested 32 levels deep. A deeper document throws a `LogicError`.

An image with more pixels than `max_pixels` in the block `[image]` of `nvs.toml` throws a
`ParseError`. The default allows about 25 million pixels. A JPEG image in an `<img>` has no such
limit.

**The examples below** make a shipping label with a barcode and list what a render could not draw. The
last one puts a contract and its terms into one file.
