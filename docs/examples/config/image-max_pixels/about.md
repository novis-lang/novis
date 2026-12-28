The most pixels `Novis\Image` and `Novis\Pdf` decode in one image.

Before `Novis\Image` decodes an image, it reads the width and height from the file's header. If
width times height is more than `max_pixels`, the call throws a `RuntimeError`, and nothing is
decoded. For an animation, the pixels of every frame count. This protects the server from a
decompression bomb: a small file that contains a huge image.

`Document::render` of `Novis\Pdf` checks the images of a document in the same way. An image over the
limit throws a `ParseError`. There is one exception: a JPEG image in an `<img>` is not checked.
`render` copies the JPEG file into the PDF file and does not decode it.

The value is a number of pixels. `K` means 1,024 and `M` means 1,048,576, so the default `"24M"` is
25,165,824 pixels. `false` and `0` are not allowed.

A program cannot raise this limit. A call to `Image::open` may set a lower limit with the option
`maxPixels`, and a higher value has no effect.

**The example below** decodes a small upload and stops a huge one, with the limit set to `"1K"`.
