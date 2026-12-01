// What a file's badge is, held without an editor.
//
// `src/kinds.ts` imports no `vscode`, so it runs in the headless tier the unattended loop gates on
// (`rule:ide/headless-gates-the-loop-the-host-run-gates-the-milestone`). What is pinned is that each
// of the five kinds has its own letter and no colour, that a word a newer server might send is not a
// kind, that a file with routes shows `R` and names its routes, that one file is one key however its
// URI was spelled, that only the files whose badge changed between two answers are redrawn, and
// that an answer naming only what changed since the last revision touches only those files.

import * as assert from "node:assert/strict";

import {
  BADGES,
  Badge,
  METHOD,
  NAMED,
  Held,
  REDRAW_LIMIT,
  ROUTES,
  apply,
  asDelta,
  badgeOf,
  changed,
  isKind,
  key,
  redrawn,
} from "../../src/kinds";

describe("a file's badge", () => {
  it("is asked for under the server's own method", () => {
    assert.equal(METHOD, "nvs/fileKinds");
  });

  it("has its own letter for each of the six kinds", () => {
    const letters = Object.values(BADGES).map((badge) => badge.letter);
    assert.deepEqual(letters, ["C", "I", "E", "T", "A", "X"]);
  });

  it("shows `X` for a file that declares one extend block", () => {
    assert.deepEqual(badgeOf({ uri: "file:///a", kind: "extend" }), {
      letter: "X",
      tooltip: "This file adds methods and properties to an existing type.",
    });
  });

  it("shows `A` for a file that declares one attribute", () => {
    assert.deepEqual(badgeOf({ uri: "file:///a", kind: "attribute" }), {
      letter: "A",
      tooltip: "This file declares an attribute.",
    });
  });

  it("carries no colour, so the file's name keeps its own", () => {
    for (const badge of Object.values(BADGES)) {
      assert.deepEqual(Object.keys(badge).sort(), ["letter", "tooltip"]);
    }
  });

  it("knows the six words and no other", () => {
    for (const word of ["class", "interface", "enum", "type", "attribute", "extend"]) {
      assert.equal(isKind(word), true, word);
    }
    for (const word of ["trait", "toString", "constructor", "", undefined]) {
      assert.equal(isKind(word), false, String(word));
    }
  });
});

describe("a file with routes", () => {
  it("shows its own letter, and names the class and each route", () => {
    const badge = badgeOf({ uri: "file:///a", kind: "class", routes: ["GET /posts", "POST /posts/{id}"] });
    assert.deepEqual(badge, {
      letter: ROUTES,
      tooltip: "This file declares a class with 2 routes: GET /posts, POST /posts/{id}.",
    });
  });

  it("counts one route as one", () => {
    assert.equal(badgeOf({ uri: "file:///a", routes: ["GET /"] })?.tooltip, "This file has 1 route: GET /.");
  });

  it("names the first routes and counts the others", () => {
    const routes = Array.from({ length: NAMED + 2 }, (_, at) => `GET /${at}`);
    assert.equal(
      badgeOf({ uri: "file:///a", kind: "class", routes })?.tooltip,
      "This file declares a class with 7 routes: GET /0, GET /1, GET /2, GET /3, GET /4 and 2 more.",
    );
  });

  it("shows the kind's letter when it has none, and nothing for a word this client does not know", () => {
    assert.equal(badgeOf({ uri: "file:///a", kind: "enum", routes: [] }), BADGES.enum);
    assert.equal(badgeOf({ uri: "file:///a", kind: "trait" }), undefined);
  });
});

describe("the key a file is looked up by", () => {
  it("ignores case on Windows, where the server and the editor spell the drive letter differently", () => {
    assert.equal(key("E:\\app\\src\\Post.nvs", "win32"), key("e:\\app\\src\\Post.nvs", "win32"));
  });

  it("keeps case elsewhere", () => {
    assert.notEqual(key("/app/src/Post.nvs", "linux"), key("/app/src/post.nvs", "linux"));
  });
});

