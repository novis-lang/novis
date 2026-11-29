// The Errors page. It has two tabs, and the tab is part of the link.
// Exceptions (`/exceptions`) lists the groups of uncaught throws, one class at one site.
// `/exceptions?class=&file=&line=` shows one group, the stack of its latest throw (`ui/stack.tsx`),
// the newest runs that threw it, and its requests, newest first.
// Faults (`/exceptions?tab=faults&cause=<cause>`) lists the panics, limit hits and failed TLS
// connections, newest first, each with its cause, its message and a link to its request or run.
// Both lists are the shared `List` (`ui/list.tsx`). They do not follow or pause: each new watermark
// loads their first page again, through `livePages` below, which the Debug page's By site tab
// (`debug.tsx`) uses too.
// In one group's list, `m` or the Mark button marks a request to compare, as in the request list.
// What it spends: the rows loaded so far, a few hundred bytes each, while the view is open, and one
// timer that redraws the ages of one group's requests every ten seconds.

import { createEffect, createSignal, For, onCleanup, onMount, Show } from "solid-js";
import {
  ApiError,
  exceptionKey,
  exceptionQuery,
  exceptionRequests,
  exceptions,
  FAULT_CAUSES,
  faults,
  watermarks,
  type ExceptionGroup,
  type ExceptionKey,
  type ExceptionPage,
  type ExceptionRequests,
  type Fault,
  type FaultCause,
  type FaultPage,
  type RequestRow,
} from "../api.ts";
import { ignored } from "../keys.ts";
import { navigate, requestLink, runLink } from "../router.ts";
import { Method, Status } from "../ui/badges.tsx";
import { Empty } from "../ui/empty.tsx";
import { List, type RowKey } from "../ui/list.tsx";
import { Site } from "../ui/site.tsx";
import { Stack } from "../ui/stack.tsx";
import { Tabs } from "../ui/tabs.tsx";
import { Spark } from "../ui/tile.tsx";
import { isMarked, MarkState, openLink, toggleMark } from "./compare.tsx";
import { age, createNow, duration, REQUEST_ROW, RequestCells, RequestColumns } from "./requests.tsx";
import { OF_LABEL } from "./runs.tsx";
import { SaveButton } from "./saved.tsx";
import { when } from "./stream.tsx";

/** A group row's height in pixels: two lines of text. */
const GROUP_HEIGHT = 52;

