// Every record type, in one list. The index builds a table for each, `nv check` checks each, and
// `bun nv render` writes each one's JSON Schema to `data/schema/`. A type is declared in a file of its
// own beside this one, with `defineRecord` from `../lib/schema.ts`, and added here.
//
// A file under `data/` belongs to the first type in this list whose directory and `idOf` accept it.
// Two types share a directory only where their `idOf`s split it: a topic and its rules.

import type { RecordType } from "../lib/schema.ts";

import { gap } from "./gap.ts";
import { helpBacklog, introBacklog, proofPolicy, proofSkip, released, reviewBaseline, reviewed } from "./proofs.ts";
import { referenceChapter } from "./reference.ts";
import { rule } from "./rule.ts";
import { securityClaims } from "./security-claims.ts";
import { sharedState } from "./shared-state.ts";
import { topic } from "./topic.ts";
import { vendored } from "./vendored.ts";

export const RECORDS: RecordType<any>[] = [
  topic,
  rule,
  gap,
  referenceChapter,
  proofPolicy,
  proofSkip,
  helpBacklog,
  introBacklog,
  released,
  reviewed,
  reviewBaseline,
  sharedState,
  securityClaims,
  vendored,
];
