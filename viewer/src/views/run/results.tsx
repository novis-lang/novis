// The Tests and Output tabs of a run's page. Tests lists each test of an `nvs test` run with its
// outcome, its site, its duration and its message. The failed and flaky tests come first. Output shows
// the newest bytes the run wrote to the terminal.
//
// What it spends: the run's tests and output, which the service already limited, while the tab is open.

import { For, Show } from "solid-js";
import type { RunDetail, TestOutcome } from "../../api.ts";
import { Empty } from "../../ui/empty.tsx";
import { Site } from "../../ui/site.tsx";
import { duration } from "../requests.tsx";

/** The word each outcome shows, and the order the summary lists them in. */
const OUTCOMES: readonly { outcome: TestOutcome; label: string; cls: string }[] = [
  { outcome: "failed", label: "Failed", cls: "s5" },
  { outcome: "flaky", label: "Flaky", cls: "s4" },
  { outcome: "passed", label: "Passed", cls: "s2" },
  { outcome: "skipped", label: "Skipped", cls: "s3" },
];

/** The label and the class of `outcome`. */
function outcomeOf(outcome: TestOutcome): { label: string; cls: string } {
  return OUTCOMES.find((o) => o.outcome === outcome) ?? { label: outcome, cls: "" };
}

/** How many tests the run recorded, of every outcome. */
export function testCount(detail: RunDetail): number {
  const c = detail.counts;
  return c.passed + c.failed + c.skipped + c.flaky;
}

/** The run's tests: a count of each outcome, then one row per test. */
export function Tests(props: { detail: RunDetail }) {
  const d = () => props.detail;
  return (
    <section class="tests" aria-labelledby="tests-title">
      <h3 id="tests-title">Tests</h3>
      <Show when={testCount(d()) > 0} fallback={<Empty title="This run recorded no tests." />}>
        <p class="test-counts">
          <For each={OUTCOMES.filter((o) => d().counts[o.outcome] > 0)}>
            {(o) => (
              <span class={`test-count ${o.cls}`} data-outcome={o.outcome}>
                {d().counts[o.outcome]} {o.label.toLowerCase()}
              </span>
            )}
          </For>
        </p>
        <ul class="test-list">
          <For each={d().tests}>
            {(test) => (
              <li id={`test-${test.id}`} class="test" data-outcome={test.outcome} tabindex="-1">
                <p class="test-head">
                  <span class={`status test-outcome ${outcomeOf(test.outcome).cls}`}>{outcomeOf(test.outcome).label}</span>
                  <span class="test-name">
                    {test.class}::{test.name}
                  </span>
                  <span class="note">{duration(test.duration_us)}</span>
                  <span class="site">
                    <Site site={test} />
                  </span>
                </p>
                <Show when={test.message}>{(message) => <pre class="body-text test-message">{message()}</pre>}</Show>
              </li>
            )}
          </For>
        </ul>
        <Show when={d().cut.tests}>
          <p class="note cut-note">The list of tests stopped at its limit. The failed and flaky tests are all shown.</p>
        </Show>
      </Show>
    </section>
  );
}

/** The bytes of `base64`, as text. A byte that is not valid text shows as �. */
function decode(base64: string): string {
  const bytes = Uint8Array.from(atob(base64), (c) => c.charCodeAt(0));
  return new TextDecoder().decode(bytes);
}

/** The newest bytes the run wrote to the terminal, with a note when older bytes were not kept. */
export function Output(props: { detail: RunDetail }) {
  return (
    <section class="run-output" aria-labelledby="output-title">
      <h3 id="output-title">Output</h3>
      <Show when={props.detail.output} fallback={<Empty title="The output of this run was not kept." />}>
        {(out) => (
          <>
            <Show when={out().offset > 0}>
              <p class="note cut-note">
                The run wrote {out().bytes} bytes. Only the last {out().bytes - out().offset} bytes are kept.
              </p>
            </Show>
            <Show when={out().base64 !== null}>
              <p class="note">Some bytes of the output are not valid text. They are replaced with �.</p>
            </Show>
            <Show when={out().bytes > 0} fallback={<p class="note">This run wrote nothing to the terminal.</p>}>
              <pre class="body-text output-text">{out().text ?? decode(out().base64 ?? "")}</pre>
            </Show>
          </>
        )}
      </Show>
    </section>
  );
}
