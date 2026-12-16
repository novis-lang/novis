// CVSS 4.0: a vector's score and severity, computed as FIRST's reference calculator computes them
// (https://github.com/FIRSTdotorg/cvss-v4-calculator, `cvss_score.js`). Every security fix carries a
// CVSS 4.0 base vector (`rule:security/a-security-fix-carries-a-cvss-4-0-vector`), and this file is the
// one place a score is computed from one: `bun nv cvss` prints it, `lib/changes.ts` checks each
// `security: true` entry's vector with it, and the release notes print the score beside the entry.
//
// **The algorithm is FIRST's, ported line for line.** A vector maps to one of 270 macrovectors (six
// equivalence classes, `EQ1`..`EQ6`); the macrovector's score comes from FIRST's table; the vector's
// distance below the highest vector of its macrovector is subtracted in proportion to the next lower
// macrovector's score. The port keeps the reference's quirks, because the score has to be the one every
// other calculator prints: when no highest vector of the macrovector bounds the scored vector, the last
// one tried is used, as the reference's loop leaves it.
//
// **The table, `SCORES`, is FIRST's `cvss_lookup.js` in its key order**: EQ1, EQ2, EQ3, EQ4, EQ5 and
// EQ6 from the most significant digit, with `EQ3 = 2` only beside `EQ6 = 1`. `test/cvss.test.ts` holds
// FIRST's published examples against it.
//
// The table, `MAX_COMPOSED` and `MAX_SEVERITY` are data from FIRST's calculator, under its licence:
//
//   Copyright (c) 2023 FIRST.ORG, Inc., Red Hat, and contributors. SPDX-License-Identifier: BSD-2-Clause.
//   Redistribution and use in source and binary forms, with or without modification, are permitted
//   provided that the following conditions are met: 1. Redistributions of source code must retain the
//   above copyright notice, this list of conditions and the following disclaimer. 2. Redistributions in
//   binary form must reproduce the above copyright notice, this list of conditions and the following
//   disclaimer in the documentation and/or other materials provided with the distribution.
//   THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR
//   IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND
//   FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR
//   CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
//   DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
//   DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER
//   IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT
//   OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

/** Each metric of a CVSS 4.0 vector, in the specification's order, with the values it may take. */
export const METRICS: [string, string[]][] = [
  // Base: exploitability.
  ["AV", ["N", "A", "L", "P"]],
  ["AC", ["L", "H"]],
  ["AT", ["N", "P"]],
  ["PR", ["N", "L", "H"]],
  ["UI", ["N", "P", "A"]],
  // Base: impact on the vulnerable system, then on subsequent systems.
  ["VC", ["H", "L", "N"]],
  ["VI", ["H", "L", "N"]],
  ["VA", ["H", "L", "N"]],
  ["SC", ["H", "L", "N"]],
  ["SI", ["H", "L", "N"]],
  ["SA", ["H", "L", "N"]],
  // Threat.
  ["E", ["X", "A", "P", "U"]],
  // Environmental.
  ["CR", ["X", "H", "M", "L"]],
  ["IR", ["X", "H", "M", "L"]],
  ["AR", ["X", "H", "M", "L"]],
  ["MAV", ["X", "N", "A", "L", "P"]],
  ["MAC", ["X", "L", "H"]],
  ["MAT", ["X", "N", "P"]],
  ["MPR", ["X", "N", "L", "H"]],
  ["MUI", ["X", "N", "P", "A"]],
  ["MVC", ["X", "H", "L", "N"]],
  ["MVI", ["X", "H", "L", "N"]],
  ["MVA", ["X", "H", "L", "N"]],
  ["MSC", ["X", "H", "L", "N"]],
  ["MSI", ["X", "S", "H", "L", "N"]],
  ["MSA", ["X", "S", "H", "L", "N"]],
  // Supplemental: no effect on the score.
  ["S", ["X", "N", "P"]],
  ["AU", ["X", "N", "Y"]],
  ["R", ["X", "A", "U", "I"]],
  ["V", ["X", "D", "C"]],
  ["RE", ["X", "L", "M", "H"]],
  ["U", ["X", "Clear", "Green", "Amber", "Red"]],
];

/** The eleven metrics every vector names. */
export const BASE = ["AV", "AC", "AT", "PR", "UI", "VC", "VI", "VA", "SC", "SI", "SA"];

/** The metrics past the base. A security entry's vector names none of them (`rule:security/a-security-fix-carries-a-cvss-4-0-vector`). */
export const NON_BASE = METRICS.map(([m]) => m).filter((m) => !BASE.includes(m));

