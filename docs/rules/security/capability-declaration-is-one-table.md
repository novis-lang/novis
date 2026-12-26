What each `Core` member needs is declared once, in one file, as two lists that together cover every
class. The capability table has a class, a member, and an optional capability, with one row for
each capability a member can ask. A file grant that only a `directory` block of
`[imap]` or `[file_transfer]` asks has no row: the operator's block names the folder, and a row would ask
the file grants of every namespace that opens a server. The second list names each class none of whose
members reaches a door, with one reason per class. A third table names each language construct that reaches a door,
such as `spawn script`, and the capability it needs. A fourth table names each option that makes a call
need one more capability, such as `tlsVerify`, with the one value that needs none. Its key is the option's
name, because such an option means the same at every member that has it. A written value that is not a
literal needs the capability, since the checker cannot know what it is. **None of them is read at run time.** The
checker reads them while compiling, to hold each call to its namespace's grants
(`rule:security/authority-is-the-enclosing-namespace`), the completeness tests read them, and the
metadata command renders each as a roster of its own, which is how any renderer that wants a
member's capability beside its card gets one (`rule:tooling/one-json-several-renderers`; the join is
on `(class, member)` at render time). The operator's grant is enforced at the doors
(`rule:security/capability-check-at-the-door`), which do not consult them, so no edit to a list
widens what the operator granted. A row that understated its door would widen what a namespace
compiles, which is why `rule:testing/capability-completeness-test` holds every door to its rows and
every class on the second list to no door.

**What a member does to its own request is no capability.** A package may read the request, its
session and its settings, and may replace a handler of `Core\Fatal`, which dies with the request. A
capability names what is outside the request: a file, a host, a process, a store. `Core\Queue::stats`
gives numbers of a queue and no job, and the standard input is what the operator connected.

A field on each member row was the obvious shape and is rejected for two reasons, in this order.
**"What can this runtime do to my machine" should be one screen of one file**; spread across dozens of
class definitions in dozens of modules it is dozens of greps and a judgement about whether you found them
all, which is precisely the question a security review is trying not to have to make. And a field that
is empty on the overwhelming majority of rows documents nothing while being maintained everywhere.

The second list is one row per class and not a row with no capability for each member of every
class. Thousands of equal rows would hide the few that matter, and a class with one reason states
it once.

Each row with a capability has a call in `crates/nvs-cli/tests/ungranted_members.rs`, made by an
isolate that has every other capability. A row with no call fails, so a new member is run without its
grant from the day it has a row.

The locality it gives up is bought back mechanically: a test fails on an entry naming a class or
member that does not exist, another fails on a class on neither list, and another on a member of a
capability-bearing class that owes an entry and has none.

**Declined:**
- **A row with no capability for every member of every class.** It hides the rows that name one.
- **An exception list in the test.** `rule:testing/capability-completeness-test` forbids it.
- **A compile-time assertion over both lists.** It needs string compares in a `const fn`, for no gain
  over a test the gate runs.
