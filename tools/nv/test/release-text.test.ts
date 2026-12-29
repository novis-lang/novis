// `bun nv release --compose` (`lib/release-text.ts`): the release text has every changelog entry once.

import { describe, expect, test } from "bun:test";
import { composeText, entriesOf } from "../lib/release-text.ts";

const V = "CVSS:4.0/AV:N/AC:L/AT:P/PR:N/UI:N/VC:N/VI:N/VA:H/SC:N/SI:N/SA:N";
const CHANGELOG = [
  "# Changelog",
  "## [0.0.2] - 2026-01-02",
  "### Security fixes",
  `- One. CVSS 4.0: **8.2 High** ([\`${V}\`](https://www.first.org/cvss/calculator/4.0#${V}))`,
  "- Two. CVSS 4.0: **8.2 High**",
  "- Three. CVSS 4.0: **6.3 Medium**",
  "### Fixes",
  "- Four.",
  "### Details",
  "#### Fixes",
  "- a commit",
  "## [0.0.1] - 2026-01-01",
  "### Fixes",
  "- Old.",
].join("\n");
const entries = entriesOf(CHANGELOG, "0.0.2")!;
const compose = (source: string, cap = 1000) => composeText(source, entries, cap);

describe("release --compose", () => {
  test("the entries are the version's own, with their score and without the commit log", () => {
    expect(entries).toEqual([
      { id: "S1", text: "One.", score: "8.2 High" },
      { id: "S2", text: "Two.", score: "8.2 High" },
      { id: "S3", text: "Three.", score: "6.3 Medium" },
      { id: "F1", text: "Four.", score: null },
    ]);
    expect(entriesOf(CHANGELOG, "0.0.3")).toBeNull();
  });

  test("a marker alone is the entry's text, and one after a text is the score", () => {
    const { text, problems } = compose("#### High\n- Both: {S1-S2}\n### Breaking changes\n- {S3}\n### Fixes\n- {F1}");
    expect(problems).toEqual([]);
    expect(text).toBe("#### High\n- Both: (8.2)\n### Breaking changes\n- Three. (security fix, 6.3 Medium)\n### Fixes\n- Four.\n");
  });

  test("a missing, a doubled and an unknown entry are each named", () => {
    const { problems } = compose("- {S1}\n- Again. {S1}\n- {F9}\n- {S3}");
    expect(problems).toEqual([
      "line 2: S1 is already covered by line 1",
      "line 3: F9 is not an entry of this version",
      "S2 is in no bullet: Two.",
      "F1 is in no bullet: Four.",
    ]);
  });

  test("a merge of two scores, a wrong heading and a text over the limit are errors", () => {
    const { problems } = compose("#### Medium\n- Both. {S1 S3}\n- {S2}\n- {F1}", 20);
    expect(problems).toEqual([
      "line 2: its entries have different scores: 8.2 High, 6.3 Medium",
      "line 2: S1 is 8.2 High, under a heading that says Medium",
      "line 3: S2 is 8.2 High, under a heading that says Medium",
      expect.stringMatching(/^the text has \d+ characters, and a release body has at most 20$/),
    ]);
  });

  test("a marker that starts a bullet keeps the text after it, and a brace in code is no marker", () => {
    const source = "- {S1}\n- {S2}\n- {S3}\n- {F1} `{n: string}`\n```nvs\n{S1}\n```";
    expect(compose(source).problems).toEqual([]);
    expect(compose(source).text).toEndWith("- Four. `{n: string}`\n```nvs\n{S1}\n```\n");
  });
});