export type Vector = Record<string, string>;

export type Severity = "None" | "Low" | "Medium" | "High" | "Critical";

export interface Scored {
  /** The vector with its metrics in the specification's order. */
  vector: string;
  score: number;
  severity: Severity;
  /** CVSS-B, CVSS-BT, CVSS-BE or CVSS-BTE: which metric groups the vector names. */
  nomenclature: string;
  macrovector: string;
}

const ORDER = new Map(METRICS.map(([m], i) => [m, i]));
const VALUES = new Map(METRICS);

/**
 * Parses `text`, a `CVSS:4.0/AV:N/...` vector. It returns the metrics it names, or the problems that stop
 * it: a prefix other than `CVSS:4.0`, a metric or value the specification does not have, a metric named
 * twice, and a base metric left out. The metrics may come in any order, as FIRST's own examples write
 * some of them, and `score` prints them in the specification's.
 */
export function parse(text: string): { vector: Vector } | { problems: string[] } {
  const problems: string[] = [];
  const parts = text.trim().split("/");
  if (parts[0] !== "CVSS:4.0") return { problems: [`a CVSS 4.0 vector starts with \`CVSS:4.0/\`, and this starts with \`${parts[0]}\``] };
  const vector: Vector = {};
  for (const part of parts.slice(1)) {
    const [metric, value, extra] = part.split(":");
    if (metric === undefined || value === undefined || extra !== undefined) {
      problems.push(`\`${part}\` is not \`METRIC:VALUE\``);
      continue;
    }
    const allowed = VALUES.get(metric);
    if (allowed === undefined) {
      problems.push(`\`${metric}\` is not a CVSS 4.0 metric`);
      continue;
    }
    if (!allowed.includes(value)) problems.push(`\`${metric}:${value}\`: ${metric} takes ${allowed.join(", ")}`);
    if (metric in vector) problems.push(`\`${metric}\` is named twice`);
    vector[metric] = value;
  }
  for (const metric of BASE) if (!(metric in vector)) problems.push(`the base metric \`${metric}\` is missing`);
  return problems.length ? { problems } : { vector };
}

/** The severity of a score, as the specification bands it. */
export function severity(score: number): Severity {
  if (score === 0) return "None";
  if (score < 4) return "Low";
  if (score < 7) return "Medium";
  if (score < 9) return "High";
  return "Critical";
}

// FIRST's `cvss_lookup.js`, in its key order (see the file comment). Each row is one (EQ1, EQ2) pair:
// 18 scores for EQ3 = 0, 18 for EQ3 = 1, and 9 for EQ3 = 2, each run in EQ4, EQ5, EQ6 order.
// prettier-ignore
const SCORES: number[] = [
  // EQ1 = 0, EQ2 = 0
  10, 9.9, 9.8, 9.5, 9.5, 9.2, 10, 9.6, 9.3, 8.7, 9.1, 8.1, 9.3, 9, 8.9, 8, 8.1, 6.8,
  9.8, 9.5, 9.5, 9.2, 9, 8.4, 9.3, 9.2, 8.9, 8.1, 8.1, 6.5, 8.8, 8, 7.8, 7, 6.9, 4.8,
  9.2, 8.2, 7.2, 7.9, 6.9, 5, 6.9, 5.5, 2.7,
  // EQ1 = 0, EQ2 = 1
  9.9, 9.7, 9.5, 9.2, 9.2, 8.5, 9.5, 9.1, 9, 8.3, 8.4, 7.1, 9.2, 8.1, 8.2, 7.1, 7.2, 5.3,
  9.5, 9.3, 9.2, 8.5, 8.5, 7.3, 9.2, 8.2, 8, 7.2, 7, 5.9, 8.4, 7, 7.1, 5.2, 5, 3,
  8.6, 7.5, 5.2, 7.1, 5.2, 2.9, 6.3, 2.9, 1.7,
  // EQ1 = 1, EQ2 = 0
  9.8, 9.5, 9.4, 8.7, 9.1, 8.1, 9.4, 8.9, 8.6, 7.4, 7.7, 6.4, 8.7, 7.5, 7.4, 6.3, 6.3, 4.9,
  9.4, 8.9, 8.8, 7.7, 7.6, 6.7, 8.6, 7.6, 7.4, 5.8, 5.9, 5, 7.2, 5.7, 5.7, 5.2, 5.2, 2.5,
  8.3, 7, 5.4, 6.5, 5.8, 2.6, 5.3, 2.1, 1.3,
  // EQ1 = 1, EQ2 = 1
  9.5, 9, 8.8, 7.6, 7.6, 7, 9, 7.7, 7.5, 6.2, 6.1, 5.3, 7.7, 6.6, 6.8, 5.9, 5.2, 3,
  8.9, 7.8, 7.6, 6.7, 6.2, 5.8, 7.4, 5.9, 5.7, 5.7, 4.7, 2.3, 6.1, 5.2, 5.7, 2.9, 2.4, 1.6,
  7.1, 5.9, 3, 5.8, 2.6, 1.5, 2.3, 1.3, 0.6,
  // EQ1 = 2, EQ2 = 0
  9.3, 8.7, 8.6, 7.2, 7.5, 5.8, 8.6, 7.4, 7.4, 6.1, 5.6, 3.4, 7, 5.4, 5.2, 4, 4, 2.2,
  8.5, 7.5, 7.4, 5.5, 6.2, 5.1, 7.2, 5.7, 5.5, 4.1, 4.6, 1.9, 5.3, 3.6, 3.4, 1.9, 1.9, 0.8,
  6.4, 5.1, 2, 4.7, 2.1, 1.1, 2.4, 0.9, 0.4,
  // EQ1 = 2, EQ2 = 1
  8.8, 7.5, 7.3, 5.3, 6, 5, 7.3, 5.5, 5.9, 4, 4.1, 2, 5.4, 4.3, 4.5, 2.2, 2, 1.1,
  7.5, 5.5, 5.8, 4.5, 4, 2.1, 6.1, 5.1, 4.8, 1.8, 2, 0.9, 4.6, 1.8, 1.7, 0.7, 0.8, 0.2,
  5.3, 2.4, 1.4, 2.4, 1.2, 0.5, 1, 0.3, 0.1,
];

