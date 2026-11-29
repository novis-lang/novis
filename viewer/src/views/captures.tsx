// The captures of the server the viewer shows, the banner that says who records, and a group's page.
//
// A capture records the requests it matches for a short time, on a server with a `[debug.remote]`
// block. The page at `/captures` lists the armed captures and the ones that ended, and its dialog
// arms a new one. The dialog offers only what the server's `allow` contains, and a window up to its
// `max_window`. *Record everything* arms every request, with all that `allow` contains, for the
// longest window.
//
// The banner is in the top bar while any capture is armed on the server the viewer shows. It names
// who armed it and when it ends, and links to `/captures`.
//
// The page at `/groups/<name>` shows the newest requests of every server of the group, merged
// newest first, and arms a capture on all of them at once. A click on a request shows its server.
//
// What it spends: one capture list every two seconds while the tab is open, and on a group's page,
// one page of requests from each of its servers every two seconds.

import { createResource, createSignal, For, onCleanup, Show } from "solid-js";
import {
  arm,
  armGroup,
  type CaptureArm,
  type CaptureScope,
  captures,
  type Ceiling,
  disarm,
  groupCaptures,
  groupRequests,
  narrowest,
  RECORDS,
  type Record_,
  refusals,
} from "../api.ts";
import { navigate, requestLink, viewLink } from "../router.ts";
import { selectServer, server } from "../target.ts";
import { Dialog } from "../ui/dialog.tsx";

/** How often the lists are read again, in milliseconds. */
const EVERY_MS = 2000;

