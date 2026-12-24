Returns the text of one page of a PDF file.

`text` takes a page number. Pages count from 1. The result is the text of that page, in the order
the file stores it. Each line of the page is one line of the result. Tables and columns are not
rebuilt, so the text of two columns can be mixed.

`Reader::open` reads the file into memory once and keeps it there until the request ends. `text` uses
the file in memory, so you can call it for many pages.

Page 0 and a page past the end of the file throw a `LogicError`.

The content of a page is often compressed. By default, a page throws a `ParseError` if its content
decompresses to more than 64 MB, or to more than 1000 times its compressed size. If a page shows
the same logo ten times, its size counts ten times. The settings `[limits] max_decompressed` and
`[limits] max_decompression_ratio` change the two numbers.

**The examples below** print the text of each page, show the error for a page past the end, and
find the line with the total on an invoice.