/** The macrovectors in `SCORES`' order. */
function macrovectorKeys(): string[] {
  const keys: string[] = [];
  for (const eq1 of [0, 1, 2])
    for (const eq2 of [0, 1])
      for (const eq3 of [0, 1, 2])
        for (const eq4 of [0, 1, 2])
          for (const eq5 of [0, 1, 2])
            for (const eq6 of eq3 === 2 ? [1] : [0, 1]) keys.push(`${eq1}${eq2}${eq3}${eq4}${eq5}${eq6}`);
  return keys;
}

/** FIRST's table: macrovector to score. */
export const LOOKUP: ReadonlyMap<string, number> = (() => {
  const keys = macrovectorKeys();
  if (keys.length !== SCORES.length) throw new Error(`cvss: ${keys.length} macrovectors and ${SCORES.length} scores`);
  return new Map(keys.map((k, i) => [k, SCORES[i]!]));
})();

// FIRST's `max_composed.js`: the highest vectors of each EQ's level.
const MAX_COMPOSED = {
  eq1: [["AV:N/PR:N/UI:N/"], ["AV:A/PR:N/UI:N/", "AV:N/PR:L/UI:N/", "AV:N/PR:N/UI:P/"], ["AV:P/PR:N/UI:N/", "AV:A/PR:L/UI:P/"]],
  eq2: [["AC:L/AT:N/"], ["AC:H/AT:N/", "AC:L/AT:P/"]],
  // Indexed by EQ3, then EQ6.
  eq3: [
    [["VC:H/VI:H/VA:H/CR:H/IR:H/AR:H/"], ["VC:H/VI:H/VA:L/CR:M/IR:M/AR:H/", "VC:H/VI:H/VA:H/CR:M/IR:M/AR:M/"]],
    [
      ["VC:L/VI:H/VA:H/CR:H/IR:H/AR:H/", "VC:H/VI:L/VA:H/CR:H/IR:H/AR:H/"],
      ["VC:L/VI:H/VA:L/CR:H/IR:M/AR:H/", "VC:L/VI:H/VA:H/CR:H/IR:M/AR:M/", "VC:H/VI:L/VA:H/CR:M/IR:H/AR:M/", "VC:H/VI:L/VA:L/CR:M/IR:H/AR:H/", "VC:L/VI:L/VA:H/CR:H/IR:H/AR:M/"],
    ],
    [[], ["VC:L/VI:L/VA:L/CR:H/IR:H/AR:H/"]],
  ],
  eq4: [["SC:H/SI:S/SA:S/"], ["SC:H/SI:H/SA:H/"], ["SC:L/SI:L/SA:L/"]],
  eq5: [["E:A/"], ["E:P/"], ["E:U/"]],
};

