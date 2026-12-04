// The difference between two dumps of a server's live blocks: the `blocks 1` line of the reload
// endpoint, in a build with `nvs-runtime`'s `blocks` feature (`crates/nvs-runtime/src/blocks.rs`).
// `serve-mem --blocks` prints it between each two rests, so a live-heap step names its blocks, and a
// traced size names the backtrace of each block it added.

import { readFileSync } from "node:fs";

/** One dump: each live block by `address size thread`, with its backtrace id, and the backtraces by id. */
export interface Dump {
  blocks: Map<string, { size: number; trace: string }>;
  traces: Map<string, string>;
  missed: number;
}

/** Parses a dump's text. */
export function parseDump(text: string): Dump {
  const blocks = new Map<string, { size: number; trace: string }>();
  const traces = new Map<string, string>();
  let missed = 0;
  const lines = text.split("\n");
  let i = 0;
  for (; i < lines.length; i++) {
    const line = lines[i]!;
    const m = /^([0-9a-f]+) (\d+) (\d+)(?: (#\d+))?$/.exec(line);
    if (m) {
      blocks.set(`${m[1]} ${m[2]} ${m[3]}`, { size: Number(m[2]), trace: m[4] ?? "" });
      continue;
    }
    const lost = /^missed (\d+)$/.exec(line);
    if (lost) {
      missed = Number(lost[1]);
      i++;
      break;
    }
  }
  let id = "";
  let body: string[] = [];
  const close = () => {
    if (id) traces.set(id, body.join("\n").trimEnd());
  };
  for (; i < lines.length; i++) {
    const line = lines[i]!;
    if (/^#\d+$/.test(line)) {
      close();
      id = line;
      body = [];
    } else body.push(line);
  }
  close();
  return { blocks, traces, missed };
}

/** What one size gained and lost between two dumps. */
export interface SizeChange {
  size: number;
  added: number;
  gone: number;
  /** The bytes of this size live after, less the bytes live before. */
  net: number;
}

/** The sizes whose live bytes differ between `before` and `after`, the largest change first, and the backtraces of the blocks `after` added. */
export function diffDumps(before: Dump, after: Dump): { sizes: SizeChange[]; traces: { trace: string; count: number; size: number }[] } {
  const by = new Map<number, SizeChange>();
  const of = (size: number) => by.get(size) ?? by.set(size, { size, added: 0, gone: 0, net: 0 }).get(size)!;
  const added = new Map<string, { count: number; size: number }>();
  for (const [key, block] of after.blocks) {
    if (before.blocks.has(key)) continue;
    const c = of(block.size);
    c.added++;
    c.net += block.size;
    if (block.trace) {
      const text = after.traces.get(block.trace) ?? block.trace;
      const seen = added.get(text) ?? added.set(text, { count: 0, size: block.size }).get(text)!;
      seen.count++;
    }
  }
  for (const [key, block] of before.blocks) {
    if (after.blocks.has(key)) continue;
    const c = of(block.size);
    c.gone++;
    c.net -= block.size;
  }
  const sizes = [...by.values()].filter((c) => c.net !== 0).sort((x, y) => Math.abs(y.net) - Math.abs(x.net) || x.size - y.size);
  const traces = [...added].map(([trace, s]) => ({ trace, ...s })).sort((x, y) => y.count - x.count);
  return { sizes, traces };
}

/** The lines `serve-mem --blocks` prints for the difference between the dumps at `beforePath` and `afterPath`. */
export function blockLines(beforePath: string, afterPath: string, frames = 30): string[] {
  const before = parseDump(readFileSync(beforePath, "utf8"));
  const after = parseDump(readFileSync(afterPath, "utf8"));
  const { sizes, traces } = diffDumps(before, after);
  const net = sizes.reduce((sum, c) => sum + c.net, 0);
  const out = [`       blocks: ${after.blocks.size} live, ${net >= 0 ? "+" : ""}${net} bytes since the last rest${after.missed ? `, ${after.missed} not recorded` : ""}`];
  for (const c of sizes.slice(0, 20)) {
    out.push(`         ${String(c.size).padStart(7)} B: +${c.added} -${c.gone}, ${c.net >= 0 ? "+" : ""}${c.net} bytes`);
  }
  for (const t of traces.slice(0, 5)) {
    out.push(`         ${t.count} new block(s) of ${t.size} B allocated at:`);
    for (const line of ownFrames(t.trace).slice(0, frames)) out.push(`           ${line}`);
  }
  return out;
}

/** A frame of the capture or of the allocator itself, which every backtrace starts with. */
const ALLOCATOR_FRAME = /^\s*\d+: (std::backtrace|std::thread::local|nvs_runtime::(blocks|budget)|nvs_runtime::_::__rust|alloc::alloc|core::alloc)/;

/** A backtrace's frame names, from the first frame past the allocator, without their `at` lines. */
export function ownFrames(trace: string): string[] {
  const names = trace.split("\n").filter((line) => !/^\s+at /.test(line));
  const first = names.findIndex((line) => !ALLOCATOR_FRAME.test(line));
  return first < 0 ? names : names.slice(first);
}
