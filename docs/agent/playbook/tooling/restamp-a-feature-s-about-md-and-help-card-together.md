- **Restamp a feature's `about.md` and its help card together, after the last edit to either.**
  The `about.md` stamp hashes the card, and the help stamp hashes the `about.md`, so an edit to one
  after its stamp leaves the other stale, and `close` goes red on `site stale` and `site review`.
  Run `bun nv site --stamp <about.md> 'help:<id>'` in one call, then `--review --stamp` and
  `--questions --stamp` for what it names; see `tools/nv/lib/texts.ts`. until: manual
