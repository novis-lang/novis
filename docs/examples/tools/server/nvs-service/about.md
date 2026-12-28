`nvs service` installs a server as a service of the operating system, which starts it at every boot.

`nvs service install` stores one `nvs` command under a name you choose. You write the command after
`--`, and it must be `nvs serve` or `nvs run`. Every path in it must be a full path. `start`, `stop` and
`status` control the service, and `uninstall` removes it.

You install a service as root on Linux, and as an administrator on Windows.

The service runs as `root` on Linux and as `LocalSystem` on Windows. `--account` sets another account.
If an ordinary account other than the service's account can change a configuration file, `install` stops
with `E0607`.

On Linux, only a program with a special right may listen on a port below 1024. For such a port,
`install` makes systemd open the port and give it to the server.

**Good to know:** a service has no terminal. Set `[log] target` in `nvs.toml` to the file for the
server's log.

**The examples below** read the log file that a service uses, and show which ports are privileged,
which means below 1024.
