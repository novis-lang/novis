- **A `--linux` run relinks the Linux `nvs` on every call, and Git Bash rewrites a Unix path passed
  to it.** In `allocator-returns-memory` stage 4, a `lsp-start --linux` warm start was cold: each
  sync rewrites the copy's `.git/index`, `crates/nvs-cli/build.rs` reruns on it, and the new build
  stamp discards the index file. `--exe /var/tmp/...` became `C:/Program Files/Git/var/tmp/...`.
  Run a series that shares one build inside the copy with `wsl.exe -e bash -lc "cd <mirror> && bun
  tools/nv/main.ts ..."`, and prefix a Linux path's call with `MSYS_NO_PATHCONV=1`.
  `until: gone crates/nvs-cli/build.rs:join("index")`
