// The text of a GitHub release, composed from the version's section in `CHANGELOG.md`
// (docs/agent/changelog-summary.md § *The release text*).
//
// A person or a session writes the source: headings, an opening, examples and bullets. A bullet names the
// changelog entries it covers as `{S12 S14-S16}`, by section letter and position. A marker that starts a
// bullet, `- {S12}`, becomes the entry's own text. `composeText` puts the score of a security entry in place of the
// marker, and reports every entry that no bullet covers and every entry that two bullets cover. So the
// text has each change once, whatever the source merges.
//
// It is pure: `cmd/release.ts` reads the files. It costs nothing at run time.

/** The section letters, in the order of `NOTE_SECTIONS` in `lib/changes.ts`. */
const LETTERS: Record<string, string> = { "Security fixes": "S", "Breaking changes": "B", New: "N", Faster: "P", Fixes: "F" };

export interface NoteEntry {
  /** The section letter and the position in it, such as `S12`. */
  id: string;
  /** The entry's text, with no score. */
  text: string;
  /** A security entry's score, such as `8.2 High`, or null. */
  score: string | null;
}

const SCORE = / CVSS 4\.0: \*\*(\d+\.\d \w+)\*\*(?: \(\[`[^`]*`\]\([^)]*\)\))?$/;

/** The entries of `version`'s section in `changelog`, or null when it has no such section. The commit log
 * under *Details* has no entry. */
export function entriesOf(changelog: string, version: string): NoteEntry[] | null {
  const lines = changelog.split(/\r?\n/);
  const start = lines.findIndex((l) => l.startsWith(`## [${version}]`));
  if (start === -1) return null;
  const out: NoteEntry[] = [];
  let letter: string | undefined;
  let n = 0;
  for (const line of lines.slice(start + 1)) {
    if (line.startsWith("## ")) break;
    if (line.startsWith("### ")) {
      letter = LETTERS[line.slice(4).trim()];
      n = 0;
    } else if (letter && line.startsWith("- ")) {
      const score = SCORE.exec(line);
      out.push({ id: `${letter}${++n}`, text: line.slice(2).replace(SCORE, ""), score: score?.[1] ?? null });
    }
  }
  return out;
}

const MARKER = /\{([SBNPF]\d+(?:-[SBNPF]?\d+)?(?: [SBNPF]\d+(?:-[SBNPF]?\d+)?)*)\}/g;

/** The ids of a marker, `S12 S14-S16`, with each range written out. */
function idsOf(marker: string): string[] {
  return marker.split(" ").flatMap((part) => {
    const m = /^([SBNPF])(\d+)(?:-[SBNPF]?(\d+))?$/.exec(part)!;
    const [from, to] = [Number(m[2]), Number(m[3] ?? m[2])];
    return Array.from({ length: Math.max(0, to - from + 1) }, (_, i) => `${m[1]}${from + i}`);
  });
}

export interface Composed {
  text: string;
  problems: string[];
}

/**
 * `source` with each marker replaced. A security marker becomes its score, `(8.2)`, or the score and its
 * word outside a heading that names a severity. A fenced block is copied as it is. The problems are: an
 * entry covered by no marker or by two, an id the section does not have, a marker whose entries differ in
 * score, a severity heading over an entry of another severity, and a text longer than `cap`.
 */
export function composeText(source: string, entries: NoteEntry[], cap: number): Composed {
  const byId = new Map(entries.map((e) => [e.id, e]));
  const used = new Map<string, number>();
  const problems: string[] = [];
  let severity: string | null = null;
  let fenced = false;
  const lines = source.split(/\r?\n/).map((line, i) => {
    const at = `line ${i + 1}`;
    if (/^\s*(```|~~~)/.test(line)) fenced = !fenced;
    if (fenced) return line;
    if (/^#{1,6} /.test(line)) severity = /\b(Critical|High|Medium|Low)\b/.exec(line)?.[1] ?? null;
    return line.replace(MARKER, (whole, marker: string, offset: number) => {
      const found = idsOf(marker).flatMap((id) => {
        const entry = byId.get(id);
        if (!entry) problems.push(`${at}: ${id} is not an entry of this version`);
        const first = used.get(id);
        if (first !== undefined) problems.push(`${at}: ${id} is already covered by line ${first}`);
        else used.set(id, i + 1);
        return entry ? [entry] : [];
      });
      const own = /^\s*- $/.test(line.slice(0, offset));
      if (own && found.length > 1) problems.push(`${at}: a marker that starts a bullet names one entry`);
      const scores = new Set(found.map((e) => e.score));
      if (scores.size > 1) problems.push(`${at}: its entries have different scores: ${[...scores].join(", ")}`);
      const score = found[0]?.score ?? null;
      if (score && severity && !score.endsWith(severity)) problems.push(`${at}: ${found[0]!.id} is ${score}, under a heading that says ${severity}`);
      const note = score ? `(${severity ? score.split(" ")[0] : `security fix, ${score}`})` : "";
      return own ? [found[0]?.text ?? "", note].filter(Boolean).join(" ") : note;
    }).replace(/ +$/, "");
  });
  for (const e of entries) if (!used.has(e.id)) problems.push(`${e.id} is in no bullet: ${e.text.slice(0, 80)}`);
  const text = `${lines.join("\n").trim()}\n`;
  if (text.length > cap) problems.push(`the text has ${text.length} characters, and a release body has at most ${cap}`);
  return { text, problems };
}
