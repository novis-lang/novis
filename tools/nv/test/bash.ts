// The `bash` a test runs a shell line in. On Windows a bare `bash` is whichever one the PATH names
// first, and `System32\bash.exe` is the WSL launcher: it passes a quoted `-c` line on to the distro
// changed, so a line that is right reads wrong. There the test takes Git for Windows' own `bash.exe`,
// found beside the `git` the tests already need. Elsewhere `bash` is the system's.

import { existsSync } from "node:fs";
import { join } from "node:path";

let found: string | undefined;

export function bash(): string {
  if (found !== undefined) return found;
  found = "bash";
  if (process.platform !== "win32") return found;
  // `git --exec-path` is `<prefix>/<mingw64 or clangarm64>/libexec/git-core`, and bash is `<prefix>/bin`.
  const r = Bun.spawnSync(["git", "--exec-path"]);
  const exec = r.stdout.toString().trim();
  const candidate = join(exec, "..", "..", "..", "bin", "bash.exe");
  if (r.exitCode === 0 && exec !== "" && existsSync(candidate)) found = candidate;
  else throw new Error(`no Git for Windows bash.exe beside git's exec path ${JSON.stringify(exec)}`);
  return found;
}
