- **Moving tests inside a feature's source file stales its website stamp, and `close` goes red.** In
  `route-path-rules`' fix pass, regrouping the moved-route tests in `crates/nvs-runtime/src/routes.rs`
  changed no behaviour, but `site --check stale` named the feature's page and `about.md`. Run
  `bun nv site --check stale` after any commit to a feature's source, test-only ones included, and
  reread and `bun nv site --stamp` what it names. See `tools/nv/cmd/site.ts`.
  `until: gone tools/nv/cmd/site.ts:--stamp`
