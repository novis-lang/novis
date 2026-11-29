// The Code page. It has two tabs, and the tab is part of the link.
// Coverage (`/code`) shows each file with the times each line ran, added up over every recorded
// request and run.
// Copies (`/code?tab=copies`) lists the lines that copied a value, the most copies first. Each row
// has the line, the reason, and what the reason means. `Enter` or a click opens the line in your
// editor. Each new watermark loads the list again.
// What it spends: the rows of one answer, at most 200 sites, or the counts of at most 500 files.

import { createSignal, onCleanup, onMount, Show } from "solid-js";
import { copiesSummary, watermarks, type CopiesSummary, type CopySiteSum } from "../api.ts";
import { editorLink } from "../editor-link.ts";
import { openInEditor } from "../embed.ts";
import { Empty } from "../ui/empty.tsx";
import { List, type RowKey } from "../ui/list.tsx";
import { Site } from "../ui/site.tsx";
import { Tabs } from "../ui/tabs.tsx";
import { Coverage } from "./coverage.tsx";
import { saved } from "./saved.tsx";

/** A copy row's height in pixels: two lines of text. */
const COPY_HEIGHT = 52;

/** The text of an error, for the list's error line. */
function message(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

/** A copy row's key: its file hash, line and reason. */
function copyKey(site: CopySiteSum): string {
  return `${site.hash}:${site.line}:${site.reason}`;
}

/** The view at `/code`, with `query` the part of its link after `?`. */
export function CodeView(props: { query: string }) {
  const tab = () => (new URLSearchParams(props.query).get("tab") === "copies" ? "copies" : "coverage");
  return (
    <section class="code" aria-label="Code">
      <div class="toolbar">
        <h2 class="title code-title">Code</h2>
        <Tabs
          label="Code"
          current={tab()}
          tabs={[
            { id: "coverage", label: "Coverage", href: "/code" },
            { id: "copies", label: "Copies", href: "/code?tab=copies" },
          ]}
        />
      </div>
      <Show when={tab() === "copies"} fallback={<div class="code-coverage"><Coverage /></div>}>
        <CopyList />
      </Show>
    </section>
  );
}

/** Loads the copy sites now and again on each new watermark, one load at a time. */
function liveCopies() {
  const [answer, setAnswer] = createSignal<CopiesSummary | null>(null);
  const [error, setError] = createSignal<unknown>(null);
  const abort = new AbortController();
  let running = false;
  let again = false;

  const refresh = () => {
    if (running) {
      again = true;
      return;
    }
    running = true;
    copiesSummary(abort.signal)
      .then((next) => {
        setAnswer(next);
        setError(null);
      })
      .catch((err) => {
        if (!abort.signal.aborted) setError(err);
      })
      .finally(() => {
        running = false;
        if (again && !abort.signal.aborted) {
          again = false;
          refresh();
        }
      });
  };

  onMount(() => {
    refresh();
    watermarks(() => refresh(), abort.signal);
  });
  onCleanup(() => abort.abort());
  return { answer, error };
}

/** Opens `site` in the editor that frames the page, or else through the editor link. */
function openSite(site: CopySiteSum) {
  if (openInEditor(site, saved()?.path_mappings ?? [])) return;
  const to = editorLink(site, saved());
  if (to) window.location.href = to;
}

/** `/code?tab=copies`: every copy site, the most copies first. */
function CopyList() {
  const live = liveCopies();
  const rows = () => live.answer()?.sites ?? [];
  const note = () => {
    const a = live.answer();
    if (!a) return "";
    const parts: string[] = [];
    if (a.partial) parts.push("Read over the newest 20,000 copy records.");
    if (a.cut) parts.push("Only the 200 lines with the most copies are shown.");
    return parts.join(" ");
  };
  const [selected, setSelected] = createSignal<RowKey | null>(null);
  return (
    <>
      <p class="note code-note">These lines copied a value. A copy costs time, and the text under each line says how to remove it.</p>
      <Show when={note()}>{(text) => <p class="note code-note">{text()}</p>}</Show>
      <List
        rows={rows()}
        key={copyKey}
        idPrefix="copies"
        label="Lines that copied a value, the most copies first"
        selected={selected()}
        onSelect={setSelected}
        onOpen={openSite}
        grid="copies-grid"
        rowHeight={COPY_HEIGHT}
        cols={
          <>
            <span>Line and reason</span>
            <span class="num">Copies</span>
            <span class="num">Entries or bytes</span>
            <span class="num">Requests</span>
          </>
        }
        loaded={live.answer() !== null}
        error={live.error() ? message(live.error()) : null}
        empty={
          <Empty icon="code" title="No copies recorded yet">
            A line shows here when a recorded request or run copies a value there.
          </Empty>
        }
      >
        {(site) => (
          <>
            <span class="cp-site">
              <Site site={site} tabindex={-1} /> <span class="cp-reason">{site.reason}</span>
            </span>
            <span class="cp-help" title={site.help ?? undefined}>
              {site.help ?? ""}
            </span>
            <span class="num cp-copies">{site.copies}</span>
            <span class="num cp-units">{site.units}</span>
            <span class="num cp-requests">{site.requests}</span>
          </>
        )}
      </List>
    </>
  );
}
