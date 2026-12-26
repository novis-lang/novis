An endpoint an operator wrote into root-owned configuration is authorized **by that writing**, so the
grant over it names the *store* and not a host. `Core\Cache::shared()` asks `cache.shared` at
`Scope::Unscoped`; so does `Core\RateLimit::consume`, which reaches the same store through the same
door and differs only in the sentence it appends to a refusal. Neither asks `net.connect`, and neither
consults `rule:security/net-address-policy`'s denied-range table.

That is `mail.send`'s shape and `db.connect`'s reasoning (`rule:core-classes/db-capabilities`): the
endpoint was written by the authority that grants the capability, so it is pre-approved and there is
nothing for an attacker to influence. A third key of the same kind gets the same treatment rather than
a fourth rule; the cost of the old question was that a loopback Redis needed `net.internal` to except
the very range every ordinary deployment puts its store in.

**Unscoped, because there is nothing to scope on.** A deployment has one shared store; `db.connect` is
scoped by name because there are many `[db.<name>]` blocks. The grant means "this program may reach
the coherent tier", and *where* that tier is stays the operator's answer — so moving it between a
container, a loopback daemon and a socket changes one block and no app's grant list.

A `[cache.shared] url` set with no `cache.shared` grant is reported at boot as a `Warn` naming both
keys (`W1008`), not discovered on a request. It is an advisory rather than a refusal: one `nvs.toml`
may serve an application that reaches the tier and one that does not. That is also why the census is
over the whole tree rather than the global block alone — a grant written under any `[[app]]` block's
own `[app.capabilities]` answers it, because the store an operator configured is one an application
may reach.

The grant is asked at the door and after the directive is read — a deployment that configured no
store hears that first, because there is no tier for a grant to be about yet.

**Each member of the store asks again.** A `Core\Cache\Store` crosses into a child isolate as a copy, and
`spawn script`, a job and an upgrade can each start one with fewer grants. The object is a name for the
tier and never the grant itself, so a child without `cache.shared` gets a `RuntimeError` from each member of
a shared store it was passed (`rule:security/no-runtime-grant`). It costs one branch beside a round trip.
`crates/nvs-cli/tests/handle_grants.rs` runs it.

The address table governs strictly less because of this rule, and that is bounded: its reach shrinks
only over endpoints an operator wrote. Every program-supplied endpoint — `Core\Http\Client`,
`Core\Net`, `Core\Db::open`'s settings — is governed exactly as before.

**Declined:**
- **`net.connect` kept, with `[cache.shared]` carved out of the address table.** It ends the loopback
  double grant, but the application still names a host only the deployment knows, and a socket path
  still has nothing to put in `connect`. Both problems have one cause, a grant that asks about an
  address, and one fix.
