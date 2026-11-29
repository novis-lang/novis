// The Debug page at `/debug`: every record a `Core\Debug` call left, across every request and run.
// It has two tabs, and the tab is part of the link.
//
// Newest (`/debug?<filter>`) lists every dump, profile and trace, newest first, and follows new ones
// as the stream does (`createFeed`, `ui/list.tsx`). The filter is the kind, the call site, the route
// and words in a dumped value. A row shows the time, the kind, the site, the value on one line
// (`preview.ts`) or the profile's or trace's file, and the request or run it belongs to. The selected
// record is shown in full below the list: a dump's value as a tree, a profile's file with the ways to
// open it, or a trace's file.
//
// By site (`/debug?tab=sites`) lists one row per kind and call site: how many records the index has,
// the first and last time, and a dump site's newest value. It loads its first page again at each
// watermark, as the exceptions list does (`livePages`). A click opens Newest at that site and kind.
// A profile or a trace an older build wrote has no call site, so it is in Newest alone.
//
// What it spends: the rows loaded so far, at most `KEEP` records while following, each with its
// bounded value, and the sites loaded so far, a few hundred bytes each.

import { createSignal, For, Show } from "solid-js";
import {
  DEBUG_KINDS,
  debugFilter,
  debugQuery,
  debugRecords,
  debugSites,
  profileDownload,
  type DebugFilter,
  type DebugKind,
  type DebugRecord,
  type DebugSite,
  type DebugSites,
} from "../api.ts";
import { profileLink } from "../editor-link.ts";
import { dumped, preview } from "../preview.ts";
import { navigate, query, requestLink, runLink } from "../router.ts";
import { Method, Status } from "../ui/badges.tsx";
import { Empty } from "../ui/empty.tsx";
import { createFeed, List, type RowKey } from "../ui/list.tsx";
import { Site } from "../ui/site.tsx";
import { Tabs } from "../ui/tabs.tsx";
import { createSelection, livePages } from "./exceptions.tsx";
import { clock, KindDot, when } from "./feed.tsx";
import { OF_LABEL } from "./runs.tsx";
import { saved } from "./saved.tsx";
import { ValueTree } from "./value-tree.tsx";

/** The words for each kind in the filter and the rows. */
const KIND_LABEL: Record<DebugKind, string> = { dump: "Dump", profile: "Profile", trace: "Trace" };

