Every pattern compiles to the **linear tier** if the linear engine can express it, and to the
**backtracking tier** otherwise. The choice is made by the engine, never by the developer and never
by a modifier: there is no way to ask for backtracking, only to write a pattern that requires it.
Lookaround, a backreference and a possessive quantifier require it. The linear engine accepts `a*+`
but reads it as `(?:a*)+`, which gives back what it took, so `a*+a` would match `aa` there and not in
PCRE. Such a pattern therefore goes to the backtracking tier, and it pays the step budget and slower
search for that. A pattern with a `+` in it is parsed once more when it is compiled, to find one.

The backtracking tier runs under a bounded step count. Exhausting it throws an ordinary catchable
`Throwable` naming the pattern and the budget. It never returns "no match", never returns a falsy
value, and never truncates the search — a search that stopped early and a search that found nothing
are different facts, and one falsy return would conflate them. Per
`rule:errors/escalation-ladder` this is an ordinary throw rather than a resource-limit fatal, so the
request may catch it and answer 400. The linear tier has no step budget, because it takes no step back.

**The step budget bounds backtracks, and `[limits] cpu_time` bounds the work.** A step is one
backtrack, and between two backtracks the engine may scan far: a lookahead tried at every position of
a long subject spends one step per position and reads the rest of the subject at each. So the
backtracking engine also counts its work, one unit per instruction and one per 64 bytes of the span a
sub-search is given, and polls the request's deadline every 4,096 units
(`rule:http-server/time-is-bounded-inside-a-helper`). A passed deadline is the CPU or wall-time
fatal, never this throw, and a search that spent its steps after its deadline passed is the fatal too.
The engine is the vendored `fancy-regex` with that patch and two in its parser: `(?x)` skips the same
white space on both tiers, and a condition on a group that does not exist, as `(?(7))`, is a malformed
pattern. On this tier a lookahead is atomic and
a lookbehind is not: `(?<=x|(x))\1` matches `xx`, because the search goes back into the lookbehind and
takes `(x)` once `\1` fails after `x`. That is the engine's own behaviour, kept so the patches stay
few. The poll costs one add and one compare per
instruction, one relaxed load per poll, and one reference count per call, and no
memory.

**The linear tier polls the deadline inside a search too.** It never goes back, and one search still
costs up to the pattern's compiled size times the subject's length: `\w{100,200}@` is thousands of
states, and a megabyte of text takes seconds. The engine is the vendored `regex-automata` with two patches.
Its lazy automaton polls before each state it builds, and its simulation of the automaton, the engine
behind it, polls every 4,096 steps. A byte that a cached state reads costs nothing more, so a common
pattern runs as fast as upstream's. A stopped search looks like "no match", so each member reads the
deadline once more after its last search, on both tiers, and a stop is the fatal and never an answer. The
members that search many times also poll between two matches. What it costs is a copy of a large crate
that each new release of it must be patched into.

**A core keeps at most 64 MiB of compiled patterns, and at most 256 of them.** `Core\Regex::quote` lets a
client's text into a pattern, so a client chooses how many programs there are and how large each one is.
A program also keeps the tables that its searches filled, which the second patch of `regex-automata`
counts where they grow. The least recently used patterns leave first. It costs nothing on a search over
cached states, and a program with more hot patterns than fit compiles some of them again.

A backtracking engine run against a crafted subject is exponential: `(a+)+$` can pin a core for
minutes. Under thread-per-core that is not one slow request but a lost core, and availability is
part of request isolation. A step limit whose exhaustion reads as "no match" turns that hang into a
wrong answer, which for an authorization or validation pattern is worse than the hang. The linear
engine removes the class outright at the call sites it covers, which are most of them, and it is
typically the faster engine there too.

What this costs is that a pattern's performance class is a property of the pattern rather than
something a caller can override. That is the trade taken deliberately: an engine choice a developer
cannot see is the failure mode the whole design exists to avoid.

The budget's default is `[limits] max_regex_steps`, an ordinary `Runtime` directive
(`rule:config/set-changes-only-listed-keys`): a request may widen or narrow it for itself, a
`[limits.hard]` entry is how a host bounds that, and a deployment that has written nothing gets the
constant `crates/nvs-stdlib/src/regex.rs` states. `false` does not spell an unbounded tier — it
reads as that same constant, because a pattern allowed to backtrack forever is the hang this rule
exists to stop.

**Declined:**
- **One backtracking engine for every pattern.** Perfect compatibility and no tiers to explain, but
  it keeps the exponential hang as a live risk in a runtime where one request holds a core.
- **The linear engine only, with lookaround and backreferences refused.** The strongest guarantee,
  but those constructs are common in real validation patterns, and refusing them pushes developers
  to hand-rolled parsing that is more likely to be wrong than the pattern was.
- **A time limit instead of a step limit.** Easier to configure, but it makes the outcome depend on
  machine speed and load, so the same program is deterministic on one host and not on another.
- **A limit on the size of a linear pattern or of its subject.** It needs no patch, but the cost is their
  product, so any limit that bounds it refuses correct programs.
- **A bound on the length of the cached pattern texts.** A program takes up to 2,500 bytes for each byte of
  its text, so a safe bound on the text would refuse to keep a long pattern written by hand.
- **A linear search on another thread.** The core stays free, but the search still runs past the CPU
  limit, and each call pays for the move.
- **A per-pattern modifier that opts into backtracking.** The engine already knows the tier, the
  developer would have to keep the annotation in step with the pattern, and a wrong annotation is
  worse than none.
