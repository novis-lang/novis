- **A tools test that spawns a bare `bash` can run red only under the loop's driver.** On Windows
  the driver's PATH names `System32\bash.exe` first, the WSL launcher, and it changes a quoted
  `-c` line on its way to the distro. Run a test with `PATH="/c/Windows/system32:$PATH"` to
  reproduce, and spawn `bash()` from `tools/nv/test/bash.ts`, which is Git for Windows' own.
