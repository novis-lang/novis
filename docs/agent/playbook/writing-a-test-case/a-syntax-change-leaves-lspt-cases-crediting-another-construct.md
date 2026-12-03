- **A syntax change leaves the `.lspt` cases written in the old form passing, and empties their
  cells of `crates/nvs-lsp/tests/coverage.rs`'s matrix.** In `back-end-costs-what-changed` stage 9,
  four cases still wrote `autoload 'X' from 'src';` after the call form landed. Each still answered
  `none` or its refusal, so the corpus passed, but the cursor no longer sat in an `AutoloadDecl` and four
  requests showed empty at `AutoloadDecl`. When a goal changes a construct's syntax, grep
  `tests/lsp/` for the old form and rewrite every case in the same slice.
  `until: gone crates/nvs-lsp/tests/coverage.rs:empty cell`
