Every security fix carries a CVSS 4.0 base vector, whether a reporter sent the flaw or a session, a
review or a test found it. "Security fix" means what `SECURITY.md` § *What counts as a vulnerability*
lists **and an attacker can cause**, and nothing else is scored. The session that confirms the flaw writes
the vector. While the fix is unreleased, the vector is in the private advisory draft and the summary to the
user, and never in the tree. Once the fix lands, it is the `cvss` field of the fix's `changes.json`
entry, the one with `security: true`, beside `attack`, the sentence the next section asks for.
`bun nv site --check changes` fails a security entry that has no `attack` or no vector, one whose vector
does not parse, and one that names a metric past the base. The release notes list
the security fixes by score, highest first, each with its score and vector. The feature's changelog row
on the website shows the same score, and the published GitHub advisory states the same vector.

`bun nv cvss <vector>` prints the score, and `bun nv cvss --list` prints every fix the next release
lists. `tools/nv/lib/cvss.ts` is FIRST's reference calculator ported line for line, and
`tools/nv/test/cvss.test.ts` holds it to FIRST's published examples. A vector is never scored by hand
or from memory.

**The first question is what the attacker sends or does.** The answer is one sentence, and it is written
before any metric. An attacker is somebody other than the program's author and its operator, and what they
control is:

- a request: its content, its size, its timing, closing the connection, and sending it again and again
- anything else an outsider writes: a mail, an uploaded file, the reply of another server
- a package or an extension, another account on the machine, or another website in the visitor's browser

With no such sentence the fix is an ordinary bug fix with no score, also where the fault is a memory error.
**A fault that happens on every run of the code, whatever is sent, is one**: a `finally` block that replaces
the property its method reads harms the same with every request, and its author sees it.

| Score | What the sentence says |
|---|---|
| 9.0 and above | What the attacker sends becomes a memory address, or runs as code or a query, so the attacker chooses what is read and changed |
| 8.0 to 8.9 | A request, or the reply of a server, stops or blocks the server for everyone, forges what the program reads, or gives a visitor another visitor's data that nobody chose |
| 7.0 to 7.9 | A real attacker who needs more than a request: a package, another account, another website |
| Below 7.0 | A small or bounded effect |

The table checks a vector and never replaces it. A score in another row than its sentence has a metric that
is wrong.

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

Four cases come up often enough to state:

- **Memory unsafety a request can cause** is `VA:H` alone, a crash. It is `VC:H/VI:H/VA:H` only where the
  sentence says how what the attacker sends becomes an address. "Reads freed memory", "frees it twice" and
  "a later request uses it" do not say it.
- **A reply that reaches the wrong request**, because its connection was used again after a cancel, is
  `VC:H/VI:L`. The attacker chooses neither whose reply it is nor what it says. NVD's 3.1 vector for the
  same flaw in another client library, CVE-2023-28859, is high for confidentiality and has no integrity
  impact.
- **A lost mark** is a safety check that was missing, and the program still had to use the value unsafely. A
  `tainted` text that became plain is `VI:L`, or `SC:L/SI:L` with `UI:P` where the sink is a page. A
  `secret` that the program's own code could print is `VC:L`. Where code written as the docs show it was
  open, the metric of what that code reaches is `H`, and no other one.
- **A limit that does not hold** is `VA:H` when one request can use memory or time with no known bound,
  or can end the process. It is `VA:L` when the excess of the largest request is measured and a server has
  room for it, such as 100 MB or a few seconds of one core. It is not a vulnerability at all when only the
  attacker's own request dies.

**Declined:**
- **Scoring every memory error as if it gave full control.** It is the safe reading of "reasonable worst
  case", and it puts a bug that no visitor can cause beside one that leaks another visitor's session. A
  reader who sees many of the first kind stops believing the second.
- **Lowering a score because few programs have the pattern.** CVSS has no metric for how common a pattern
  is, `AT:P` already says that one is needed, and anyone can compute the vector again. The entry's text
  names the pattern, so a reader sees whether their program has it.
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
