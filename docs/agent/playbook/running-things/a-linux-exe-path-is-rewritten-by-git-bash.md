- **Git Bash rewrites a Linux `--exe` path given with `--linux`.** In `allocator-returns-memory`
  stage 2, `bun nv serve-mem --linux --exe /var/tmp/nvs-allocator-baseline/nvs` reached WSL as
  `C:/Program Files/Git/var/tmp/...` and failed after a five-minute WSL build, twice. Prefix the call
  with `MSYS_NO_PATHCONV=1`; `bun nv lsp-start --linux --exe` is the same. See
  `tools/nv/cmd/serve-mem.ts`.
  `until: gone tools/nv/cmd/serve-mem.ts:--exe`
