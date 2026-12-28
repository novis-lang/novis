A server does not start when an account other than its own can write to its configuration files.

A configuration file says what a program may do, such as read files or connect to a host. A person
who can change the file can change these rights. So the server checks every file that the
configuration reads, the directory of each file, and each secret file that it names. If the check
fails for one of them, the start stops with the error `E0607`.

On Linux, a group that can only read the files passes the check. A group that can write them does
not pass. After `chmod 0664` on `nvs.toml`, the group can write the file, and the next start fails.

By default, the server keeps the sessions in the file `sessions/session.sqlite` in the data folder. It
checks this file too. If another account can write to it, `Core\Session` throws an `IOError` and reads
no session.

**Good to know:** the server applies this check. In this version, `nvs run` and `nvs config check`
do not apply it. The chapter "Installing on a host" lists the permissions that pass on Windows and
on Linux, the commands that set them, and the meaning of each error message.