// FIRST's `max_severity.js`: the depth of each EQ's level, in steps of 0.1.
const MAX_SEVERITY = {
  eq1: [1, 4, 5],
  eq2: [1, 2],
  eq3eq6: [[7, 6], [8, 8], [NaN, 10]],
  eq4: [6, 5, 4],
};

const LEVELS: Record<string, Record<string, number>> = {
  AV: { N: 0.0, A: 0.1, L: 0.2, P: 0.3 },
  PR: { N: 0.0, L: 0.1, H: 0.2 },
  UI: { N: 0.0, P: 0.1, A: 0.2 },
  AC: { L: 0.0, H: 0.1 },
  AT: { N: 0.0, P: 0.1 },
  VC: { H: 0.0, L: 0.1, N: 0.2 },
  VI: { H: 0.0, L: 0.1, N: 0.2 },
  VA: { H: 0.0, L: 0.1, N: 0.2 },
  SC: { H: 0.1, L: 0.2, N: 0.3 },
  SI: { S: 0.0, H: 0.1, L: 0.2, N: 0.3 },
  SA: { S: 0.0, H: 0.1, L: 0.2, N: 0.3 },
  CR: { H: 0.0, M: 0.1, L: 0.2 },
  IR: { H: 0.0, M: 0.1, L: 0.2 },
  AR: { H: 0.0, M: 0.1, L: 0.2 },
};

/** The effective value of `metric`: a modified metric wins over its base, and `X` takes the worst case. */
function eff(v: Vector, metric: string): string {
  const selected = v[metric] ?? "X";
  if (metric === "E" && selected === "X") return "A";
  if ((metric === "CR" || metric === "IR" || metric === "AR") && selected === "X") return "H";
  const modified = v[`M${metric}`];
  if (modified !== undefined && modified !== "X") return modified;
  return selected;
}

/** The macrovector of `v`, EQ1 to EQ6. */
export function macrovector(v: Vector): string {
  const m = (metric: string) => eff(v, metric);
  const eq1 =
    m("AV") === "N" && m("PR") === "N" && m("UI") === "N" ? 0 : (m("AV") === "N" || m("PR") === "N" || m("UI") === "N") && m("AV") !== "P" ? 1 : 2;
  const eq2 = m("AC") === "L" && m("AT") === "N" ? 0 : 1;
  const eq3 = m("VC") === "H" && m("VI") === "H" ? 0 : m("VC") === "H" || m("VI") === "H" || m("VA") === "H" ? 1 : 2;
  const eq4 = m("MSI") === "S" || m("MSA") === "S" ? 0 : m("SC") === "H" || m("SI") === "H" || m("SA") === "H" ? 1 : 2;
  const eq5 = m("E") === "A" ? 0 : m("E") === "P" ? 1 : 2;
  const eq6 = (m("CR") === "H" && m("VC") === "H") || (m("IR") === "H" && m("VI") === "H") || (m("AR") === "H" && m("VA") === "H") ? 0 : 1;
  return `${eq1}${eq2}${eq3}${eq4}${eq5}${eq6}`;
}

/** The metrics a `max_composed` string names. */
const metricsOf = (composed: string): Vector => Object.fromEntries(composed.split("/").filter(Boolean).map((p) => p.split(":") as [string, string]));

