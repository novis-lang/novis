Before any pixel buffer is allocated, the component reads the **declared** dimensions — width times
height, the declared canvas for an SVG, the selected page's box at the requested resolution for a
PDF — and refuses an image over `[image] max_pixels` with a throw naming the cap and the declared
size. A decompression bomb is refused from what the file claims, never discovered by exhausting
memory. An animation's cost is the sum of its frames: width times height times the frame count the
header states is held to the cap before any frame decodes, whether the plan decodes every frame or
the first one. One cap bounds a request however many frames a file claims, where a cap per frame
would let a thousand-frame file take a thousand frames. A lossy WebP frame also states its own size,
and `image-webp` decodes it in full before it compares that size with the canvas, so each such frame
is held to the cap by its own header too.

**A PDF render holds each raster image the document shows to the same cap**, before it decodes: a PNG,
GIF or WebP in an `<img>` or a background, any raster image inside an SVG or a nested SVG, and a PNG
glyph of an `@font-face` font. A GIF's first frame and a WebP's lossy frame count with their own size.
A JPEG in an `<img>` or a background is copied into the file compressed and is not checked. One inside
an SVG is, because an SVG filter decodes it. An SVG compressed with gzip inside an SVG throws, because
its reader expands it with no bound. The cap is per image and not per document: each picture is decoded
and compressed again before the next one, and its pixels are freed then. The error is a `ParseError`
that names the image and `[image] max_pixels`, as for every other asset a render cannot use. A render
has no option for a lower cap, because its assets are the program's own choice.

It is a throw rather than a resource-limit fatal, because a rejected upload is an ordinary outcome
the application answers with a status code. A call may pass its own cap **only to lower** it, the
same monotone rule extension manifests take.

Bytes that are not an image the roster decodes throw a parse error; a codec fault beyond that is a
trap the sandbox contains, and it throws `ExtensionError` (`rule:packaging/a-guest-crash-throws`).

What it spends, per request that calls the component: the encoded input, at most two images at the
cap — source and result, 192 MB worst case at RGBA8, however the pixels split into frames — and the
encoded output, all charged to the
calling request's memory cap (`rule:packaging/a-guest-runs-under-the-requests-budget`), and none of
which outlives the request. There are no threads in a guest, so a bulk import parallelises across
coroutines and cores rather than inside one call.

The cap is `[image] max_pixels`, the block's only key. It is `System` and reloads, and with nothing
written it is `"24M"`, read in the size grammar every other key of the file uses, so `M` is 2²⁰
pixels. `false` and zero are refused where they are written, because neither is a cap.

The key is `nvs_config::image` (`crates/nvs-config/tests/directives.rs`), and the image component's
`run` checks a header against a cap before it decodes, counting every frame of an animation
(`crates/nvs-ext/tests/image_decode.rs`). The
host sets every encoded source's `maxPixels` to the smaller of the call's and the key's value in the
request's snapshot before the call crosses (`nvs_ext::builtin::cap_pixels`), so the `{maxPixels}`
option of `Image::open` lowers the cap and never raises it
(`tests/conformance/novis/image-a-bomb-is-refused-before-it-is-decoded.nvst`). It sets a render's
`maxPixels` the same way. `extensions/pdf/src/pixels.rs` is the check, and `extensions/pdf/tests/images.rs`
holds each way to a decoder to it
(`tests/conformance/novis/pdf-an-image-over-the-pixel-cap-throws.nvst`).