function message(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

/** A fault row's height in pixels: two lines of text. */
const FAULT_HEIGHT = 52;

/** The words for each fault cause in the filter and the rows. */
const CAUSE_LABEL: Record<FaultCause, string> = {
  panic: "Panic",
  memory_limit: "Memory limit",
  cpu_time: "CPU time limit",
  timeout: "Time limit",
  output_limit: "Output limit",
  tls: "TLS connection",
};

/** The view at `/exceptions`, with `query` the part of its link after `?`. */
export function ExceptionsView(props: { query: string }) {
  const key = exceptionKey(props.query);
  const params = () => new URLSearchParams(props.query);
  const tab = () => (params().get("tab") === "faults" ? "faults" : "exceptions");
  const cause = () => {
    const value = params().get("cause");
    return FAULT_CAUSES.find((one) => one === value);
  };
  if (key) return <GroupView key={key} />;
  return (
    <section class="exceptions" aria-label="Errors">
      <div class="toolbar">
        <h2 class="title exc-title">Errors</h2>
        <Tabs
          label="Errors"
          current={tab()}
          tabs={[
            { id: "exceptions", label: "Exceptions", href: "/exceptions" },
            { id: "faults", label: "Faults", href: "/exceptions?tab=faults" },
          ]}
        />
      </div>
      <Show when={tab() === "faults"} fallback={<GroupList />}>
        <For each={[cause()]}>{(one) => <FaultList cause={one} />}</For>
      </Show>
    </section>
  );
}

/** The link to the Faults tab with `cause`, or every cause. */
function faultsLink(cause: FaultCause | undefined): string {
  return cause ? `/exceptions?tab=faults&cause=${cause}` : "/exceptions?tab=faults";
}

/** The request or the run a fault happened in, linked to its page. */
function FaultOwner(props: { fault: Fault }) {
  return (
    <span class="owner fault-owner">
      <Show
        when={props.fault.request}
        fallback={
          <Show when={props.fault.run} fallback={<span class="note">No request</span>}>
            {(run) => (
              <a href={runLink(run())} tabindex="-1">
                {OF_LABEL[run().of]} <span class="owner-path">{run().name}</span>
              </a>
            )}
          </Show>
        }
      >
        {(owner) => (
          <a href={requestLink(owner())} tabindex="-1">
            <Method value={owner().method} /> <span class="owner-path">{owner().path}</span> <Status code={owner().status} />
          </a>
        )}
      </Show>
    </span>
  );
}

/** The link a fault row opens: its request or its run. */
function faultLink(fault: Fault): string | null {
  if (fault.request) return requestLink(fault.request);
  if (fault.run) return runLink(fault.run);
  return null;
}

/** `/exceptions?tab=faults`: every fault, newest first, of one cause when `cause` is given. */
function FaultList(props: { cause: FaultCause | undefined }) {
  const cause = props.cause;
  const live = livePages<FaultPage, Fault, number>({
    first: (signal) => faults(cause, undefined, signal),
    older: (before, signal) => faults(cause, before, signal),
    watermark: (page) => page.watermark,
    rows: (page) => page.faults,
    next: (page) => page.older,
    id: (fault) => fault.id,
  });
  const [selected, setSelected] = createSelection(live.rows, (fault) => fault.id);
  let select!: HTMLSelectElement;
  return (
    <>
      <form
        class="filters"
        aria-label="Filter"
        onSubmit={(e) => {
          e.preventDefault();
          navigate(faultsLink(FAULT_CAUSES.find((one) => one === select.value)));
        }}
      >
        <label>
          Cause{" "}
          <select ref={select} name="cause" value={cause ?? ""}>
            <option value="">All</option>
            <For each={FAULT_CAUSES}>{(one) => <option value={one}>{CAUSE_LABEL[one]}</option>}</For>
          </select>
        </label>
        <button type="submit" class="btn small">
          Apply
        </button>
      </form>
      <List
        rows={live.rows()}
        key={(fault) => fault.id}
        idPrefix="fault"
        label="Faults, the most recent first"
        selected={selected()}
        onSelect={setSelected}
        onOpen={(fault) => {
          const to = faultLink(fault);
          if (to) navigate(to);
        }}
        openOnClick
        grid="fault-grid"
        rowHeight={FAULT_HEIGHT}
        cols={
          <>
            <span>Cause</span>
            <span>Request or run</span>
            <span>Time</span>
          </>
        }
        more={live.older() !== null}
        onEnd={live.loadMore}
        loaded={live.page() !== null}
        error={live.error() ? message(live.error()) : null}
        empty={
          <Empty icon="errors" title="No faults yet">
            They show here when a request or a run stops at a limit or a panic, or when a TLS connection fails.
          </Empty>
        }
      >
        {(fault) => (
          <>
            <span class="fault-cause bad">{fault.cause ? CAUSE_LABEL[fault.cause] : "Fault"}</span>
            <FaultOwner fault={fault} />
            <span class="at fault-at">{when(fault.at_us)}</span>
            <span class="fault-message">{fault.message ?? "No message"}</span>
          </>
        )}
      </List>
    </>
  );
}

/** The throws over time: one bar per equal span of time, oldest on the left. A span with a throw is
 *  drawn in the error colour. */
function Throws(props: { counts: number[] }) {
  return (
    <span class="exc-chart">
      <Spark values={props.counts} bad={props.counts.map((n) => n > 0)} label="Throws over time" />
    </span>
  );
}

/** The cells of one group's row, on two lines. */
function GroupCells(props: { group: ExceptionGroup }) {
  const g = () => props.group;
  return (
    <>
      <span class="exc-class exc">{g().class}</span>
      <span class="site exc-at">
        <Site site={g()} tabindex={-1} />
      </span>
      <span class="num exc-count">{g().count}</span>
      <Throws counts={g().chart} />
      <span class="at exc-last">Last {when(g().last_us)}</span>
      <span class="exc-message">{g().message ?? "No message"}</span>
      <span class="note exc-routes">{g().routes.join(", ")}</span>
      <span class="at exc-first">First {when(g().first_us)}</span>
    </>
  );
}

/**
 * Loads one live, paged list: its first page now and on each new watermark, and older pages with
 * `before` on request. A group changes in place as throws arrive, so the first page is loaded whole
 * again, and goes over the rows already loaded. A first page that does not reach those rows replaces them.
 */
export function livePages<P, T, C extends string | number>(load: {
  first: (signal: AbortSignal) => Promise<P>;
  older: (before: C, signal: AbortSignal) => Promise<P>;
  watermark: (page: P) => number;
  rows: (page: P) => T[];
  next: (page: P) => C | null;
  id: (row: T) => number;
}) {
  const [rows, setRows] = createSignal<T[]>([]);
  const [older, setOlder] = createSignal<C | null>(null);
  const [page, setPage] = createSignal<P | null>(null);
  const [error, setError] = createSignal<unknown>(null);
  const [loadingOlder, setLoadingOlder] = createSignal(false);
  let seen = -1;
  /** Older pages loaded since the first, so a new first page keeps their rows and their cursor. */
  let extended = false;
  let chain = Promise.resolve();
  const abort = new AbortController();

  const showFirst = (next: P) => {
    seen = load.watermark(next);
    const fresh = load.rows(next);
    const ids = new Set(fresh.map(load.id));
    const gap = load.next(next) !== null && !rows().some((row) => ids.has(load.id(row)));
    if (!extended || gap) {
      setRows(fresh);
      setOlder(() => load.next(next));
      extended = false;
    } else setRows([...fresh, ...rows().filter((row) => !ids.has(load.id(row)))]);
    setPage(() => next);
    setError(null);
  };

  const refresh = () => {
    chain = chain
      .then(async () => showFirst(await load.first(abort.signal)))
      .catch((err) => {
        if (!abort.signal.aborted) setError(err);
      });
  };

  const loadMore = () => {
    const before = older();
    // After a failure the view waits for the next watermark, so a broken service is not asked again
    // and again.
    if (before === null || loadingOlder() || error()) return;
    setLoadingOlder(true);
    load
      .older(before, abort.signal)
      .then((more) => {
        if (older() !== before) return;
        extended = true;
        const have = new Set(rows().map(load.id));
        setRows([...rows(), ...load.rows(more).filter((row) => !have.has(load.id(row)))]);
        setOlder(() => load.next(more));
      })
      .catch((err) => {
        if (!abort.signal.aborted) setError(err);
      })
      .finally(() => setLoadingOlder(false));
  };

  onMount(() => {
    refresh();
    watermarks((batch) => {
      if (batch > seen) refresh();
    }, abort.signal);
  });
  onCleanup(() => abort.abort());

  return { rows, older, page, error, loadMore };
}

/** The selected row's key. When the selected row is gone from `rows`, nothing is selected, and `List`
 *  then selects the first row. */
export function createSelection<T>(rows: () => T[], key: (row: T) => RowKey) {
  const [selected, setSelected] = createSignal<RowKey | null>(null);
  createEffect(() => {
    const at = selected();
    if (at !== null && !rows().some((row) => key(row) === at)) setSelected(null);
  });
  return [selected, setSelected] as const;
}

/** `/exceptions`: every group, the group thrown last first. */
function GroupList() {
  const live = livePages<ExceptionPage, ExceptionGroup, string>({
    first: (signal) => exceptions(undefined, signal),
    older: (before, signal) => exceptions(before, signal),
    watermark: (page) => page.watermark,
    rows: (page) => page.groups,
    next: (page) => page.older,
    id: (group) => group.id,
  });
  const [selected, setSelected] = createSelection(live.rows, (group) => group.id);
  return (
    <>
      <List
        rows={live.rows()}
        key={(group) => group.id}
        idPrefix="exception"
        label="Exceptions, the most recent first"
        selected={selected()}
        onSelect={setSelected}
        onOpen={(group) => navigate(`/exceptions?${exceptionQuery(group)}`)}
        openOnClick
        grid="exc-grid"
        rowHeight={GROUP_HEIGHT}
        cols={
          <>
            <span>Exception</span>
            <span>Thrown at</span>
            <span class="num">Count</span>
            <span>Throws over time</span>
            <span>Seen</span>
          </>
        }
        more={live.older() !== null}
        onEnd={live.loadMore}
        loaded={live.page() !== null}
        error={live.error() ? message(live.error()) : null}
        empty={
          <Empty icon="errors" title="No exceptions yet">
            They show here when a request throws an exception and does not catch it.
          </Empty>
        }
      >
        {(group) => <GroupCells group={group} />}
      </List>
    </>
  );
}

/** `/exceptions?class=&file=&line=`: one group and the requests that threw it, newest first. A request
 *  opens its page at the exception (`#exception`), and Escape goes back to every group. */
function GroupView(props: { key: ExceptionKey }) {
  const key = props.key;
  const live = livePages<ExceptionRequests, RequestRow, number>({
    first: (signal) => exceptionRequests(key, undefined, signal),
    older: (before, signal) => exceptionRequests(key, before, signal),
    watermark: (page) => page.watermark,
    rows: (page) => page.requests,
    next: (page) => page.older,
    id: (row: RequestRow) => row.id,
  });
  const group = () => live.page()?.group ?? null;
  const [selected, setSelected] = createSelection(live.rows, (row) => row.id);
  const selectedRow = () => live.rows().find((row) => row.id === selected());
  const now = createNow();
  const mark = (row: RequestRow | undefined) => {
    if (row) toggleMark(row);
  };
  /** A request opens at its exception, or beside the marked request when one is marked. */
  const open = (row: RequestRow) => {
    const to = openLink(row);
    navigate(to === requestLink(row) ? `${to}#exception` : to);
  };
  const missing = () => {
    const err = live.error();
    return err instanceof ApiError && err.status === 404;
  };

  const onKey = (e: KeyboardEvent) => {
    if (ignored(e) || e.key !== "Escape") return;
    e.preventDefault();
    navigate("/exceptions");
  };
  onMount(() => document.addEventListener("keydown", onKey));
  onCleanup(() => document.removeEventListener("keydown", onKey));

  return (
    <section class="exceptions exc-one" aria-label="Exception">
      <div class="exc-summary">
        <div class="exc-bar">
          <a href="/exceptions" class="back">
            Back to all exceptions
          </a>
          <SaveButton view="exceptions" query={() => exceptionQuery(key)} />
        </div>
        <Show when={live.error() && !missing()}>
          <p class="note bad" role="alert">
            This exception could not load: {message(live.error())}
          </p>
        </Show>
        <Show when={missing()}>
          <p class="note">No request threw this exception at this line.</p>
        </Show>
        <Show when={!live.error() && !group()}>
          <p class="note">Loading.</p>
        </Show>
        <Show when={group()}>
          {(g) => (
            <>
              <h2 class="title exc-class bad">{g().class}</h2>
              <p class="exc-message">{g().message ?? "No message"}</p>
              <dl class="fields">
                <dt>Thrown at</dt>
                <dd class="site">
                  <Site site={g()} />
                </dd>
                <dt>Count</dt>
                <dd class="exc-count">{g().count}</dd>
                <dt>First</dt>
                <dd>{when(g().first_us)}</dd>
                <dt>Last</dt>
                <dd>{when(g().last_us)}</dd>
                <dt>Routes</dt>
                <dd class="exc-routes">{g().routes.join(", ")}</dd>
                <dt>Throws over time</dt>
                <dd>
                  <Throws counts={g().chart} />
                </dd>
              </dl>
              <Show when={g().sampled}>
                <p class="note">The chart and the routes count only the 1000 most recent throws.</p>
              </Show>
              <Show when={live.page()?.latest}>{(latest) => <Stack stack={latest()} />}</Show>
              <Show when={(live.page()?.runs.length ?? 0) > 0}>
                <h3 class="exc-runs-title">Runs that threw it</h3>
                <ul class="exc-runs">
                  <For each={live.page()!.runs}>
                    {(run) => (
                      <li>
                        <a href={`${runLink(run)}#exception`}>
                          {OF_LABEL[run.of]} <code>{run.name}</code>
                        </a>{" "}
                        <span class="note">
                          {duration(run.duration_us)} · {age(run.start_us, now())} ago
                        </span>
                      </li>
                    )}
                  </For>
                </ul>
              </Show>
            </>
          )}
        </Show>
      </div>
      <List
        rows={live.rows()}
        key={(row) => row.id}
        idPrefix="request"
        label="Requests that threw this exception, newest first"
        selected={selected()}
        onSelect={setSelected}
        onOpen={open}
        openOnClick
        grid="request-grid"
        rowHeight={REQUEST_ROW}
        rowClass={(row) => ({ threw: row.exception !== null, marked: isMarked(row) })}
        describe={(row) => (isMarked(row) ? "Marked to compare" : undefined)}
        cols={<RequestColumns />}
        more={live.older() !== null}
        onEnd={live.loadMore}
        loaded={live.page() !== null}
        keys={{ m: mark }}
        actions={
          <>
            <span class="spacer" />
            <button
              type="button"
              class="btn small mark"
              onClick={() => mark(selectedRow())}
              disabled={!selectedRow()?.span}
              aria-pressed={selectedRow() && isMarked(selectedRow()!) ? "true" : "false"}
              aria-keyshortcuts="m"
            >
              Mark to compare
            </button>
            <MarkState />
          </>
        }
      >
        {(row) => <RequestCells row={row} now={now()} />}
      </List>
    </section>
  );
}
