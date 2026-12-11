A `[[server.mount]]` carries no `mode`, no limits and no capabilities. Its key set is closed — `prefix`, `host`, `scan`, `entry`, `origin`, `canonical` and `name` — and those keys say where a request arrives, which file answers it, which mount is the main way in to that file (`rule:http-server/a-canonical-mount-breaks-a-tie`), and what the program calls the door. Everything about what the code answering it *may do* belongs to the `[[app]]` block, keyed on the entry file path (`rule:config/a-mount-routes-and-an-app-block-sets-policy`, `rule:config/an-application-is-its-entry-file-path`).

```toml
[[server.mount]]
prefix = "/shop"                      # routing
entry  = "shop/public/index.nvs"

[[app]]
root = "/srv/www/shop"                # policy
mode = "production"
```

The two usually cover the same tree, and that is the intended shape. An application's identity is its entry file path, not its mount, so `nvs run` on the command line has one too and per-app configuration is reachable with no server at all. A mixed-application host — production by default, each application selecting its own mode — is expressed here, not in a mount key (`rule:http-server/the-mode-ceiling-defaults-to-the-startup-mode`).

**`name` says which door a request came through, and the program decides what that means.** It is operator-written, so `Core\Request::mount()->name()` returns it as a plain `string` and never `tainted` (`rule:routing/a-request-reads-its-mount`). A scanned block may write `{1}` and `{1:lower}` in it on the rule `origin` uses. After expansion a name is ASCII letters, digits and `_`, not starting with a digit, and no two rows of the table share one. A `scan` whose `name` has no capture is therefore refused once its glob matches a second entry. Each check runs at boot and at every reload, where the rows are expanded, and refuses the boot or leaves the row out of a reload as every mount check does. Cost: one string per named row per expansion, nothing per request.

**Declined:**
- **A `mode`, limits or capabilities on the mount.** The `[[app]]` block owns those facts, and a second home for them is worse than none.
- **`[server.mount.settings]`, settings written on a mount.** It is a second home for what the `[[app]]` block owns, and a program that needs per-door behaviour reads `name` and decides for itself.
- **`[[app]] mount = "..."`, an `[[app]]` block keyed on a mount.** `nvs run` has no mount, so `nvs run` and `nvs serve` would see different applications for one entry file (`rule:config/an-application-is-its-entry-file-path`).
