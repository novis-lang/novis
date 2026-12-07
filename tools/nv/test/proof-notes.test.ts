// `proofNotes`: the log lines a recorded proof program owes, which are the one record of why a floor
// debt proof ran red or stayed owed.

import { describe, expect, test } from "bun:test";
import { proofNotes } from "../select/seed.ts";

const ID = "proof:tests/hostile/core/Db/open/03-a-wait-past-the-time-limit.nvs";

describe("proofNotes", () => {
  test("a green program that agreed owes no line", () => {
    expect(proofNotes(ID, "green", "", null)).toEqual([]);
  });

  test("a red program names the check its judged run failed", () => {
    expect(proofNotes(ID, "red", "used 1140 ms of 1000\n", null)).toEqual([`select: ${ID} ran red: used 1140 ms of 1000`]);
  });

  test("a red program with no reason says so", () => {
    expect(proofNotes(ID, "red", " ", null)).toEqual([`select: ${ID} ran red: the judged run gave no reason`]);
  });

  test("a diverged recording run says why the program stays owed", () => {
    expect(proofNotes(ID, "green", "", "exit 0 then exit 1")).toEqual([`select: ${ID} stays owed, its recording run diverged: exit 0 then exit 1`]);
  });

  test("a long reason is cut to its first lines", () => {
    const [line] = proofNotes(ID, "red", "a\nb\nc\nd\ne\nf", null);
    expect(line).toBe(`select: ${ID} ran red: a\n      b\n      c\n      d\n      ...`);
  });
});