describe("the files redrawn after an answer", () => {
  it("are the files added, removed or with another badge, and no other", () => {
    const routed = (path: string): Badge | undefined => badgeOf({ uri: "file:///a", kind: "class", routes: [path] });
    const before = new Map<string, Badge | undefined>([
      ["a", BADGES.class],
      ["b", BADGES.enum],
      ["c", BADGES.type],
      ["e", routed("/posts")],
      ["f", routed("/posts")],
    ]);
    const after = new Map<string, Badge | undefined>([
      ["a", { ...BADGES.class }],
      ["b", BADGES.interface],
      ["d", BADGES.enum],
      ["e", routed("/posts")],
      ["f", routed("/pages")],
    ]);
    const defined = (map: Map<string, Badge | undefined>): Map<string, Badge> =>
      new Map([...map].flatMap(([file, badge]) => (badge === undefined ? [] : [[file, badge]])));
    assert.deepEqual(changed(defined(before), defined(after)).sort(), ["b", "c", "d", "f"]);
  });

  it("are none when the answer is the same", () => {
    const answer = new Map<string, Badge>([["a", BADGES.class]]);
    assert.deepEqual(changed(answer, new Map(answer)), []);
  });
});

describe("one redraw of every badge", () => {
  const many = (count: number, badge: Badge): Map<string, Badge> =>
    new Map(Array.from({ length: count }, (_, i): [string, Badge] => [`f${i}`, badge]));

  it("is taken when no badge was known before", () => {
    assert.equal(redrawn(new Map(), many(3, BADGES.class)), "all");
  });

  it("is taken when more files changed than the limit", () => {
    assert.equal(redrawn(many(REDRAW_LIMIT + 1, BADGES.class), many(REDRAW_LIMIT + 1, BADGES.enum)), "all");
  });

  it("is not taken up to the limit, which names each changed file", () => {
    const keys = redrawn(many(REDRAW_LIMIT, BADGES.class), many(REDRAW_LIMIT, BADGES.enum));
    assert.notEqual(keys, "all");
    assert.equal((keys as string[]).length, REDRAW_LIMIT);
  });

  it("is not taken when nothing changed, and nothing is redrawn", () => {
    assert.deepEqual(redrawn(new Map(), new Map()), []);
    assert.deepEqual(redrawn(many(2, BADGES.class), many(2, BADGES.class)), []);
  });
});

describe("an answer that names only what changed", () => {
  const same = (uri: string): string => uri;
  const start = (): Map<string, Held> => {
    const held = new Map<string, Held>();
    apply(held, {
      revision: 1,
      full: true,
      changed: [
        { uri: "file:///a", kind: "class" },
        { uri: "file:///b", kind: "enum" },
        { uri: "file:///c", kind: "type" },
      ],
      removed: [],
    }, same);
    return held;
  };

  it("changes and redraws only the files it names", () => {
    const held = start();
    const uris = apply(held, {
      revision: 2,
      full: false,
      changed: [{ uri: "file:///b", kind: "interface" }, { uri: "file:///d", kind: "enum" }],
      removed: ["file:///c"],
    }, same);
    assert.deepEqual(uris, ["file:///c", "file:///b", "file:///d"]);
    assert.deepEqual([...held.keys()].sort(), ["file:///a", "file:///b", "file:///d"]);
    assert.equal(held.get("file:///b")?.badge, BADGES.interface);
  });

  it("redraws nothing when it names nothing", () => {
    const held = start();
    assert.deepEqual(apply(held, { revision: 1, full: false, changed: [], removed: [] }, same), []);
    assert.equal(held.size, 3);
  });

  it("replaces every badge when it is full", () => {
    const held = start();
    const uris = apply(held, { revision: 5, full: true, changed: [{ uri: "file:///a", kind: "class" }], removed: [] }, same);
    assert.deepEqual(uris, ["file:///b", "file:///c"]);
    assert.deepEqual([...held.keys()], ["file:///a"]);
  });

  it("reads an older server's bare list as a full answer at revision 0", () => {
    assert.deepEqual(asDelta([{ uri: "file:///a", kind: "class" }]), {
      revision: 0,
      full: true,
      changed: [{ uri: "file:///a", kind: "class" }],
      removed: [],
    });
    assert.equal(asDelta(null), undefined);
    assert.equal(asDelta({ changed: [] }), undefined);
  });
});
