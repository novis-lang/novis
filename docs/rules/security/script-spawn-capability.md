Spawning an isolate asks `script.spawn`, a grant naming the roots that code may be executed *from*.
Being able to read a file is not permission to run it, so `fs.read` does not imply `script.spawn`:
the two answer different questions, and a template directory that is readable by design should not
become an execution root by accident.

**With the key not written, a script in the app folder spawns**, on a CLI run and in server work,
from a `spawn script` door and from a `[[schedule]]` entry alike. `require` already runs that code,
so spawning it grants nothing new. The default leaves out every path with a component below the app
folder that starts with `.` and every file named `nvs.toml`, as the default read does
(`rule:security/capability-question-is-grant-and-scope`). It also leaves out every directory
`Core\IO::createTemporaryDirectory` made for this run, so a run never spawns a script it wrote, even where the
temporary root is inside the app folder. The method form (`Class::method`) names code already in the
running unit, so it spawns too. A script outside the app folder needs a written `spawn` root, and a
written list replaces the default whole.

**A written `fs.write` grant over the app folder lets a program spawn what it wrote there.** The
operator gave it the folder its code is in, and a `require` runs such a file on the next start too. The
child gets no grant its parent does not have.

The entry path is canonicalised and then prefix-checked against the granted roots
(`rule:security/path-scope-canonicalise-then-prefix`), which closes traversal by construction rather
than by validation. A dynamic path is allowed — a queue worker needs one — but it can only ever land
inside the app folder or a root an operator wrote down.

`script.spawn` is also asked of the namespace the spawn is written in
(`rule:security/authority-is-the-enclosing-namespace`). `spawn script`, in both forms,
`Core\Queue::push`, `Core\Socket::upgrade` and `Core\Sse::upgrade` each name code that will run as
an isolate, so each compiles in a package only where its `[grants]` line lists `script.spawn`. The
construct's row is `CONSTRUCT_CAPABILITIES`, beside the members' table
(`rule:security/capability-declaration-is-one-table`). No second capability guards an enqueue or an
upgrade: two grants over one effect would let a deployment close one and leave the other open.

The child's grants are the parent's effective grants, optionally narrowed at the spawn site. Nothing
widens: a parent that has dropped `net.connect` cannot regain it by spawning
(`rule:security/no-runtime-grant`).

A script inside a granted root may `require` a file outside it. The path of a `require` is part of the
code (`rule:statements/require-is-the-only-inclusion-construct`), so whoever may write it already
decides what runs, and the grant names the scripts a program may start and not the files they are made of.

Declined:

- **A spawn default that covers the run's own temporary directories.** Server work writes there by
  default, so a request could write a script and then run it.
