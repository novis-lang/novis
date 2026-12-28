The first `Core\Session` call of a request accepts a presented id only if its own store issued it
and it is still live, and so does `openWithIdentifier`. An unknown, expired or attacker-minted id is discarded and a fresh, empty session is opened in
its place. Its new id is drawn when something is first written to it
(`rule:core-classes/a-session-opens-on-its-first-use`), so the presented id is never used.
There is no toggle, no ini, no option, on the security priority: an off switch for fixation
resistance is a security default traded for nothing. So no deployment's configuration turns this off.

An id the store did issue is accepted from whoever presents it, so a host that can write a cookie for
this one, such as a sibling subdomain, could plant the id of its own live session. **Over HTTPS the
default cookie name is therefore `__Host-nvsid`**, which a browser takes from this host alone, and the
plain `nvsid` is not read there. `nvs_stdlib::session::cookie_in` is the one place that chooses the
name, and the CSRF door asks it too. `a_session_planted_by_a_sibling_host_is_not_opened_over_https`
proves it. A session cookie with that prefix always goes out `Secure` with `Path=/`, whatever a request
sets for `[http.cookies]`.

**The bound.** The default stays `nvsid` where a browser would not keep the prefixed name: over plain
HTTP, and where the file writes `secure = false` or another `path` in `[http.cookies]`. A TLS proxy that
`trusted_proxies` does not name counts as plain HTTP, because the server cannot see its TLS. A name the
operator writes is used as it is. In each of these `Core\Session::regenerate` at the sign-in is what
ends a planted session's use for fixation.

**Declined:**
- **`__Host-nvsid` on every request.** The runtime hides a prefixed name over plain HTTP
  (`rule:errors/cookie-name-bytes`), so no session would work in development or behind a proxy that
  `trusted_proxies` does not name.
- **An error at boot where `[http.cookies]` rules the prefix out.** It would refuse a correct
  deployment of two applications under two paths of one host.
- **The prefix in front of a name the operator wrote.** The cookie would have a name that nobody
  configured.

A store row belongs to one application: the innermost `[[app]]` block that matched the request, the
one `crate::cache::application` reads. An id that another application's row holds is absent, so a
session one mount issued is never opened under another mount that shares the store. Both stores key
the row by the application and the id (`rule:http-server/no-session-block-means-the-data-folder-store`).
`nvs_stdlib::session`'s test `a_session_one_application_wrote_is_absent_in_another_on_every_store`
and `per_mount_config`'s `two_mounts_do_not_open_each_others_sessions` prove it.

It follows that the session store must be able to answer "did I issue this id". A store that holds
nothing, such as a signed cookie carrying the record itself, cannot answer it and so cannot be the
session store (`rule:core-api/session-roster`). `nvs_stdlib::session`'s test
`the_first_use_opens_a_held_record_and_a_fresh_one_for_an_id_the_store_does_not_hold` presents a forged id
and gets a fresh session that does not carry it.
