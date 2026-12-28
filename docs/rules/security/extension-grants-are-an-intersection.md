What an extension may read, write or call at a given moment is the **intersection** of three sets,
each of which only narrows: what the operator grants on the extension's own `[[extension]]` entry, what
the extension's manifest declares it needs, and what the calling code holds at the call.

The third set has two halves. **The caller's `[grants]` line is asked while compiling**: a call to
any method of an extension's class needs every capability its manifest's `requests` imply, `fs.read`
for a `read` list, `fs.read` and `fs.write` for a `write` list and `net.connect` for a `connect`
list, because a manifest requests for the whole component. A manifest that requests nothing needs
no line, and a package may call it with an empty one. `nvs ext inspect` prints the capabilities a
calling package needs. **The caller's run-time grant is asked when the instance is made**, as below.

```toml
[[extension]]
path   = "geo.nvsx"
sha256 = "…"
grants = { read = ["data/geo/"], write = [], connect = ["tiles.example.com"] }
```

`read` and `write` name filesystem roots under the `fs.read` and `fs.write` capabilities, and become
`wasi:filesystem` preopens, opened read-only and read-write; `connect` names hosts under `net.connect`,
and governs `wasi:http`'s outgoing handler. Relative roots resolve against the file the entry is
written in (`rule:config/a-relative-path-resolves-against-the-file-it-is-written-in`). No other
capability can be granted to a guest.

An entry with no `grants` holds no I/O, whatever its manifest requests, and `nvs ext inspect` prints
what a manifest requests so the operator can read it before writing a grant. An extension never acts
with more authority than the code that called it, so a request narrowed by an isolate or by its
namespace stays narrowed through the extension. The preopens are computed per instance from the
request's own configuration snapshot (`rule:security/capability-question-is-grant-and-scope`), and a
path is canonicalised and prefix-checked as every `Core\IO` door does
(`rule:security/path-scope-canonicalise-then-prefix`).

The preopens are fixed when the instance is made, so a request tree keeps one instance of a class per
`grants:` narrowing that called it. A child script with a narrower `grants:` than its parent's gets an
instance of its own at its first call, and never reaches the one its parent made. Children with the
same narrowing share one.

- **Memory:** one more instance, and one more place in the host's pool, per distinct narrowing in a
  request that calls the extension; most requests have one.

The manifest's `read` and `write` lists say whether it asks for that kind at all, because an author
cannot know the operator's folders; its `connect` hosts are matched one by one. The caller narrows by
path: a root it holds inside an entry root replaces that root. A `write` root is opened read-write, so
the caller must hold both `fs.write` and `fs.read` over it.

**On disk.** `nvs_types::ext_lib::implied_capabilities` reads a manifest's requests into
capabilities, and `nvs_types::capability::reject_ungranted_call` asks them of the caller's line
(`crates/nvs-cli/tests/package_grants.rs`,
`tests/conformance/ext/a-package-calls-an-extension-only-with-its-capabilities.nvst`).
`nvs_config::tree::Grants` reads the entry's `grants`, refusing an unknown key,
and `nvs_config::extension::grants` makes its roots absolute against the file that wrote each list;
`env_hash` does not read it. `nvs_ext::grants::effective` computes the intersection
(`crates/nvs-ext/tests/grants.rs`) when an instance is made, from the entry's grants, the manifest
and the caller `nvs_ext::call::Budget::caller` names, which `nvs run` and `nvs serve` take from the
request's snapshot and its isolate's `grants:` list. `nvs-cli`'s `Calls` keeps one
`nvs_ext::call::Request` per narrowing (`crates/nvs-cli/tests/live_config.rs`). Each root of it is a preopen, and
`nvs_ext::wasi`'s filesystem resolves a guest's path under it one name at a time
(`crates/nvs-ext/tests/files.rs`). A path past 98,301 bytes answers `name-too-long`, each name that is
looked up asks the request's limits first, and the names below a missing folder are not looked up. No
epoch tick reaches a guest inside a host call, so a path of many names would otherwise hold its core past
`cpu_time`. `nvs_ext::wasi`'s outgoing handler refuses a host outside the
`connect` set before anything is sent, and the caller's `net.connect` is asked again by the client
that sends it, so the address policy, TLS trust and the proxy apply (`crates/nvs-ext/tests/http.rs`).
The `connect` set travels with the request (`nvs_ext::call::Outgoing::connect`), and
`nvs_stdlib::extension_send` refuses a redirect hop to a host outside it before the hop is resolved,
so a granted host cannot send the guest on to a host only the caller may reach.

**Declined:**
- **The caller's authority alone.** A malicious extension would hold everything the application
  holds.
- **The entry's grant alone.** A request narrowed by an isolate would widen again through the
  extension.
- **Swapping an instance's preopens at each call.** A guest keeps the descriptors it opened in
  a static, so a narrowed caller would still use one its parent's call opened under the wider
  grant.