/** The score of a parsed vector, as FIRST's `cvss_score` computes it. */
export function scoreOf(v: Vector): number {
  const m = (metric: string) => eff(v, metric);
  if (["VC", "VI", "VA", "SC", "SI", "SA"].every((metric) => m(metric) === "N")) return 0.0;

  const macro = macrovector(v);
  const [eq1, eq2, eq3, eq4, eq5, eq6] = [...macro].map(Number) as [number, number, number, number, number, number];
  let value = LOOKUP.get(macro)!;
  const at = (...eqs: number[]) => LOOKUP.get(eqs.join("")) ?? NaN;

  // The score of the next lower macrovector along each EQ, NaN where there is none.
  const lowerEq1 = at(eq1 + 1, eq2, eq3, eq4, eq5, eq6);
  const lowerEq2 = at(eq1, eq2 + 1, eq3, eq4, eq5, eq6);
  let lowerEq3Eq6: number;
  if (eq3 === 0 && eq6 === 0) {
    // Two paths down: the higher score is taken.
    const left = at(eq1, eq2, eq3, eq4, eq5, eq6 + 1);
    const right = at(eq1, eq2, eq3 + 1, eq4, eq5, eq6);
    lowerEq3Eq6 = left > right ? left : right;
  } else if (eq3 === 1 && eq6 === 0) lowerEq3Eq6 = at(eq1, eq2, eq3, eq4, eq5, eq6 + 1);
  else if (eq3 === 2 && eq6 === 1) lowerEq3Eq6 = at(eq1, eq2, eq3 + 1, eq4, eq5, eq6 + 1);
  else lowerEq3Eq6 = at(eq1, eq2, eq3 + 1, eq4, eq5, eq6);
  const lowerEq4 = at(eq1, eq2, eq3, eq4 + 1, eq5, eq6);
  const lowerEq5 = at(eq1, eq2, eq3, eq4, eq5 + 1, eq6);

  // The highest vectors of this macrovector, composed.
  const maxes: string[] = [];
  for (const a of MAX_COMPOSED.eq1[eq1]!)
    for (const b of MAX_COMPOSED.eq2[eq2]!)
      for (const c of MAX_COMPOSED.eq3[eq3]![eq6]!) for (const d of MAX_COMPOSED.eq4[eq4]!) for (const e of MAX_COMPOSED.eq5[eq5]!) maxes.push(a + b + c + d + e);

  // The first highest vector that bounds this one; the last one tried when none does, as the reference's loop leaves it.
  const names = ["AV", "PR", "UI", "AC", "AT", "VC", "VI", "VA", "SC", "SI", "SA", "CR", "IR", "AR"];
  let d: Record<string, number> = {};
  for (const max of maxes) {
    const mv = metricsOf(max);
    d = Object.fromEntries(names.map((n) => [n, LEVELS[n]![m(n)]! - LEVELS[n]![mv[n]!]!]));
    if (!Object.values(d).some((x) => x < 0)) break;
  }

  const distEq1 = d.AV! + d.PR! + d.UI!;
  const distEq2 = d.AC! + d.AT!;
  const distEq3Eq6 = d.VC! + d.VI! + d.VA! + d.CR! + d.IR! + d.AR!;
  const distEq4 = d.SC! + d.SI! + d.SA!;
  const step = 0.1;

  const parts: [number, number, number][] = [
    [value - lowerEq1, distEq1, MAX_SEVERITY.eq1[eq1]! * step],
    [value - lowerEq2, distEq2, MAX_SEVERITY.eq2[eq2]! * step],
    [value - lowerEq3Eq6, distEq3Eq6, MAX_SEVERITY.eq3eq6[eq3]![eq6]! * step],
    [value - lowerEq4, distEq4, MAX_SEVERITY.eq4[eq4]! * step],
  ];
  let existing = 0;
  let sum = 0;
  for (const [available, distance, depth] of parts) {
    if (Number.isNaN(available)) continue;
    existing += 1;
    sum += available * (distance / depth);
  }
  // EQ5 counts toward the mean with a proportion of 0.
  if (!Number.isNaN(value - lowerEq5)) existing += 1;

  value -= existing === 0 ? 0 : sum / existing;
  if (value < 0) value = 0.0;
  if (value > 10) value = 10.0;
  return Math.round(value * 10) / 10;
}

/** Which metric groups `v` names past the base, as the specification names the score. */
function nomenclature(v: Vector): string {
  const named = (ms: string[]) => ms.some((m) => v[m] !== undefined && v[m] !== "X");
  const threat = named(["E"]);
  const env = named(["CR", "IR", "AR", "MAV", "MAC", "MAT", "MPR", "MUI", "MVC", "MVI", "MVA", "MSC", "MSI", "MSA"]);
  return `CVSS-B${threat ? "T" : ""}${env ? "E" : ""}`;
}

/** Scores `text`, or returns the problems that stop it. */
export function score(text: string): Scored | { problems: string[] } {
  const parsed = parse(text);
  if ("problems" in parsed) return parsed;
  const v = parsed.vector;
  const s = scoreOf(v);
  const ordered = Object.entries(v).sort(([a], [b]) => ORDER.get(a)! - ORDER.get(b)!);
  const vector = ["CVSS:4.0", ...ordered.map(([m, x]) => `${m}:${x}`)].join("/");
  return { vector, score: s, severity: severity(s), nomenclature: nomenclature(v), macrovector: macrovector(v) };
}

/** `9.3 Critical`, the way a release note and an advisory print a score. */
export const label = (s: Scored) => `${s.score.toFixed(1)} ${s.severity}`;

/** FIRST's calculator, opened at `vector`: the link a release note gives so a reader can check each metric. */
export const calculatorUrl = (vector: string) => `https://www.first.org/cvss/calculator/4.0#${vector}`;
