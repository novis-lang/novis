Hardcoded in Rust, with no script execution — there is nothing left here that could throw, panic or
need a further tier, because this is the floor. It writes to an operator-owned sink named by `[log]
target`: `stderr`, `file:<path>` or `syslog`. `syslog` sends each record as one datagram to the local
daemon's socket, at the `user` facility and the record's `rule:errors/log-level` severity; only a Unix
host has that socket, so on Windows the boot refuses it. With no target in any file it is `stderr`, except in a
process a service manager started, where it is `file:` the data folder's `logs/nvs.log`; a service with
no usable data folder keeps `stderr`. The check reads where the key was written, so a `stderr` an
operator wrote is kept. A service has no terminal, and its `stderr` is the journal or the Event Log,
where a busy server's records crowd out the service manager's own.

That destination is every writer's, `Core\Log::write` included, and **a record never reaches the
program's output**: under `nvs run` it leaves stdout to what the program printed, and inside a request
it is never part of the response body, where it would show a client its source path, the request id
and its fields unescaped. So `Core\Out::capture` never captures a record either
(`crates/nvs-cli/tests/serve_isolation.rs`'s
`a_record_written_with_no_log_target_stays_out_of_the_response_body`).

It fires when `[log] handler` is unset or `rule:errors/handler-script` failed for any reason, at the root
of a CLI program and of a served request. A `spawn script` child and a request a test makes write no
floor record, because the parent program gets the failure as a value
(`rule:security/isolate-shares-nothing`). **If
even this write fails — a full disk, a broken pipe — the failure is swallowed**, and the request
tears down normally regardless. That is deliberately boring: an undefined "what then" at the true
floor is worse than a defined "give up".

Because it writes unconditionally, it is bounded against the disk it writes to. A file target
rotates under a retention bound, `[log] max_size` and `[log] keep`, and repeated identical records
inside a window coalesce into one record carrying a `count`. Both bounds sit on the sink, so no
caller has to be trusted to be rare.

It is bounded against the request's memory too. A visitor may have written a part of an error's
message, so a record keeps the first 16 KiB of one and says how many bytes it left out. `$e->message`
is whole in the program. Where the request has no room for the rest of the record, the floor writes a
small form: the level, the message, each short field and the innermost 64 frames. **A request at its
memory limit still gets its report**, because the small form is written with no question. It costs at
most a few hundred kilobytes past the limit, once per report. Declined: a whole report or none, which
loses the error exactly where the limit was met.

**It also restores the terminal**, before it writes and before it gives up. A CLI program holding
raw mode, a hidden cursor or a live region has put the operator's shell into a state only this
ladder can leave; a `finally` is not enough, because an internal panic bypasses user code by
design. A ladder that protects the process and leaves the shell unusable has failed at what it is
for.
