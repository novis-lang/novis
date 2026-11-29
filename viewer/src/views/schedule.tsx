// The schedule view: `/schedule` shows the newest snapshots the running server wrote of its
// scheduler and its queues (`rule:testing/the-schedule-and-the-queues-are-snapshots`).
//
// The *Schedule* table lists every `[[schedule]]` entry with when it runs, its next run, and its
// last fire. An entry the server did not arm says why, and an entry whose last fire did not start or
// failed shows the message. The *Queues* table lists each queue's pending, due, failed and
// dead-letter counts, and each queue with dead-letter jobs lists its newest 20 below it.
// Each new watermark loads both snapshots again.
// What it spends: the two answers while the view is open, and one timer that redraws the ages.

import { createSignal, For, onCleanup, onMount, Show } from "solid-js";
import {
  queues,
  schedule,
  watermarks,
  type FireOutcome,
  type QueuesSnapshot,
  type ScheduleEntry,
  type ScheduleSnapshot,
} from "../api.ts";
import { Empty } from "../ui/empty.tsx";
import { age, createNow } from "./requests.tsx";

const OUTCOMES: Record<FireOutcome, string> = { ran: "Ran", failed: "Failed", not_started: "Did not start" };

/** The text of an error, for the note the view shows when it could not load. */
function message(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

/** A time in microseconds since the epoch, as the browser writes a date and time. */
function when(us: number): string {
  return new Date(us / 1000).toLocaleString();
}

/** How long until `us`, at `now` in milliseconds: `in 4 min`, or `now` once it has passed. */
function until(us: number, now: number): string {
  const ms = us / 1000 - now;
  if (ms <= 0) return "now";
  return `in ${age(now * 1000, now + ms)}`;
}

/** What starts an entry: its cron expression and time zone, or the server event it runs on. */
function trigger(entry: ScheduleEntry): string {
  if (entry.cron) return entry.timezone ? `${entry.cron} (${entry.timezone})` : `${entry.cron} (UTC)`;
  if (entry.on) return `on ${entry.on}`;
  return "";
}

/** Loads both snapshots now and again on each new watermark, one load at a time. */
function liveSnapshots() {
  const [answer, setAnswer] = createSignal<{ schedule: ScheduleSnapshot; queues: QueuesSnapshot } | null>(null);
  const [error, setError] = createSignal<unknown>(null);
  const abort = new AbortController();
  let loading = false;
  let again = false;

  const load = () => {
    if (loading) {
      again = true;
      return;
    }
    loading = true;
    Promise.all([schedule(abort.signal), queues(abort.signal)])
      .then(([s, q]) => {
        setAnswer({ schedule: s, queues: q });
        setError(null);
      })
      .catch((err) => {
        if (!abort.signal.aborted) setError(err);
      })
      .finally(() => {
        loading = false;
        if (again && !abort.signal.aborted) {
          again = false;
          load();
        }
      });
  };

  onMount(() => {
    load();
    watermarks(load, abort.signal);
  });
  onCleanup(() => abort.abort());
  return { answer, error };
}

/** The view at `/schedule`. */
export function ScheduleView() {
  const live = liveSnapshots();
  const now = createNow();
  const entries = () => live.answer()?.schedule.entries ?? [];
  const queueRows = () => live.answer()?.queues.queues ?? [];

  return (
    <section class="schedule" aria-label="Schedule and queues">
      <Show when={live.error()}>
        <p class="note bad" role="alert">
          {message(live.error())}
        </p>
      </Show>
      <h2 class="title">Schedule</h2>
      <Show when={live.answer()?.schedule.at_us}>
        {(at) => <p class="note schedule-note">Written by the server {age(at(), now())} ago.</p>}
      </Show>
      <Show
        when={entries().length > 0}
        fallback={
          <Show when={live.answer()}>
            <Empty icon="schedule" title="No schedule recorded yet">
              Your server writes its <code>[[schedule]]</code> entries here when it starts.
            </Empty>
          </Show>
        }
      >
        <table class="schedule-table" aria-label="Scheduled entries">
          <thead>
            <tr>
              <th scope="col">Entry</th>
              <th scope="col">Script</th>
              <th scope="col">Runs</th>
              <th scope="col">Next run</th>
              <th scope="col">Last run</th>
            </tr>
          </thead>
          <tbody>
            <For each={entries()}>
              {(entry) => (
                <tr classList={{ "schedule-off": !entry.armed }}>
                  <th scope="row">
                    {entry.name}
                    <Show when={entry.fleet}>
                      <span class="schedule-tag">fleet</span>
                    </Show>
                  </th>
                  <td class="mono">{entry.script}</td>
                  <td class="mono">{trigger(entry)}</td>
                  <td>
                    <Show when={entry.armed} fallback={<span class="bad">Not armed: {entry.reason ?? "no reason recorded"}</span>}>
                      <Show when={entry.next_us} fallback={<span class="muted">When the event happens</span>}>
                        {(next) => <span title={when(next())}>{until(next(), now())}</span>}
                      </Show>
                    </Show>
                  </td>
                  <td>
                    <Show when={entry.last} fallback={<span class="muted">Not since the server started</span>}>
                      {(last) => (
                        <span title={when(last().at_us)}>
                          <span classList={{ bad: last().outcome !== "ran" }}>{OUTCOMES[last().outcome]}</span>{" "}
                          {age(last().at_us, now())} ago
                          <Show when={last().message}>
                            {(text) => <span class="schedule-message">{text()}</span>}
                          </Show>
                        </span>
                      )}
                    </Show>
                  </td>
                </tr>
              )}
            </For>
          </tbody>
        </table>
      </Show>

      <h2 class="title">Queues</h2>
      <Show when={live.answer()?.queues.at_us}>
        {(at) => (
          <p class="note schedule-note">
            Counted in <code>[db.{live.answer()?.queues.connection}]</code> {age(at(), now())} ago.
          </p>
        )}
      </Show>
      <Show
        when={queueRows().length > 0}
        fallback={
          <Show when={live.answer()}>
            <Empty icon="schedule" title="No queues recorded yet">
              Your server counts its queues here once a minute while it runs a queue worker.
            </Empty>
          </Show>
        }
      >
        <table class="schedule-table" aria-label="Queues">
          <thead>
            <tr>
              <th scope="col">Queue</th>
              <th scope="col" class="num">Pending</th>
              <th scope="col" class="num">Due</th>
              <th scope="col" class="num">Failed</th>
              <th scope="col" class="num">Dead letter</th>
            </tr>
          </thead>
          <tbody>
            <For each={queueRows()}>
              {(queue) => (
                <tr>
                  <th scope="row">{queue.name}</th>
                  <td class="num">{queue.pending}</td>
                  <td class="num">{queue.due}</td>
                  <td class="num" classList={{ bad: queue.failed > 0 }}>
                    {queue.failed}
                  </td>
                  <td class="num" classList={{ bad: queue.dead > 0 }}>
                    {queue.dead}
                  </td>
                </tr>
              )}
            </For>
          </tbody>
        </table>
        <For each={queueRows().filter((queue) => queue.dead_jobs.length > 0)}>
          {(queue) => (
            <>
              <h3 class="schedule-sub">Dead-letter jobs in {queue.name}</h3>
              <table class="schedule-table" aria-label={`Dead-letter jobs in ${queue.name}`}>
                <thead>
                  <tr>
                    <th scope="col" class="num">Id</th>
                    <th scope="col">Script</th>
                    <th scope="col">Failed</th>
                    <th scope="col" class="num">Attempts</th>
                    <th scope="col">Last error</th>
                  </tr>
                </thead>
                <tbody>
                  <For each={queue.dead_jobs}>
                    {(job) => (
                      <tr>
                        <td class="num">{job.id}</td>
                        <td class="mono">{job.job}</td>
                        <td title={when(job.at_us)}>{age(job.at_us, now())} ago</td>
                        <td class="num">{job.attempts}</td>
                        <td class="bad">{job.error}</td>
                      </tr>
                    )}
                  </For>
                </tbody>
              </table>
            </>
          )}
        </For>
      </Show>
    </section>
  );
}
