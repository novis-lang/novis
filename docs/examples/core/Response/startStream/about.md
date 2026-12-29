Starts a response body that your program sends in parts. `startStream` returns a
`Core\Response\Stream`, and you call its `write` method once for each part. Use it for a large
export, the progress of a long job, or a video.

`$contentType` becomes the `Content-Type` header, so text from a visitor (a `tainted` value) is a
compile error.

The status and the headers are sent when you call `startStream`, so set them first. The body ends
when the program ends. Do not use `echo` in the same response.

Give `$length`, the size of the whole body, when you know it. A browser can then ask for one part,
for example to seek in a video. The stream's `offset()` and `length()` return its start and size.

`$etag` is a version of the body, such as `v2`. A browser that resumes a download of an old version
gets the whole body again.

Give `$mustEnd`, a name for the body, when a body with a missing part is useless, such as a ZIP file.
Your program must then call `end()` after the last part. If it stops before that, the browser shows a
failed download, and the error log shows at most 1024 bytes of the name.
