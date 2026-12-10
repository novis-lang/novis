- **A script that rewrites a goal's `### State` to `### Backlog` by the first `### Backlog` it finds
  duplicates the file, because § *What stops it* names `### Backlog` in its prose.** The cut then
  starts after its end, and `looper lint` passes the doubled file. Search from `## Handoff`
  onwards, or use `looper wrap`'s `## handoff` section, which writes `docs/goals/<slug>.md` safely.
