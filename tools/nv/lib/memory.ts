// What a measured server holds: its private bytes and the size of a folder on disk. `bun nv serve-mem`
// and `bun nv lsp-start` sample both, so a long run shows disk growth beside memory.

import { spawnSync } from "node:child_process";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";

/** The process's private bytes: the memory it allocated, with no file mapping counted. `NaN` on another system. */
export function privateBytes(pid: number): number {
  if (process.platform === "win32") {
    const r = spawnSync("powershell.exe", ["-NoProfile", "-Command", `(Get-Process -Id ${pid}).PrivateMemorySize64`], { encoding: "utf8" });
    return Number(r.stdout.trim());
  }
  if (process.platform === "linux") {
    const status = readFileSync(`/proc/${pid}/status`, "utf8");
    return Number(status.match(/RssAnon:\s+(\d+)/)?.[1] ?? NaN) * 1024;
  }
  return NaN;
}

/** The bytes of every file under `dir`, followed into every folder. A file removed while it is walked counts as nothing. */
export function folderBytes(dir: string): number {
  let total = 0;
  let entries;
  try {
    entries = readdirSync(dir, { withFileTypes: true });
  } catch {
    return 0;
  }
  for (const e of entries) {
    const path = join(dir, e.name);
    if (e.isDirectory()) total += folderBytes(path);
    else if (e.isFile()) {
      try {
        total += statSync(path).size;
      } catch {
        // The store evicted the file between the listing and the stat.
      }
    }
  }
  return total;
}

/**
 * The trend of the resting private bytes over bursts 1 to `bursts`, which `--warn-trend` and `--max-trend` bound: the median
 * rest of the last bursts against the median of the first, each over up to three bursts. The rests swing by
 * tens of MB at one live heap, as the allocator keeps or returns pages, and a leak lifts every rest. The last
 * rest against the first reads the swing, and the lowest against the lowest read one low rest among the first
 * as the baseline (97.1 MB under rests of about 115 MB on Windows). The median of three drops one outlier at
 * either end.
 *
 * On nine bursts or more the base is bursts 4 to 6, so bursts 4-6 against 8-10 on ten (the user's d33).
 * A language server started warm from its index file rose 16 MB over bursts 1 to 4 and then stayed flat
 * within 6 MB, with its live heap flat to the byte: the heap's pages settle toward one layout over the first
 * bursts. A leak still lifts every rest after that, and the live heap's 0-byte bound is unchanged.
 */
export function restTrend(rests: Map<number, { priv: number }>, bursts: number): { mb: number; label: string } {
  const t = medianTrend(rests, bursts, bursts >= 9 ? 4 : 1, (r) => r.priv);
  return { mb: t.delta / 1048576, label: t.label };
}

/**
 * The trend of the resting live heap, which `--max-live-trend` bounds in bytes: the median rest of the last
 * bursts against the median of bursts 2 on. The live heap is exact, so this is the check that fails on a
 * leak. The rest pages move with the allocator, so `restTrend` alone fails runs of the same code: three
 * runs of one development server on Linux read 0.26, 4.09 and -0.17 MB with a flat live heap. The rule
 * holds the tenth run to where the second left the heap, so the first rest, which still holds what a
 * first walk or first request makes once, is not part of the baseline. A step at one late rest moves no
 * median, and a leak lifts every rest. `NaN` when a rest has no live heap.
 */
export function liveTrend(rests: Map<number, { live: number }>, bursts: number): { bytes: number; label: string } {
  const from = bursts > 2 ? 2 : 1;
  const t = medianTrend(rests, bursts, from, (r) => r.live);
  return { bytes: t.delta, label: t.label };
}

/** The median of `pick` over the last up to three rests against the median over the first up to three from `from`. */
function medianTrend<T>(rests: Map<number, T>, bursts: number, from: number, pick: (r: T) => number): { delta: number; label: string } {
  const span = Math.max(1, Math.min(3, Math.floor((bursts - from + 1) / 2)));
  const median = (start: number): number => {
    const sorted = Array.from({ length: span }, (_, i) => pick(rests.get(start + i)!)).sort((a, b) => a - b);
    const at = (i: number) => sorted[i] ?? NaN;
    return span % 2 === 1 ? at((span - 1) / 2) : (at(span / 2 - 1) + at(span / 2)) / 2;
  };
  const delta = median(bursts - span + 1) - median(from);
  return { delta, label: `the median rest of bursts ${bursts - span + 1}-${bursts} against the median of bursts ${from}-${from + span - 1}` };
}
