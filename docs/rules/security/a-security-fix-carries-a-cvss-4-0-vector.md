Every security fix carries a CVSS 4.0 base vector, whether a reporter sent the flaw or a session, a
review or a test found it. "Security fix" means what `SECURITY.md` § *What counts as a vulnerability*
lists, and nothing else is scored. The session that confirms the flaw writes the
vector. While the fix is unreleased, the vector is in the private advisory draft and the summary to the
user, and never in the tree. Once the fix lands, it is the `cvss` field of the fix's `changes.json`
entry, the one with `security: true`. `bun nv site --check changes` fails a security entry that has
no vector, one that does not parse, and one that names a metric past the base. The release notes list
the security fixes by score, highest first, each with its score and vector. The feature's changelog row
on the website shows the same score, and the published GitHub advisory states the same vector.

`bun nv cvss <vector>` prints the score, and `bun nv cvss --list` prints every fix the next release
lists. `tools/nv/lib/cvss.ts` is FIRST's reference calculator ported line for line, and
`tools/nv/test/cvss.test.ts` holds it to FIRST's published examples. A vector is never scored by hand
or from memory.

**What is scored.** Only the base metrics (CVSS-B). Threat and environmental metrics describe a
deployment, and only the deployer knows it. The flaw is scored for the **reasonable worst case of a
program that uses the feature as documented**, as FIRST's user guide says for a library. Adversarial
Novis source running in-process is not that case (SECURITY.md § *What does not count*).

**Novis's answers to the questions every vector asks**, so two sessions score the same flaw the same:

| Metric | Novis's answer |
|---|---|
| Vulnerable system | The Novis process and the data it reaches with the program's own grants: its requests, its database, its files. Another request in the same process is the vulnerable system, not a subsequent one |
| Subsequent system | A system someone else runs: the visitor's browser, a host an outbound request reaches, a client, a developer's machine |
| `AV` | `N` for a client of a served program and for a package or extension a project installs; `L` for a file or command on the machine itself; `P` never |
| `AC` | `L`, unless the attack must defeat a measure such as address randomisation or guess a secret. A race or a timing window is `AT`, not `AC` |
| `AT` | `P` when the flaw needs more than the feature's default use: a program pattern (a sink called with request data, a streamed response, an upload route), a non-default setting, a reload in progress, or a warm compile cache. `N` when every program that uses the feature is exposed |
| `PR` | `N` for an anonymous client and for a package author; `L` when the attacker must be a signed-in user of the program; `H` when only the operator could reach it |
| `UI` | `N` for a client; `P` when a visitor only has to load a page; `A` when a developer must install a package or run a command on the attacker's input |
| `VC`, `VI`, `VA` | `H` for another request's data or state, anything the program can reach, or a process that stops serving every request. `L` for a bounded leak, or a server that is slower but answers every request. `N` for no effect |
| `SC`, `SI`, `SA` | The same, for a subsequent system. A missed HTML launderer is `SC:L/SI:L` with `UI:P`, as in FIRST's own cross-site scripting example |

Three cases come up often enough to state:

- **Memory unsafety reachable from request data** is `VC:H/VI:H/VA:H`, unless the flaw is shown to
  be a crash and nothing more, which is `VA:H` alone.
- **A secret reaching output** is `VC:H` when it gives access (a key, a password, a session id) and
  `VC:L` otherwise.
- **A limit that does not hold** is `VA:H` when the resource it guards is the whole process's, such as
  its memory, and not a vulnerability at all when only the attacker's own request dies.

**Declined:**
- **Scoring every issue.** A bug with no attacker has no vector. Every metric would be `N`, and a list
  of zeros hides the scores that mean something.
- **Ordering the work by score.** The priority ordering already puts every security fix first. A score
  that let a 4.0 wait behind a feature would trade the first priority for a lower one.
- **Threat and environmental metrics in the vector.** They describe a deployment, and a vector that
  sets them prints a number no other project's score can be compared with.
- **A CVSS 3.1 score beside it.** Two numbers for one flaw let a reader pick the lower one. GitHub and
  OSV read a 4.0 vector.
- **A CVSS package as a dependency.** The calculator is one table and one function. A ported copy,
  checked against FIRST's table by a test, adds no supply-chain surface to the tools.