function message(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

/** The link that opens Newest with `filter`. */
function newestLink(filter: DebugFilter): string {
  const q = debugQuery(filter);
  return q ? `/debug?${q}` : "/debug";
}

/** The page at `/debug`, with its tab and its filter in the link. */
export function DebugView() {
  const tab = () => (new URLSearchParams(query()).get("tab") === "sites" ? "sites" : "newest");
  return (
    <section class="debug" aria-label="Debug calls">
      <div class="toolbar">
        <h2 class="title debug-title">Debug calls</h2>
        <Tabs
          label="Debug calls"
          current={tab()}
          tabs={[
            { id: "newest", label: "Newest", href: "/debug" },
            { id: "sites", label: "By site", href: "/debug?tab=sites" },
          ]}
        />
      </div>
      <Show when={tab() === "sites"} fallback={<For each={[query()]}>{(q) => <Newest filter={debugFilter(q)} />}</For>}>
        <BySite />
      </Show>
    </section>
  );
}

/** The filter of Newest: the kind, the call site as `file:line`, the route and words in a value. */
function DebugForm(props: { filter: DebugFilter }) {
  let kind!: HTMLSelectElement;
  let site!: HTMLInputElement;
  let route!: HTMLInputElement;
  let text!: HTMLInputElement;
  const apply = (e: SubmitEvent) => {
    e.preventDefault();
    const next: DebugFilter = { kinds: kind.value ? [kind.value as DebugKind] : [] };
    const at = site.value.trim();
    const colon = at.lastIndexOf(":");
    const line = Number(at.slice(colon + 1));
    if (colon > 0 && Number.isInteger(line) && line > 0) {
      next.file = at.slice(0, colon);
      next.line = line;
    }
    if (route.value.trim()) next.route = route.value.trim();
    if (text.value.trim()) next.q = text.value.trim();
    navigate(newestLink(next));
  };
  const siteText = () => (props.filter.file ? `${props.filter.file}:${props.filter.line}` : "");
  return (
    <form class="filters" aria-label="Filter" onSubmit={apply}>
      <label>
        Kind{" "}
        <select ref={kind} name="kind" value={props.filter.kinds.length === 1 ? props.filter.kinds[0] : ""}>
          <option value="">All</option>
          <For each={DEBUG_KINDS}>{(one) => <option value={one}>{KIND_LABEL[one]}</option>}</For>
        </select>
      </label>
      <label>
        Site <input ref={site} name="site" size="22" placeholder="src/Shop.nvs:12" value={siteText()} autocomplete="off" spellcheck={false} />
      </label>
      <label>
        Route <input ref={route} name="route" size="14" placeholder="/items/{id}" value={props.filter.route ?? ""} autocomplete="off" />
      </label>
      <label>
        Value <input ref={text} name="q" size="16" placeholder="Words in the value" value={props.filter.q ?? ""} autocomplete="off" />
      </label>
      <button type="submit" class="btn small">
        Apply
      </button>
    </form>
  );
}

/** The request or the run a record belongs to, linked to its page. */
function OwnerLink(props: { record: DebugRecord }) {
  return (
    <span class="owner">
      <Show
        when={props.record.request}
        fallback={
          <Show when={props.record.run} fallback={<span class="note">No request</span>}>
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

/** What a row shows after the site: a dump's value on one line, or a profile's or trace's file. */
function summary(record: DebugRecord): string {
  if (record.kind !== "dump") return record.path ?? "";
  return record.elided ? "Too large to record" : preview(dumped(record.value));
}

/** What a site row shows last: a dump site's newest value, or nothing for a profile or trace site. */
function siteSummary(site: DebugSite): string {
  if (site.kind !== "dump") return "";
  return site.elided ? "Too large to record" : preview(dumped(site.value));
}

/** Newest: every record the filter keeps, newest first, live. */
function Newest(props: { filter: DebugFilter }) {
  const filter = props.filter;
  const feed = createFeed<DebugRecord, string>({
    load: async (at, signal) => {
      const page = await debugRecords(filter, at, signal);
      return { rows: page.records, older: page.older, watermark: page.watermark };
    },
    key: (record) => record.key,
    cursor: (record) => `${record.at_us}.${record.key}`,
  });
  const [selected, setSelected] = createSignal<RowKey | null>(null);
  const chosen = () => feed.rows().find((record) => record.key === selected());
  const open = (record: DebugRecord) => {
    if (record.request) navigate(requestLink(record.request));
    else if (record.run) navigate(runLink(record.run));
  };
  return (
    <div class="feed">
      <div class="toolbar">
        <DebugForm filter={filter} />
      </div>
      <List
        rows={feed.rows()}
        key={(record) => record.key}
        idPrefix="debug"
        label="Debug records, newest first"
        selected={selected()}
        onSelect={setSelected}
        onOpen={open}
        grid="debug-grid"
        rowKind={(record) => record.kind}
        cols={
          <>
            <span>Time</span>
            <span>Kind</span>
            <span>Site</span>
            <span>Value</span>
            <span>Request or run</span>
          </>
        }
        feed={feed}
        noun={["record", "records"]}
        empty={
          <Empty icon="debug" title="No debug records match this filter">
            They show here when your code calls <code>Core\Debug::dump</code>, <code>Core\Debug::startProfile</code> or{" "}
            <code>Core\Debug::startTrace</code>.
          </Empty>
        }
      >
        {(record) => (
          <>
            <span class="at">{clock(record.at_us)}</span>
            <span class="kind">
              <KindDot kind={record.kind} />
              {KIND_LABEL[record.kind]}
            </span>
            <span class="site">
              <Show when={record.file !== null && record.line !== null} fallback={<span class="note">No call site</span>}>
                <Site site={{ file: record.file!, line: record.line! }} tabindex={-1} />
              </Show>
            </span>
            <span class="text value-preview" title={summary(record)}>
              {summary(record)}
            </span>
            <OwnerLink record={record} />
          </>
        )}
      </List>
      <Show when={chosen()}>{(record) => <DebugDetail record={record()} />}</Show>
    </div>
  );
}

/** The selected record in full: a dump's whole value, a profile's file and how to open it, or a
 *  trace's file. */
function DebugDetail(props: { record: DebugRecord }) {
  const r = () => props.record;
  return (
    <section class="record-detail" aria-label="Selected record">
      <dl class="fields">
        <dt>Kind</dt>
        <dd class="detail-kind">
          <KindDot kind={r().kind} />
          {KIND_LABEL[r().kind]}
        </dd>
        <dt>Time</dt>
        <dd class="detail-time">{when(r().at_us)}</dd>
        <Show when={r().file !== null && r().line !== null}>
          <dt>Site</dt>
          <dd class="site">
            <Site site={{ file: r().file!, line: r().line! }} />
          </dd>
        </Show>
        <dt>{r().run ? "Run" : "Request"}</dt>
        <dd>
          <OwnerLink record={r()} />
        </dd>
        <Show when={r().kind === "dump"}>
          <dt>Value</dt>
          <dd class="detail-value">
            <Show when={!r().elided} fallback={<p class="note cut-note">This value was too large to record.</p>}>
              <ValueTree value={dumped(r().value)} prefix={`debug-${r().key}-value`} name={`Value dumped at ${r().file}:${r().line}`} />
            </Show>
          </dd>
        </Show>
        <Show when={r().kind === "profile"}>
          <dt>Profile</dt>
          <dd class="profile">
            <span class="site-text">{r().path}</span>{" "}
            <Show when={profileLink(r().path ?? "", saved())}>
              {(to) => (
                <>
                  <a href={to()} class="profile-open">
                    Open in VS Code
                  </a>{" "}
                </>
              )}
            </Show>
            <a href={profileDownload(r().id)} class="profile-download" download="">
              Download
            </a>
          </dd>
        </Show>
        <Show when={r().kind === "trace"}>
          <dt>Trace file</dt>
          <dd class="trace-file">
            <span class="site-text">{r().path}</span>
            <p class="note">The trace file is on the computer that ran the program.</p>
          </dd>
        </Show>
      </dl>
    </section>
  );
}

/** By site: one row per kind and call site, the site used last first. */
function BySite() {
  const live = livePages<DebugSites, DebugSite, string>({
    first: (signal) => debugSites(undefined, signal),
    older: (before, signal) => debugSites(before, signal),
    watermark: (page) => page.watermark,
    rows: (page) => page.sites,
    next: (page) => page.older,
    id: (site) => site.id,
  });
  const [selected, setSelected] = createSelection(live.rows, (site) => site.id);
  return (
    <List
      rows={live.rows()}
      key={(site) => site.id}
      idPrefix="debug-site"
      label="Call sites, the one used last first"
      selected={selected()}
      onSelect={setSelected}
      onOpen={(site) => navigate(newestLink({ kinds: [site.kind], file: site.file, line: site.line }))}
      openOnClick
      grid="debug-site-grid"
      cols={
        <>
          <span>Site</span>
          <span>Kind</span>
          <span class="num">Count</span>
          <span>First</span>
          <span>Last</span>
          <span>Newest value</span>
        </>
      }
      more={live.older() !== null}
      onEnd={live.loadMore}
      loaded={live.page() !== null}
      error={live.error() ? message(live.error()) : null}
      empty={
        <Empty icon="debug" title="No call sites yet">
          A site shows here when your code calls <code>Core\Debug::dump</code>, <code>Core\Debug::startProfile</code> or{" "}
          <code>Core\Debug::startTrace</code> there.
        </Empty>
      }
    >
      {(site) => (
        <>
          <span class="site">
            <Site site={site} tabindex={-1} />
          </span>
          <span class="kind">
            <KindDot kind={site.kind} />
            {KIND_LABEL[site.kind]}
          </span>
          <span class="num">{site.count}</span>
          <span class="at">{when(site.first_us)}</span>
          <span class="at">{when(site.last_us)}</span>
          <span class="text value-preview" title={siteSummary(site)}>
            {siteSummary(site)}
          </span>
        </>
      )}
    </List>
  );
}