function message(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

/** A signal that rises every `EVERY_MS` until its owner is cleaned up. */
function ticking(): () => number {
  const [tick, setTick] = createSignal(0);
  const timer = setInterval(() => setTick((n) => n + 1), EVERY_MS);
  onCleanup(() => clearInterval(timer));
  return tick;
}

/** `seconds` as `4 min` or `40 s`. */
export function left(seconds: number): string {
  return seconds >= 60 ? `${Math.round(seconds / 60)} min` : `${seconds} s`;
}

/** What each record name means, for the dialog. */
const RECORD_LABELS: Record<Record_, string> = {
  requests: "The requests and their timings",
  headers: "Request and response headers",
  bodies: "Request and response bodies",
  dumps: "Dumped values",
  queries: "Database queries",
};

/** The banner in the top bar while a capture is armed on the server the viewer shows. */
export function CaptureBanner() {
  const tick = ticking();
  const [list] = createResource(tick, () => captures().catch(() => undefined));
  const armed = () => list.latest?.armed ?? [];
  return (
    <Show when={armed()[0]}>
      {(first) => (
        <a href="/captures" class="capture-banner" role="status" title="Open the captures">
          <span class="dot" aria-hidden="true" />
          {first().key} records {first().scope}. It ends in {left(first().seconds_left)}.
          <Show when={armed().length > 1}> {armed().length - 1} more.</Show>
        </a>
      )}
    </Show>
  );
}

/** The scope kinds the dialog offers, with their labels. */
const SCOPES: ReadonlyArray<{ kind: CaptureScope["kind"]; label: string }> = [
  { kind: "everything", label: "Every request" },
  { kind: "route", label: "One route" },
  { kind: "session", label: "One session" },
  { kind: "header", label: "Requests with a header" },
  { kind: "share", label: "A share of requests" },
  { kind: "point", label: "A recordIfArmed point" },
];

/** The scope the form's fields describe. */
function scopeOf(form: FormData, kind: CaptureScope["kind"]): CaptureScope {
  const text = (key: string) => String(form.get(key) ?? "").trim();
  switch (kind) {
    case "route":
      return { kind, pattern: text("pattern") };
    case "session":
      return { kind, id: text("session") };
    case "header":
      return { kind, name: text("header"), value: text("value") };
    case "share":
      return { kind, percent: Number(text("percent")) };
    case "point":
      return { kind, name: text("point") };
    default:
      return { kind: "everything" };
  }
}

/** The dialog that arms a capture within `ceiling`. `onArm` sends it, and its error is shown. */
function ArmDialog(props: { ref: (el: HTMLDialogElement) => void; ceiling: () => Ceiling | null; onArm: (body: CaptureArm) => Promise<void> }) {
  let dialog!: HTMLDialogElement;
  const [kind, setKind] = createSignal<CaptureScope["kind"]>("everything");
  const [error, setError] = createSignal<string | null>(null);
  const [busy, setBusy] = createSignal(false);
  const allowed = () => props.ceiling()?.allow ?? [];
  const maxMinutes = () => Math.max(1, Math.floor((props.ceiling()?.max_window_seconds ?? 60) / 60));
  const send = async (body: CaptureArm) => {
    setBusy(true);
    setError(null);
    try {
      await props.onArm(body);
      dialog.close();
    } catch (err) {
      setError(message(err));
    } finally {
      setBusy(false);
    }
  };
  const submit = (e: SubmitEvent) => {
    e.preventDefault();
    const form = new FormData(e.currentTarget as HTMLFormElement);
    const records = allowed().filter((name) => form.get(`record-${name}`) === "on");
    const count = Number(form.get("count") ?? "");
    void send({
      scope: scopeOf(form, kind()),
      records,
      seconds: Math.min(Number(form.get("minutes")) * 60, props.ceiling()?.max_window_seconds ?? 60),
      ...(count > 0 ? { count } : {}),
    });
  };
  const everything = () =>
    void send({ scope: { kind: "everything" }, records: allowed(), seconds: props.ceiling()?.max_window_seconds ?? 60 });
  return (
    <Dialog
      ref={(el) => {
        dialog = el;
        props.ref(el);
      }}
      class="arm-capture"
      title="Record requests"
      describedby="arm-capture-note"
    >
      <p id="arm-capture-note" class="note">
        The server records the requests you choose until the time is up. Passwords, tokens and cookies are replaced in what it records.
      </p>
      <form class="arm-form" onSubmit={submit}>
        <label>
          Which requests{" "}
          <select name="kind" value={kind()} onChange={(e) => setKind(e.currentTarget.value as CaptureScope["kind"])}>
            <For each={SCOPES}>{(one) => <option value={one.kind}>{one.label}</option>}</For>
          </select>
        </label>
        <Show when={kind() === "route"}>
          <label>
            Route pattern <input name="pattern" required placeholder="/users/{id}" autocomplete="off" />
          </label>
        </Show>
        <Show when={kind() === "session"}>
          <label>
            Session id <input name="session" required autocomplete="off" />
          </label>
        </Show>
        <Show when={kind() === "header"}>
          <label>
            Header name <input name="header" required placeholder="X-Debug" autocomplete="off" />
          </label>
          <label>
            Header value <input name="value" required autocomplete="off" />
          </label>
        </Show>
        <Show when={kind() === "share"}>
          <label>
            Percent of requests <input name="percent" type="number" min="1" max="100" value="10" required />
          </label>
        </Show>
        <Show when={kind() === "point"}>
          <label>
            Point name <input name="point" required placeholder="checkout" autocomplete="off" />
          </label>
        </Show>
        <fieldset>
          <legend>What to record</legend>
          <For each={allowed()}>
            {(name) => (
              <label>
                <input type="checkbox" name={`record-${name}`} checked={name === "requests"} /> {RECORD_LABELS[name]}
              </label>
            )}
          </For>
          <Show when={allowed().length < RECORDS.length}>
            <p class="note">The server's <code>[debug.remote] allow</code> setting does not allow the rest.</p>
          </Show>
        </fieldset>
        <label>
          For how many minutes <input name="minutes" type="number" min="1" max={maxMinutes()} value={Math.min(5, maxMinutes())} required />
        </label>
        <p class="note">At most {maxMinutes()} minutes. The server's <code>[debug.remote] max_window</code> setting sets this limit.</p>
        <label>
          Stop after this many requests <input name="count" type="number" min="1" placeholder="No limit" />
        </label>
        <Show when={error()}>
          <p class="note bad" role="alert">
            {error()}
          </p>
        </Show>
        <div class="dialog-actions">
          <button type="submit" class="btn primary" disabled={busy()}>
            Start recording
          </button>
          <button type="button" class="btn record-everything" disabled={busy()} onClick={everything}>
            Record everything for {maxMinutes()} minutes
          </button>
          <button type="button" class="btn" onClick={() => dialog.close()}>
            Cancel
          </button>
        </div>
      </form>
    </Dialog>
  );
}

/** The page at `/captures`: the armed captures of the server the viewer shows, and the arm dialog. */
export function CapturesView() {
  let dialog!: HTMLDialogElement;
  const tick = ticking();
  const [list, { refetch }] = createResource(tick, () => captures());
  const ceiling = () => list.latest?.ceiling ?? null;
  const [ended, setEnded] = createSignal<string | null>(null);
  const end = async (id: string) => {
    setEnded(null);
    try {
      await disarm(id);
      await refetch();
    } catch (err) {
      setEnded(message(err));
    }
  };
  const onArm = async (body: CaptureArm) => {
    await arm(body);
    await refetch();
  };
  return (
    <section class="settings captures-view" aria-labelledby="captures-title">
      <h2 id="captures-title" class="title">
        Captures on {server() ?? "this machine"}
      </h2>
      <Show when={list.error && !list.latest}>
        <p class="note bad" role="alert">
          The captures could not load: {message(list.error)}
        </p>
      </Show>
      <Show when={list.latest}>
        <section class="settings-part" aria-labelledby="armed-title">
          <h3 id="armed-title">Recording now</h3>
          <Show when={ceiling()} fallback={<p class="note">This server has no <code>[debug.remote]</code> block, so you cannot record on it.</p>}>
            <button type="button" class="btn primary" onClick={() => dialog.showModal()}>
              Record requests
            </button>
          </Show>
          <Show when={(list.latest?.armed.length ?? 0) > 0} fallback={<p class="note">Nothing is recorded now.</p>}>
            <table class="captures">
              <thead>
                <tr>
                  <th scope="col">Who</th>
                  <th scope="col">Which requests</th>
                  <th scope="col">What</th>
                  <th scope="col">Ends in</th>
                  <th scope="col" />
                </tr>
              </thead>
              <tbody>
                <For each={list.latest?.armed ?? []}>
                  {(one) => (
                    <tr>
                      <td>{one.key}</td>
                      <td>{one.scope}</td>
                      <td>{one.records.join(", ")}</td>
                      <td>
                        {left(one.seconds_left)}
                        <Show when={one.remaining !== null}>, or after {one.remaining} more requests</Show>
                      </td>
                      <td>
                        <button type="button" class="btn" onClick={() => void end(one.id)}>
                          Stop
                        </button>
                      </td>
                    </tr>
                  )}
                </For>
              </tbody>
            </table>
          </Show>
          <Show when={ended()}>
            <p class="note bad" role="alert">
              {ended()}
            </p>
          </Show>
        </section>
        <section class="settings-part" aria-labelledby="who-title">
          <h3 id="who-title">Who connected</h3>
          <p class="note">
            The server logs every connection, every capture and its end, with the name of the key. <a href={viewLink("log", "server=remote")}>Show the log</a>
          </p>
        </section>
      </Show>
      <ArmDialog ref={(el) => (dialog = el)} ceiling={ceiling} onArm={onArm} />
    </section>
  );
}

/** The page at `/groups/<name>`: the newest requests of every server of the group, and its captures. */
export function GroupView(props: { group: string }) {
  let dialog!: HTMLDialogElement;
  const tick = ticking();
  const [page] = createResource(tick, () => groupRequests(props.group));
  const [armed, { refetch }] = createResource(tick, () => groupCaptures(props.group).catch(() => undefined));
  const missing = () =>
    Object.entries(page.latest?.servers ?? {}).flatMap(([name, one]) => (one.missing ? [{ name, why: one.missing }] : []));
  const ceiling = () => narrowest(Object.values(armed.latest?.servers ?? {}).map((one) => one.ceiling));
  const onArm = async (body: CaptureArm) => {
    const reply = await armGroup(props.group, body);
    await refetch();
    const failed = Object.entries(reply.servers).flatMap(([name, one]) => {
      const why = one.missing ?? refusals(one);
      return why ? [`${name}: ${why}`] : [];
    });
    if (failed.length > 0) throw new Error(`Some servers did not start recording. ${failed.join(" ")}`);
  };
  const open = (name: string, link: string) => {
    selectServer(name);
    navigate(link);
  };
  return (
    <section class="settings group-view" aria-labelledby="group-title">
      <h2 id="group-title" class="title">
        Group {props.group}
      </h2>
      <Show when={missing().length > 0}>
        <div class="server-problem" role="alert">
          <For each={missing()}>
            {(one) => (
              <p>
                The server <strong>{one.name}</strong> is missing: {one.why}
              </p>
            )}
          </For>
        </div>
      </Show>
      <section class="settings-part" aria-labelledby="group-armed-title">
        <h3 id="group-armed-title">Recording now</h3>
        <Show when={ceiling()}>
          <button type="button" class="btn primary" onClick={() => dialog.showModal()}>
            Record requests on every server
          </button>
        </Show>
        <Show when={(armed.latest?.armed.length ?? 0) > 0} fallback={<p class="note">Nothing is recorded now.</p>}>
          <ul class="group-captures">
            <For each={armed.latest?.armed ?? []}>
              {(one) => (
                <li>
                  {one.server}: {one.key} records {one.scope}. It ends in {left(one.seconds_left)}.
                </li>
              )}
            </For>
          </ul>
        </Show>
      </section>
      <Show when={page.error && !page.latest}>
        <p class="note bad" role="alert">
          The requests could not load: {message(page.error)}
        </p>
      </Show>
      <table class="group-requests" aria-label="The newest requests of the group">
        <thead>
          <tr>
            <th scope="col">Server</th>
            <th scope="col">Request</th>
            <th scope="col" class="num">
              Status
            </th>
            <th scope="col" class="num">
              Time
            </th>
          </tr>
        </thead>
        <tbody>
          <For each={page.latest?.requests ?? []}>
            {(row) => (
              <tr>
                <td>{row.server}</td>
                <td>
                  <a
                    href={requestLink(row)}
                    onClick={(e) => {
                      e.preventDefault();
                      open(row.server, requestLink(row));
                    }}
                  >
                    {row.method} {row.path}
                  </a>
                </td>
                <td class="num">{row.status}</td>
                <td class="num">{(row.duration_us / 1000).toFixed(1)} ms</td>
              </tr>
            )}
          </For>
        </tbody>
      </table>
      <ArmDialog ref={(el) => (dialog = el)} ceiling={ceiling} onArm={onArm} />
    </section>
  );
}
