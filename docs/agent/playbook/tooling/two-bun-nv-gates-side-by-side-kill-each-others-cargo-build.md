- **Two `bun nv` commands that build must not start side by side: the hang watch kills the one that
  waits.** In `security-claims-audited`'s stage 10, three `bun nv proofs --run` calls, and later `ci
  --check` beside `close`, waited 90 seconds on cargo's build lock. Each was reported as a `HANG:` and
  a red `build`, with no fault in the tree. Run `cargo build --profile proof --bin nvs` once, and then
  split `proofs --run --only <features>` over parallel calls. Run `ci --check` and `close` one after
  the other. See `tools/nv/cmd/proofs.ts`.
