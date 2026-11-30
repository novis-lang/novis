- **A candidate CI run is a dispatch, because this token cannot open a pull request.** `gh pr create`
  fails with "does not have the correct permissions to execute `CreatePullRequest`", while a branch
  push works. `ci.yml` takes `workflow_dispatch`, so push to a branch, run `gh workflow run ci.yml
  --ref <branch>`, wait with `gh run watch <id>`, then `git push origin --delete <branch>`. In
  `allocator-returns-memory` stage 2 the run also showed another commit's website reds; `bun nv
  site --check ...` and `bun nv rules --render --check` before the push catch those. See `.github/workflows/ci.yml`.
  `until: gone .github/workflows/ci.yml:workflow_dispatch`
