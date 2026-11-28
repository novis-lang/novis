import { describe, expect, test } from "bun:test";
import { dumped, preview } from "../src/preview.ts";

// A dumped value on one line, as the stream's dump rows and the Debug page's rows show it.

describe("preview", () => {
  test("a scalar is itself, and a string is quoted with its line breaks escaped", () => {
    expect(preview(7)).toBe("7");
    expect(preview(null)).toBe("null");
    expect(preview("two\nlines")).toBe('"two\\nlines"');
    expect(preview({ $decimal: "12.50" })).toBe("12.50");
  });

  test("an instance is its class and its properties, two levels deep", () => {
    const order = {
      $class: "Shop\\Order",
      $id: 2,
      $properties: {
        id: 31,
        card: { $redacted: true },
        lines: [{ $class: "Shop\\Line", $id: 3, $properties: { order: { $cycle: 2 } } }, { $elided: { cut: "entries", total: 40, entries: 39 } }],
      },
    };
    expect(preview(order)).toBe("Shop\\Order {id: 31, card: secret, lines: [Shop\\Line {…}, …]}");
    expect(preview({ $class: "Shop\\Empty", $id: 1, $properties: {} })).toBe("Shop\\Empty");
  });

  test("a map and a list show their entries, and an empty one shows its brackets", () => {
    expect(preview({ total: 3, items: [1, 2] })).toBe("{total: 3, items: [1, 2]}");
    expect(preview([])).toBe("[]");
    expect(dumped([{ id: 7 }])).toEqual({ id: 7 });
    expect(dumped([1, 2])).toEqual([1, 2]);
    expect(dumped(7)).toBe(7);
    expect(preview({})).toBe("{}");
    expect(preview([[[1]]])).toBe("[[[…]]]");
  });

  test("a long value is cut to its limit and ends in an ellipsis", () => {
    const text = preview("x".repeat(500), 20);
    expect(text).toHaveLength(20);
    expect(text.endsWith("…")).toBe(true);
  });
});
