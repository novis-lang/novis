import { describe, expect, test } from "bun:test";
import { join } from "node:path";
import { findingsIn, siteRendered, sitePage } from "../cmd/links.ts";
import { ROOT } from "../lib/paths.ts";

// A page the website renders links a site page by its route, and the route is checked against the
// site's sources. Every other markdown file keeps the relative form.
describe("a site route in a page the website renders", () => {
  test("a feature's about.md and a tools chapter are rendered by the site, and a rule fragment is not", () => {
    expect(siteRendered("docs/examples/core/Imap/open/about.md")).toBe(true);
    expect(siteRendered("docs/reference/tools/20-config.md")).toBe(true);
    expect(siteRendered("docs/rules/testing/a-capture-is-armed-for-a-window.md")).toBe(false);
  });

  test("a content page, a page in a directory and a dynamic route resolve, and an unknown route does not", () => {
    expect(sitePage("/guides/how-to-use/tls-connections/")).toBe(true);
    expect(sitePage("/tools/debug-viewer/#debug-a-server")).toBe(true);
    expect(sitePage("/reference/config/debug/#debug-remote")).toBe(true);
    expect(sitePage("/guides/how-to-use/no-such-page/")).toBe(false);
    expect(sitePage("/guides/../tools/")).toBe(false);
  });

  test("the route form is judged by the file: missing where no page exists, absolute outside the site's pages", () => {
    const base = join(ROOT, "docs", "examples");
    const text = "[a](/guides/how-to-use/tls-connections/) [b](/guides/nope/) [c](/docs/agent/conventions.md)";
    expect(findingsIn(text, false, base, undefined, true).map((f) => [f.target, f.kind])).toEqual([
      ["/guides/nope/", "missing"],
      ["/docs/agent/conventions.md", "absolute"],
    ]);
    expect(findingsIn(text, false, base).map((f) => f.kind)).toEqual(["absolute", "absolute", "absolute"]);
  });
});
