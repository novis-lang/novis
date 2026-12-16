// `bun nv cvss`: a CVSS 4.0 vector's score, and the scores of the security fixes the next release lists
// (`rule:security/a-security-fix-carries-a-cvss-4-0-vector`). `lib/cvss.ts` computes the score as FIRST's
// reference calculator does, and `lib/changes.ts` holds each fix's vector on its `changes.json` entry.
//
//     bun nv cvss CVSS:4.0/AV:N/AC:L/AT:N/PR:N/UI:N/VC:N/VI:N/VA:H/SC:N/SI:N/SA:N
//                         the score, the severity, the macrovector and FIRST's calculator link
//     bun nv cvss --list  every `security: true` entry of changes.json with its score, highest first:
//                         the list the next release's notes print, and what each advisory states
//
// A vector that does not parse is exit 1 with each problem named. `--list` is exit 1 when an entry has
// no vector or one that does not parse; `bun nv site --check changes` runs the same check.

import { ROOT } from "../lib/paths.ts";
import { readChanges } from "../lib/changes.ts";
import { calculatorUrl, label, score, type Scored } from "../lib/cvss.ts";

export const summary = "a CVSS 4.0 vector's score, and the next release's security fixes: nv cvss VECTOR | --list";

const USAGE = "usage: nv cvss VECTOR... | --list";

function print(s: Scored): void {
  console.log(`${s.vector}\n  ${s.nomenclature} ${label(s)}   macrovector ${s.macrovector}\n  ${calculatorUrl(s.vector)}`);
}

export async function run(args: string[]): Promise<number> {
  if (args.length === 0 || args.some((a) => a === "-h" || a === "--help")) {
    console.log(`${summary}\n${USAGE}`);
    return args.length === 0 ? 2 : 0;
  }
  if (args[0] === "--list") {
    const rows = readChanges(ROOT).entries.flatMap((e, i) => (e.security ? [{ e, i }] : []));
    if (rows.length === 0) {
      console.log("cvss: no entry of changes.json is a security fix");
      return 0;
    }
    let bad = 0;
    const scored: { s: Scored; text: string; i: number }[] = [];
    for (const { e, i } of rows) {
      const s = e.cvss === undefined ? { problems: ["has no `cvss` vector"] } : score(e.cvss);
      if ("problems" in s) {
        bad += 1;
        console.log(`changes.json entry ${i + 1}: ${s.problems.join("; ")}\n  ${e.text}`);
      } else scored.push({ s, text: e.text, i });
    }
    scored.sort((a, b) => b.s.score - a.s.score || a.i - b.i);
    for (const { s, text, i } of scored) console.log(`${label(s).padEnd(13)} entry ${i + 1}  ${s.vector}\n  ${text}`);
    return bad ? 1 : 0;
  }
  let bad = 0;
  for (const text of args) {
    const s = score(text);
    if ("problems" in s) {
      bad += 1;
      console.log(`${text}\n${s.problems.map((p) => `  ${p}`).join("\n")}`);
    } else print(s);
  }
  return bad ? 1 : 0;
}
