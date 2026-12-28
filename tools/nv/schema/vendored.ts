// What each patched crate under `vendor/` changes in its published release, `data/vendored.json`
// (`rule:packaging/a-dependency-move-proves-two-things`). `tools/nv/cmd/vendored.ts` compares the tree
// with it and with the release.

import { defineRecord, s } from "../lib/schema.ts";

export const vendored = defineRecord({
  name: "vendored",
  dir: "vendored",
  single: true,
  schema: s.object({
    crates: s.array(
      s.object({
        /** The folder under `vendor/`, which is the crate's name. */
        name: s.string(),
        version: s.string(),
        /** The SHA-256 of the published archive, as the index of crates.io states it. */
        release: s.string(),
        /** Each file that the release does not have, or has with another text. */
        patched: s.array(
          s.object({
            path: s.string(),
            /** The SHA-256 of our text, with LF line ends. */
            sha256: s.string(),
          }),
        ),
      }),
    ),
  }),
});
