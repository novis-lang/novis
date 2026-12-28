Every decompression runs under an absolute output ceiling and a ratio of output to input, and a
call may lower either and raise neither. The two are one bound: an absolute ceiling alone is one
every request may reach whatever it sent, and a ratio alone lets a large input buy a proportionately
large output, so what a decode compares against is `min(input × ratio, ceiling)`.

`[limits] max_decompressed` and `[limits] max_decompression_ratio` carry the ceiling, default to
64 MiB and 1000:1, and are `System`-class — an operator's decision, never a request's. A call names
`$maxBytes` and `$maxRatio` to ask for less, and gets the smaller of the ask and the configured
value on each axis independently. 64 MiB is far above any document a request decompresses, such as
a JSON body, an HTML page, a spreadsheet or a CSV export, and below what a request may hold under the
default `[limits] memory`, so a breach is an error the request survives. 1000:1 is above every input
that is not built to compress: text under gzip runs about 3:1 to 8:1, JSON with repeated keys up to
about 60:1, and a log of near-identical lines into the low hundreds, while published bombs start
around 10,000:1. Neither key is under `[limits.hard]`, which bounds a value a request sets for
itself, and a request has no setting to lower them: the call's own arguments are that. **There is no spelling for an unbounded decompression**: not an
argument, since the largest `uint` is still clamped and `0` is a bound of zero; and not a
configuration, since `false` — which `rule:config/set-changes-only-listed-keys` reads as "no ceiling"
for the limits a request may raise — reads here as the shipped default, as a malformed value does. A
configuration that spells an unbounded decompression would be written once for a debugging session
and left in place.

A breach throws rather than truncating, because a truncated decompression that looks like success is
the failure this bound exists to prevent. The throw is a `ParseError` naming this rule, never an
`IOError`: a hostile archive and a failing disk are different questions, and a caller that cannot
tell them apart retries the one it should have refused. Its message names this rule, the half of
the bound that stopped the decode, and the two keys a call may lower. The bound is applied while the output grows
rather than to a buffer already allocated, so a bomb costs the ceiling and never the size its own
header claims.

`Core\Compress` and `Core\Zip` share this one rule, and `Core\Zip` applies it per entry *and* across
the archive — an archive whose entries are each within the bound and whose total is not is the same
attack one level up. The ceiling is what the archive's entries share. The ratio is each entry's own, so
`Core\Zip` refuses an archive that gives the same octets to two entries: the compressed sizes then add
up to no more than the archive, and its whole output is at most its size times the ratio. The check is
one sort of the central directory's own numbers and reads no local header.
This is why both classes are Tier 0 rather than sandboxed components
(`rule:core-api/tier-roster`): a sandboxed decoder gets a memory cap for free and this rule not at
all.

**A source read forward keeps a running ratio.** `Core\Compress::decompress` takes every source of
`rule:core-api/a-member-takes-the-source-the-program-holds`, and only a `bytes` value has its length
before the decode starts. Every other source, a file included, is bounded while it runs by the input
read so far: the output is at most that input times the ratio, plus a floor of 64 KiB, under the
ceiling. At its end the whole output is checked against the whole input, as for `bytes`. So a bomb in
an upload or a walk of chunks stops near its start, and a file's stated size is never taken as its
input. The floor covers a frame whose first part compresses far better than the rest, since a codec
reads its input ahead of its output.

