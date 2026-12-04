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
 * The trend of the resting private bytes over bursts 1 to `bursts`, which `--max-trend` bounds: the median
 * rest of the last bursts against the median of the first, each over up to three bursts. The rests swing by
 * tens of MB at one live heap, as the allocator keeps or returns pages, and a leak lifts every rest. The last
 * rest against the first reads the swing, and the lowest against the lowest read one low rest among the first
 * as the baseline (97.1 MB under rests of about 115 MB on Windows). The median of three drops one outlier at
 * either end.
 */
export function restTrend(rests: Map<number, { priv: number }>, bursts: number): { mb: number; label: string } {
  const span = Math.max(1, Math.min(3, Math.floor(bursts / 2)));
  const median = (from: number): number => {
    const sorted = Array.from({ length: span }, (_, i) => rests.get(from + i)!.priv).sort((a, b) => a - b);
    const at = (i: number) => sorted[i] ?? NaN;
    return span % 2 === 1 ? at((span - 1) / 2) : (at(span / 2 - 1) + at(span / 2)) / 2;
  };
  const mb = (median(bursts - span + 1) - median(1)) / 1048576;
  return { mb, label: `the median rest of bursts ${bursts - span + 1}-${bursts} against the median of bursts 1-${span}` };
}
