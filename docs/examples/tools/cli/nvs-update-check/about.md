`nvs update-check` checks whether a newer version of Novis is released. It prints the version you
run and the latest released version, one line for each step. It reads the latest release from
GitHub. The environment variable `NVS_UPDATE_URL` replaces the GitHub address. The request has no
data about your computer or about how you use Novis.

The command also deletes the folder `telemetry` in the data folder, if it exists. The data folder
is the folder where Novis keeps its own files, `.nvsdata` beside the `nvs` binary. Version 0.0.6
saved counts of the commands you ran in `telemetry`. No later version reads these counts, so the
folder is not needed.

The command always exits with status `0`. This is also true when it cannot connect. With `--json`,
it prints the result as JSON. A script reads the fields `update_available` and `error`.

**Good to know:** the example sets `NVS_UPDATE_URL` to a port on your own computer where nothing
listens. It does not connect to GitHub, so its last line says that the release could not be read.
