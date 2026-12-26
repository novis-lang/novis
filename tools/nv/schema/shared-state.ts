// The register of every value of the shipped crates that can outlive a request, `data/shared-state.json`
// (`rule:concurrency/cross-request-state-is-explicit`). `tools/nv/cmd/shared-state.ts` holds it to the
// sources, and says what counts as a site.

import { defineRecord, s } from "../lib/schema.ts";

export const sharedState = defineRecord({
  name: "shared_state",
  dir: "shared-state",
  single: true,
  schema: s.object({
    rows: s.array(
      s.object({
        file: s.string(),
        /** The value's name in the source, behind its function or module where the file has two of it. */
        name: s.string(),
        has: s.string(),
        life: s.enum("process", "core", "request", "test"),
        /** What resets it, and when. A `request` row always has one. */
        reset: s.optional(s.string()),
        /** Each function that fills a set-once value with something of its caller, as `<file>::<function>`. */
        set_by: s.optional(s.array(s.string())),
        /** Each function that names a private value, as `<file>::<function>`, where somebody read all of them. */
        used_by: s.optional(s.array(s.string())),
      }),
    ),
  }),
});
