// The register of every path that could break a claim of `SECURITY.md`, `data/security-claims.json`
// (`rule:security/a-claim-lists-its-paths`). `tools/nv/cmd/security-claims.ts` holds it to the claims
// and to the tables the code reads, and says what a table and a guard are.

import { defineRecord, s } from "../lib/schema.ts";

export const securityClaims = defineRecord({
  name: "security_claims",
  dir: "security-claims",
  single: true,
  schema: s.object({
    rows: s.array(
      s.object({
        /** The bold title of the claim's bullet in `SECURITY.md`. */
        claim: s.string(),
        /** The table the path is a row of. A row with none has `at`. */
        table: s.optional(s.string()),
        /** The file or folder of a path that is in no table. */
        at: s.optional(s.string()),
        path: s.string(),
        state: s.enum("unexamined", "guarded"),
        /** What goes red when the path breaks the claim: `test:`, `case:`, `fuzz:` or `check:`. */
        guards: s.optional(s.array(s.string())),
      }),
    ),
  }),
});