**Held output and streamed output have a ceiling each, and both keep the ratio.** A held decode keeps
its whole output: `Core\Compress::decompress`, a decompressor's `finish`, `Core\Zip::read`, and a
spreadsheet part read whole. Its ceiling is `max_decompressed`, set against `[limits] memory`. A
streamed decode hands its output on a block at a time and never holds it: `Core\Zip::stream`,
`Core\Zip::extract` (`rule:core-classes/zip-reads-an-entry-as-a-stream`) and a spreadsheet sheet read
row by row (`rule:core-classes/spreadsheet-reads-as-a-stream`). Its ceiling is
`[limits] max_decompressed_streamed`, default 1 GiB. Output that is not held still lands somewhere,
usually the disk, and a ratio alone lets a 100 MB upload write 100 GB, so the ceiling makes what one
call writes a fixed number the operator chose. Concurrent requests multiply it, as they multiply
`[limits] upload_total`. The streamed ceiling a decode uses is
`max(max_decompressed_streamed, max_decompressed)`: an operator who raised the held ceiling has
accepted that much output from one call, and a streamed call that throws where a held one would not
is a surprise with no safety in it. The streamed key is `System`-class, not under `[limits.hard]`,
applied at a reload, and reads `false` and a malformed value as its default, all as its sibling
does. Each entry or part keeps the ratio as a running ratio while it decodes and in full at its end.
For `extract` the call's total is the whole archive. For `stream` it is the one entry. An
archive-wide total of a held read counts held parts only. The configured values reach a guest the
way `[image] max_pixels` does, clamped by the host before the call. A spreadsheet reader's message names
the part, the half of the bound that stopped it and the key that raises that half, and names no
rule: a program's caller reads it, and has no way to call with a lower bound. The PDF component's
`Reader::open`, `Reader::text` and `Pages::merge` decode every stream under both bounds, and the
attachments `Reader::open` holds count together against the ceiling. `Document::render` decodes a
PDF file the document places as an image under both bounds too, from the layout through the write
of the file, since the writer decodes the placed page's content to copy it. The host clamps the
bound in the render's options, as it does a reader's. Their message has the spreadsheet reader's
shape. A stream's decode stops as its output grows, in the repository's patched
`hayro-syntax` (`vendor/hayro-syntax`). Where a stream has a chain of filters, the ratio compares each
output with the stream's bytes in the file too, so a chain gets the ratio once. The component decodes no
image inside a PDF file: it is built without the image filters, because it reads text and copies pages
compressed, and a file states the size of its images itself. An attachment behind such a filter is left
out, as one that does not decode is.
`Reader::text` also gives the decodes of each page one shared allowance of `max_decompressed` bytes,
and each decode takes 1 KiB from it besides its bytes. A page decodes a form again each time it draws
it, so forms that each draw the next one twice would double the work at every level. The page's own
content streams share a second allowance of the same size. The width tables of a page's fonts take
their entries from the first one, in the patched `hayro-interpret` (`vendor/hayro-interpret`). A font
states them as ranges, so a few bytes would otherwise make billions of entries, and a range ends at
the largest character number the format has, 65,535.

A handler that needs a 200 MB archive entry streams it with `Core\Zip::stream` or writes it with
`extract`, under the streamed ceiling. `read` and `Core\Compress::decompress` refuse it until the
operator raises `max_decompressed` for that deployment. The defaults are chosen for the deployment
that has not thought about them.

- **Memory:** for a held decode, the output buffer, at most the smaller of the two numbers, held by
  the request that asked for it. The buffer asks `[limits] memory` before each growth, and so does the
  output of `Core\Compress::compress`. The codec's own window and tables are not asked for. A streamed decode holds nothing resident beyond one input window,
  one output block of 64 KiB each, and the inflater's state, whatever its ceiling. Nothing else
  outlives the call.

**Declined:**
- **An optional bound defaulting to unlimited, `?int $maxLength = null`.** The default of an optional
  bound is the whole decision, and `null` spells the wrong one.
- **The request's own `[limits] memory` as the only bound.** Reaching it stops the request and nothing
  catches that (`rule:errors/on-limit`), where a bomb should be an error the handler answers with a
  `400`. A heap ceiling also has no way to express a ratio.
- **A `Core\Compress\Bound` value object holding both numbers.** Two `uint` parameters carry the same
  two numbers without a class, a reference card and tests of their own.
- **The ratio alone for streamed output.** Output that is not held still fills a disk, and a ratio
  lets a large upload buy a proportionately large write with no absolute stop.
- **`max_decompressed` for held and streamed output both.** That key protects memory. Raising it for
  a large extraction also raises what `read` and `Core\Compress::decompress` may hold, and a breach
  then ends on the memory limit and not on a catchable `ParseError`. One key would have two jobs.
- **A ceiling on the image filters of the PDF component.** Each of the four decoders would need its own
  check before it allocates, inside third-party code, for pixels that no member returns.
- **Refusing early on the uncompressed size a frame or archive header declares.** The input's author
  wrote that number, so no member uses it, not even as a hint, and the output is measured as it grows.
