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
