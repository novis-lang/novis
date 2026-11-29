// This view shows which lines of a file one request or one run ran. With no request or run named, it
// shows the counts of every recorded request and run added together. A line that ran more often has a
// darker green background, in four steps a legend above the source shows. Each line number opens that
// line in your editor. Only the lines on screen are in the page, so a long file stays fast. The view
// notes when the file changed after the request or the run.
// What it spends: one record's counts, or the summed counts of at most 500 files, and the text of the
// one file on screen.

import { createMemo, createResource, createSignal, For, Match, Show, Switch } from "solid-js";
import { coverage, coverageSummary, source, type CoverageRef } from "../api.ts";
import { embedded } from "../base.ts";
import { editorLink } from "../editor-link.ts";
import { heat } from "../heat.ts";
import { siteClick } from "../ui/site.tsx";
import { saved } from "./saved.tsx";

/** A line's height in pixels. `.source-line` in `styles/coverage.css` has the same. */
export const LINE_HEIGHT = 20;
/** Lines kept in the DOM above and below the screen, so a short scroll shows no gap. */
const OVERSCAN = 10;
function message(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

/** The counts the view draws: one record's, or the sum of many with the record each file is read through. */
interface Counts {
  files: Record<string, Record<string, number>>;
  /** File path to the coverage record `GET /api/source` reads it with. Absent for one record. */
  sources?: Record<string, number>;
  /** The note above the file for summed counts, or an empty string. */
  note: string;
}

/** The note above summed counts: how many records they add up, and what was left out. */
function summedNote(records: number, elided: number, partial: boolean, cut: boolean): string {
  const parts = [`Added up over the newest ${records} ${records === 1 ? "record" : "records"} with coverage.`];
  if (elided > 0) parts.push(`${elided} of them ${elided === 1 ? "was" : "were"} too long to record.`);
  if (partial) parts.push("Older records are not counted.");
  if (cut) parts.push("Only the first 500 files are shown.");
  return parts.join(" ");
}

/**
 * The coverage of one request, or of one run when `noun` is `run`. With no `coverage`, the counts
 * of every recorded request and run are added together.
 */
export function Coverage(props: { coverage?: CoverageRef; noun?: string }) {
  const summed = () => props.coverage === undefined;
  const noun = () => (summed() ? "request" : (props.noun ?? "request"));
  const [counts] = createResource<Counts, number>(
    () => props.coverage?.id ?? 0,
    async (id) => {
      if (id !== 0) return { files: (await coverage(id)).files, note: "" };
      const sum = await coverageSummary();
      return { files: sum.files, sources: sum.sources, note: summedNote(sum.records, sum.elided, sum.partial, sum.cut) };
    },
  );
  const files = createMemo(() => (counts.error ? [] : Object.keys(counts()?.files ?? {}).sort()));
  const [picked, setPicked] = createSignal<string | null>(null);
  const file = () => picked() ?? files()[0] ?? null;
  const [text] = createResource(
    () => {
      const f = file();
      const id = props.coverage?.id ?? counts()?.sources?.[f ?? ""];
      return f === null || id === undefined ? false : { id, file: f };
    },
    ({ id, file }) => source(id, file),
  );
  const lines = createMemo(() => (text.error ? [] : (text()?.text.replace(/\n$/, "").split("\n") ?? [])));
  const hits = createMemo(() => {
    const f = file();
    return f === null ? {} : (counts()?.files[f] ?? {});
  });
  const most = createMemo(() => Math.max(0, ...Object.values(hits())));
  const ran = () => Object.keys(hits()).length;

  return (
    <section class="coverage" aria-labelledby="coverage-title">
      <h3 id="coverage-title">Coverage</h3>
      <Switch>
        <Match when={props.coverage?.elided}>
          <p class="note cut-note">The coverage of this {noun()} was too long to record.</p>
        </Match>
        <Match when={counts.error}>
          <p class="note bad" role="alert">
            The coverage could not load: {message(counts.error)}
          </p>
        </Match>
        <Match when={counts.loading}>
          <p class="note">Loading the coverage.</p>
        </Match>
        <Match when={files().length === 0}>
          <p class="note">
            <Show when={summed()} fallback={`This ${noun()} ran no lines that were counted.`}>
              No recorded request or run has counted lines yet. A development server counts them when <code>[debug] mode</code>{" "}
              includes <code>coverage</code>.
            </Show>
          </p>
        </Match>
        <Match when={file()}>
          {(f) => (
            <>
              <Show when={counts()?.note}>{(note) => <p class="note coverage-summed">{note()}</p>}</Show>
              <div class="coverage-head">
                <label class="coverage-pick">
                  <span class="coverage-label">File</span>
                  <select class="coverage-file" value={f()} onChange={(e) => setPicked(e.currentTarget.value)}>
                    <For each={files()}>{(name) => <option value={name}>{name}</option>}</For>
                  </select>
                </label>
                <span class="note">
                  {ran()} {ran() === 1 ? "line" : "lines"} ran. The most-run line ran {most()} {most() === 1 ? "time" : "times"}.
                </span>
                <span class="coverage-legend" aria-hidden="true">
                  Ran less
                  <For each={[1, 2, 3, 4]}>{(step) => <span class={`swatch heat-${step}`} />}</For>
                  Ran more
                </span>
              </div>
              <Switch>
                <Match when={text.error}>
                  <p class="note bad" role="alert">
                    The file could not load: {message(text.error)}
                  </p>
                </Match>
                <Match when={text.loading}>
                  <p class="note">Loading the file.</p>
                </Match>
                <Match when={text()}>
                  {(loaded) => (
                    <>
                      <Show when={loaded().changed}>
                        <p class="note coverage-changed">
                          {summed() ? "This file changed after the newest request that ran it." : `This file changed after the ${noun()} ran.`} The counts may not match the lines.
                        </p>
                      </Show>
                      <Source file={f()} lines={lines()} hits={hits()} most={most()} />
                    </>
                  )}
                </Match>
              </Switch>
            </>
          )}
        </Match>
      </Switch>
    </section>
  );
}

/** The lines of `file`, with only those on screen in the DOM. */
function Source(props: { file: string; lines: string[]; hits: Record<string, number>; most: number }) {
  const [scrollTop, setScrollTop] = createSignal(0);
  const [height, setHeight] = createSignal(512);
  const first = createMemo(() => Math.max(0, Math.floor(scrollTop() / LINE_HEIGHT) - OVERSCAN));
  const end = createMemo(() => Math.min(props.lines.length, Math.ceil((scrollTop() + height()) / LINE_HEIGHT) + OVERSCAN));
  const shown = createMemo(() => {
    const out: number[] = [];
    for (let i = first(); i < end(); i++) out.push(i);
    return out;
  });
  return (
    <div
      class="source"
      tabindex="0"
      role="region"
      aria-label={`Source of ${props.file}, with the times each line ran`}
      ref={(el) => queueMicrotask(() => setHeight(el.clientHeight || 512))}
      onScroll={(e) => setScrollTop(e.currentTarget.scrollTop)}
    >
      <div class="source-lines" style={{ height: `${props.lines.length * LINE_HEIGHT}px` }}>
        <For each={shown()}>
          {(i) => {
            const count = () => props.hits[String(i + 1)] ?? 0;
            const step = () => heat(count(), props.most);
            return (
              <div class={`source-line${step() ? ` heat-${step()}` : ""}`} style={{ top: `${i * LINE_HEIGHT}px` }}>
                <span class="number">
                  <Show when={editorLink({ file: props.file, line: i + 1 }, saved()) ?? (embedded ? "#" : null)} fallback={i + 1}>
                    {(to) => (
                      <a
                        href={to()}
                        class="site-link"
                        title={`Open ${props.file}:${i + 1} in your editor`}
                        onClick={(e) => siteClick({ file: props.file, line: i + 1 })(e)}
                      >
                        {i + 1}
                      </a>
                    )}
                  </Show>
                </span>
                <span class="count">{count() ? `${count()}×` : ""}</span>
                <span class="code">{props.lines[i]}</span>
              </div>
            );
          }}
        </For>
      </div>
    </div>
  );
}
