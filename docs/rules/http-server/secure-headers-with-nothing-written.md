Every response the server writes carries `X-Content-Type-Options: nosniff`, a
`Content-Security-Policy` of `frame-ancestors 'none'`, and `Referrer-Policy:
strict-origin-when-cross-origin`, with no `[http.headers]` block present. The block's fields are
the shipped values, and a written block is read field by field: `false` or the empty string drops
a header, and a value the wire cannot carry falls back to the shipped default rather than to
nothing.

Three answers are outside the block. The `[metrics] listen` socket sends the shipped set, because the
block is the policy of an application's pages. A head the server refuses before it knows the scheme
gets the set without HSTS. An answer `hyper` writes itself, to bytes that are no request head, has no
body and none of these headers, and its connection closes.

There is no default `Content-Security-Policy` beyond `frame-ancestors`. A `default-src` policy
that is wrong breaks the page silently and is the most abandoned security header there is, while
a policy that is right is application-specific; `frame-ancestors 'none'` is the one directive
safe for every application, because it governs who may frame the response rather than what the
response may load. The XSS half of what a CSP buys is closed structurally by
`rule:core-classes/html-auto-escape`, which does not depend on being configured.

A header the response already wrote is left alone
(`rule:http-server/policy-headers-are-runtime-class-and-setheader-wins`), and HSTS is the one
member of the set with a condition of its own (`rule:http-server/hsts-follows-the-effective-scheme`).

**Declined:**
- **A full default `Content-Security-Policy`.** A wrong CSP breaks the page with no diagnostic,
  which is how CSP gets disabled for good after one incident. Framing is the safe subset, and it is
  the one shipped; a further default waits for a shape that is safe for every application.
- **A nonce or hash the server adds to every `<script>`, `<style>` and inline handler the developer
  wrote.** Escaped holes already keep injected markup out of a page
  (`rule:core-classes/html-auto-escape`), so it would add protection only to a hole in a URL, an
  `on*` handler or a script body. Finding those needs the HTML position model
  `rule:core-classes/html-template` declines, and a fragment fetched by script carries its own
  response's nonce, which never matches the page's.
