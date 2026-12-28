A server does not start when an ordinary account other than its own can change its configuration files.

A configuration file says what a program may do, such as read files or connect to a host. A person
who can change the file can give the program more rights. So the server checks every configuration
file, the folder of each one, and each secret file that the configuration names. If one fails, the
server does not start, and the error is `E0607`.

On Linux, a group that can only read the files passes the check. A group that can write them does
not pass. After `chmod 0664` on `nvs.toml`, the group can write the file, and the next start fails.

By default, the server keeps the sessions in the file `sessions/session.sqlite` in the data folder.
If another account can write to this file, `Core\Session` throws an `IOError`.

**Good to know:** `nvs run` does not make this check. `nvs config check` makes it only with
`--as <account>`. Give it the account that runs the server. The chapter "Installing on a host" lists
the permissions that pass on Windows and on Linux.
