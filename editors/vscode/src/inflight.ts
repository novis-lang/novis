// At most one request in flight for each key, and one more ask after it when something changed.
//
// `redactions.ts` asks the server again on every keystroke, and `badges.ts` on every opened or
// saved file. Sending each of those asks would queue many requests whose answers are already out
// of date. So while one request for a key runs, a new ask only marks the key. When the request
// ends, a marked key is asked once more, with the newest state. No timer is involved: the number of
// requests is bounded by how fast the server answers.
//
// Nothing here imports `vscode`, so the headless tests can run it.

/** The newest ask for one key, and whether it came while a request was running. */
interface Running {
  ask: () => Promise<void>;
  again: boolean;
}

export class OneInFlight<K> {
  private readonly running = new Map<K, Running>();

  /**
   * Runs `ask` for `key` now. If a request for `key` is running, `ask` runs once when it ends.
   * Several asks during one request run as one, and the newest `ask` is the one that runs.
   */
  run(key: K, ask: () => Promise<void>): void {
    const found = this.running.get(key);
    if (found !== undefined) {
      found.ask = ask;
      found.again = true;
      return;
    }
    const running: Running = { ask, again: false };
    this.running.set(key, running);
    void this.loop(key, running);
  }

  /** Whether a request for `key` is running. */
  busy(key: K): boolean {
    return this.running.has(key);
  }

  private async loop(key: K, running: Running): Promise<void> {
    try {
      for (;;) {
        try {
          await running.ask();
        } catch {
          // Each ask handles its own failure. One that throws still lets the next ask run.
        }
        if (!running.again) {
          return;
        }
        running.again = false;
      }
    } finally {
      this.running.delete(key);
    }
  }
}
