// How often `redactions.ts` asks the server while a user types, held without an editor.
//
// Every keystroke in a Novis file asks `nvs/redactions` again. `src/inflight.ts` keeps at most one
// of those requests in flight per document: a keystroke during a request marks the document, and
// one more request runs when the first one ends. What is pinned is that typing many characters
// during one request sends one more request, not one per character, that the last ask is the one
// that runs, that two documents do not wait for each other, that a failed request does not stop
// the next one, and that a request with no answer releases its document when its time ends.
//
// Each test waits on the requests it starts, never on a clock. The test of the time limit passes
// timers it ends itself.

import * as assert from "node:assert/strict";

import { OneInFlight } from "../../src/inflight";

/** A request whose answer the test sends when it chooses. */
class Server {
  readonly asked: string[] = [];
  private readonly waiting: Array<() => void> = [];

  ask(text: string, fail = false): () => Promise<void> {
    return () => {
      this.asked.push(text);
      return new Promise<void>((resolve, reject) => {
        this.waiting.push(() => (fail ? reject(new Error("gone")) : resolve()));
      });
    };
  }

  /** Answers the oldest request, and lets the code that awaited it run. */
  async answer(): Promise<void> {
    const next = this.waiting.shift();
    assert.ok(next !== undefined, "no request is waiting");
    next();
    // Two turns: one for the awaited promise, one for the loop that may send the next request.
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
  }

  get pending(): number {
    return this.waiting.length;
  }
}

describe("the redactions requests while a user types", () => {
  it("send one request, then one more with the newest text, for many keystrokes", async () => {
    const server = new Server();
    const asking = new OneInFlight<string>();
    asking.run("a.nvs", server.ask("a"));
    for (const text of ["ab", "abc", "abcd", "abcde"]) {
      asking.run("a.nvs", server.ask(text));
    }
    assert.deepEqual(server.asked, ["a"]);
    await server.answer();
    assert.deepEqual(server.asked, ["a", "abcde"]);
    await server.answer();
    assert.equal(server.pending, 0);
    assert.equal(asking.busy("a.nvs"), false);
  });

  it("send no second request when nothing changed during the first", async () => {
    const server = new Server();
    const asking = new OneInFlight<string>();
    asking.run("a.nvs", server.ask("a"));
    await server.answer();
    assert.deepEqual(server.asked, ["a"]);
    assert.equal(asking.busy("a.nvs"), false);
  });

  it("do not make one document wait for another", () => {
    const server = new Server();
    const asking = new OneInFlight<string>();
    asking.run("a.nvs", server.ask("a"));
    asking.run("b.nvs", server.ask("b"));
    assert.deepEqual(server.asked, ["a", "b"]);
  });

  it("release the document when a request has no answer in time", async () => {
    const server = new Server();
    const timers: Array<() => void> = [];
    const asking = new OneInFlight<string>(() => {
      let end = (): void => undefined;
      const ended = new Promise<void>((resolve) => {
        end = resolve;
      });
      timers.push(end);
      return { ended, cancel: () => undefined };
    });
    asking.run("a.nvs", server.ask("a"));
    asking.run("a.nvs", server.ask("ab"));
    assert.deepEqual(server.asked, ["a"]);
    // The first request never gets an answer. Its time ends, and the newest ask runs.
    timers[0]();
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
    assert.deepEqual(server.asked, ["a", "ab"]);
    assert.equal(server.pending, 2);
    timers[1]();
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
    assert.equal(asking.busy("a.nvs"), false);
  });

  it("go on after a request fails", async () => {
    const server = new Server();
    const asking = new OneInFlight<string>();
    asking.run("a.nvs", server.ask("a", true));
    asking.run("a.nvs", server.ask("ab"));
    await server.answer();
    assert.deepEqual(server.asked, ["a", "ab"]);
    await server.answer();
    assert.equal(asking.busy("a.nvs"), false);
  });
});
