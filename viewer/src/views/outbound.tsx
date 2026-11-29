// The outbound view: `/outbound` lists the outbound calls by kind and peer, the most total time first.
// A peer is what the calls reached: a host and port, a mail block, a cache store or a queue.
// Each row has two lines: the peer, and its kind with the class of the newest error it threw.
// The figures are the count, the failed calls, the total and the longest time, and the requests.
// A peer with a failed call has a red wash. `Enter` or a click searches for the calls to it.
// The list does not follow or pause: each new watermark loads the whole answer again.
// What it spends: the rows of one answer, at most 200 peers, while the view is open.

import { createEffect, createSignal, onCleanup, onMount, Show } from "solid-js";
import { outbound, watermarks, type Outbound, type OutboundPeer } from "../api.ts";
import { navigate } from "../router.ts";
import { Empty } from "../ui/empty.tsx";
import { List, type RowKey } from "../ui/list.tsx";
import { duration } from "./requests.tsx";

/** A peer row's height in pixels: two lines of text. */
const PEER_HEIGHT = 52;

/** The text of an error, for the list's error line. */
function message(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

/** A peer row's key: its kind and its peer. */
function peerKey(peer: OutboundPeer): string {
  return `${peer.kind} ${peer.peer}`;
}

/** The search for the calls of `peer`'s kind to it. A peer with a space is quoted. */
export function peerSearch(peer: OutboundPeer): string {
  const target = /\s/.test(peer.peer) ? `"${peer.peer}"` : peer.peer;
  return `/search?${new URLSearchParams({ q: `kind:${peer.kind} target:${target}` })}`;
}

/**
 * Loads the answer now and again on each new watermark. One load runs at a time. A watermark that
 * arrives during a load starts one more load when it ends.
 */
function liveOutbound() {
  const [answer, setAnswer] = createSignal<Outbound | null>(null);
  const [error, setError] = createSignal<unknown>(null);
  const abort = new AbortController();
  let running = false;
  let again = false;

  /** Loads the answer, or marks that one more load is due when a load is running. */
  const refresh = () => {
    if (running) {
      again = true;
      return;
    }
    running = true;
    outbound(abort.signal)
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

/** The cells of one peer's row, on two lines. */
function PeerCells(props: { peer: OutboundPeer }) {
  const p = () => props.peer;
  return (
    <>
      <span class="ob-peer" title={p().peer}>
        {p().peer}
      </span>
      <span class="ob-kind">
        <span class="ob-kind-name">{p().kind}</span>
        <Show when={p().error}>{(error) => <span class="ob-error">{error()}</span>}</Show>
      </span>
      <span class="num ob-count">{p().count}</span>
      <span class="num ob-failed">
        <Show when={p().failed > 0} fallback={<span class="ob-none">0</span>}>
          {p().failed}
        </Show>
      </span>
      <span class="num ob-total">{duration(p().total_us)}</span>
      <span class="num ob-max">{duration(p().max_us)}</span>
      <span class="num ob-requests">{p().requests}</span>
    </>
  );
}

/** `/outbound`: every kind and peer of the outbound calls, the most total time first. */
export function OutboundView() {
  const live = liveOutbound();
  const rows = () => live.answer()?.peers ?? [];
  /** The note above the list when the answer did not read or show everything, or an empty string. */
  const note = () => {
    const a = live.answer();
    if (!a) return "";
    const parts: string[] = [];
    if (a.partial) parts.push("Read over the newest 20,000 outbound calls.");
    if (a.cut) parts.push("Only the 200 peers with the most total time are shown.");
    return parts.join(" ");
  };
  const [selected, setSelected] = createSignal<RowKey | null>(null);
  // A selected peer that is gone from a new answer is no longer selected, and `List` selects the first.
  createEffect(() => {
    const at = selected();
    if (at !== null && !rows().some((peer) => peerKey(peer) === at)) setSelected(null);
  });

  return (
    <section class="outbound" aria-label="Outbound">
      <div class="outbound-head">
        <h2 class="title">Outbound</h2>
      </div>
      <Show when={note()}>{(text) => <p class="note ob-note">{text()}</p>}</Show>
      <List
        rows={rows()}
        key={peerKey}
        idPrefix="outbound"
        label="Outbound calls by peer, the most total time first"
        selected={selected()}
        onSelect={setSelected}
        onOpen={(peer) => navigate(peerSearch(peer))}
        openOnClick
        grid="outbound-grid"
        rowHeight={PEER_HEIGHT}
        rowClass={(peer) => ({ failing: peer.failed > 0 })}
        cols={
          <>
            <span>Peer and kind</span>
            <span class="num">Count</span>
            <span class="num">Failed</span>
            <span class="num">Total</span>
            <span class="num">Max</span>
            <span class="num">Requests</span>
          </>
        }
        loaded={live.answer() !== null}
        error={live.error() ? message(live.error()) : null}
        empty={
          <Empty icon="outbound" title="No outbound calls recorded yet">
            An HTTP call, a mail, a cache call, a queue push, an LDAP, IMAP or file transfer call, a
            rate limit check, a transaction or a schema apply shows here once your program makes one.
          </Empty>
        }
      >
        {(peer) => <PeerCells peer={peer} />}
      </List>
    </section>
  );
}
