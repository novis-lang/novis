`nvs service` installs a server as a service of the operating system, which starts it at every boot.

`nvs service install` stores one `nvs` command under a name you choose. You write the command after
`--`, and it must be `nvs serve` or `nvs run`. Every path in it must be a full path. `nvs service
start`, `stop` and `status` control the service. `nvs service unit` prints what `install` stores.
`nvs service uninstall` removes the service.

The service manager is systemd on Linux and the Service Control Manager on Windows. You install a
service as root on Linux, and as an administrator on Windows.

The stored command can name a configuration file with `--config`. `install` checks who can change each
of these files. If an ordinary account other than the service's
account can change one, `install` stops with `E0607` and changes nothing. `status` makes the same
check.

A port from 1 to 1023 is a privileged port. On Linux, an ordinary program may not listen on one. If
your server uses such a port, `install` also creates a socket unit, a systemd file that names the
port. systemd then opens the port and gives it to the server, so the service needs no extra
permission.

On Linux, the service has no memory limit of its own. To set one, run `systemctl edit` with the name of
the service and add `MemoryMax=` under `[Service]`. The server uses that limit after a restart.

**Good to know:** a service has no terminal. Set `[log] target` in `nvs.toml` to the file
for the server's log.

**The examples below** read the log file that a service uses, and show which ports are privileged.
