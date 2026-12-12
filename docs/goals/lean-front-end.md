---
looper: 1
title: A cold nvs code call and a whole-program check cost a tenth of the memory and CPU they cost now
summary: "Reached when a cold nvs code call parses and resolves each file once, its peak heap and a whole-program nvs check's stay within their measured bounds and never rise, both make at most 4 allocations per token, nvs code keeps its index where the data folder cannot be written, outline reads one file, and every figure is held by a count-based test."
context: [crates/nvs-cli/tests/start_cost.rs, docs/rules/programs/memory-priority.md, docs/rules/programs/less-work-is-taken.md]
stages:
  - id: 1
    title: "the debug build counts the process's peak heap and allocations, and two tests pin a cold nvs code call and a whole-program check at today's figures"
    status: done
    context: [crates/nvs-runtime/src/budget.rs, crates/nvs-diagnostics/src/work.rs, crates/nvs-cli/src/main.rs, tools/nv/cmd/start-cost.ts]
  - id: 2
    title: "nvs code keeps its index where the data folder cannot be written, and outline reads one parse of one file"
    status: done
    context: [crates/nvs-cli/src/code.rs, crates/nvs-lsp/src/server.rs, crates/nvs-config/src/data.rs, crates/nvs-cli/tests/code.rs, docs/rules/tooling/nvs-code-answers-about-the-project.md]
  - id: 3
    title: "a QName is one shared string: a clone allocates nothing and printing one builds no string"
    status: done
    context: [crates/nvs-hir/src/qname.rs]
  - id: 4
    title: "the name resolver's hot paths make no name they then throw away"
    status: done
    context: [crates/nvs-hir/src/hierarchy.rs, crates/nvs-hir/src/requires.rs, crates/nvs-hir/src/resolve.rs, crates/nvs-hir/src/aliases.rs, crates/nvs-types/src/deprecated.rs]
  - id: 5
    title: "the autoload survey's parses are the analysis's parses, so a cold index parses each file once"
    status: done
    context: [crates/nvs-hir/src/lenders.rs, crates/nvs-lsp/src/parse_cache.rs, crates/nvs-lsp/src/document.rs]
  - id: 6
    title: "a part reads its plan's resolved graph, so the index's peak does not grow with its workers"
    status: done
    context: [crates/nvs-lsp/src/workers.rs, crates/nvs-lsp/src/session.rs, crates/nvs-lsp/src/graph.rs, crates/nvs-lsp/src/index.rs, docs/rules/ide/the-index-is-incremental-and-persistent.md]
  - id: 7
    title: "each file's names are resolved once per cold index, not once per entry that reaches it"
    status: done
    context: [crates/nvs-lsp/src/index.rs, crates/nvs-lsp/src/document.rs, crates/nvs-hir/src/requires.rs]
  - id: 8
    title: "a whole-program check holds one file's IR at a time for its warnings"
    status: done
    context: [crates/nvs-cli/src/main.rs, crates/nvs-cli/src/cache/per_file/warnings.rs, crates/nvs-ir/src/ownership.rs]
  - id: 9
    title: "an expression, a statement and a token cost a bounded number of bytes, and the final bounds hold"
    status: done
    context: [crates/nvs-types/src/expr_table.rs, crates/nvs-syntax/src/ast.rs]
  - id: 10
    title: "the changed commands have their feature proofs, and the website says what changed"
    status: done
  - id: 11
    title: "the goal is verified once, and every failure is fixed"
    status: done
    gate: true
checks:
  - id: counted-baseline
    stage: 1
    name: "a cold nvs code call and a whole-program check on the large program stay within their counted parses, loads, allocations and peak heap"
    run: [cargo, test, --test, start_cost]
    tests: [a_cold_code_call_on_a_large_program_stays_within_its_counted_work, a_whole_program_check_on_a_large_program_stays_within_its_counted_work]
    timeout: 1800
  - id: index-kept
    stage: 2
    name: "nvs code keeps its index where the data folder cannot be written, warns once, and outline builds no index"
    run: [cargo, test, --test, code]
    tests: [nvs_code_keeps_its_index_where_the_data_folder_cannot_be_written, outline_reads_one_file_and_builds_no_index, a_warm_code_call_analyses_no_file_with_errors]
    timeout: 1800
  - id: index-saved
    stage: 2
    name: "an index file with a path that is not UTF-8 is saved, and a failed save names its reason"
    run: [cargo, test, --lib]
    tests: [an_index_with_a_path_that_is_not_utf8_is_saved]
    timeout: 1800
  - id: qname-shared
    stage: 3
    name: "a QName clone and a QName printed to a formatter allocate nothing"
    run: [cargo, test, --lib]
    tests: [a_qname_clone_allocates_nothing, a_qname_writes_itself_without_allocating]
    timeout: 1800
  - id: resolver-allocations
    stage: 4
    name: "resolving a reference to an imported or namespaced name allocates at most its result"
    run: [cargo, test, --lib]
    tests: [resolve_ref_allocates_at_most_its_result]
    timeout: 1800
  - id: one-parse
    stage: 5
    name: "a cold index parses each file under the root once"
    run: [cargo, test, --test, start_cost]
    tests: [a_cold_index_parses_each_file_once]
    timeout: 1800
  - id: flat-in-workers
    stage: 9
    name: "a cold index's peak heap at every core stays within 1.25 times its peak at one worker"
    run: [cargo, test, --test, start_cost]
    tests: [a_cold_index_peak_does_not_grow_with_its_workers]
    timeout: 1800
  - id: one-resolution
    stage: 7
    name: "a cold index loads each file into a resolution once"
    run: [cargo, test, --test, start_cost]
    tests: [a_cold_index_loads_each_file_once]
    timeout: 1800
  - id: check-ir
    stage: 8
    name: "a whole-program check's warnings are the ones lowering the whole program gives, and its peak holds one file's IR"
    run: [cargo, test, --test, start_cost]
    tests: [a_whole_program_check_warns_as_the_whole_program_lowering_does, a_whole_program_check_holds_one_files_ir_at_a_time]
    timeout: 1800
  - id: final-bounds
    stage: 9
    name: "a cold nvs code call and a whole-program check make at most 4 allocations per token, and each peak stays within its measured bound"
    run: [cargo, test, --test, start_cost]
    tests: [a_cold_code_call_on_a_large_program_stays_within_its_counted_work, a_whole_program_check_on_a_large_program_stays_within_its_counted_work, a_cold_index_peak_does_not_grow_with_its_workers]
    timeout: 1800
  - id: proofs
    stage: 10
    name: "every feature the goal's work reached has its feature proofs"
    run: [bun, nv, proofs, --gate, --goal, lean-front-end]
    timeout: 1800
  - id: close
    stage: 11
    name: "the goal-end check is green: ci --check's checks of the tree's files, the owners and the goal's proofs"
    run: [bun, nv, close, --goal, lean-front-end]
    timeout: 900
---

# A cold nvs code call and a whole-program check cost a tenth of the memory and CPU they cost now

## Why

Measured on 2026-12-11 with `target/release/nvs` at `ed9e6242b`, on 18 renamed copies of
`apps/registry/src`: 1,445 files and 10.7 MB of source, a medium project.

| Command | Wall | CPU | Peak memory |
|---|---|---|---|
| cold `nvs code outline`, 16 threads | 3.6 s | 13.5 s | 2.4 GB |
| warm `nvs code outline` | 1.1 s | 0.8 s | 140 MB |
| cold `nvs check public/index.nvs`, the whole program | 4.7 s | 3.1 s | 1.15 GB |

The same cold call on Linux, limited to a set number of cores: 1 core 1.0 GB and 3.8 s CPU, 4 cores
1.25 GB, 8 cores 1.7 GB, 16 cores 2.65 GB and 11.6 s CPU. Wall time does not improve past 4 cores. At
32 cores that is about 4.4 GB, and four parallel calls on such a machine fill 16 GB. Even the cheapest
full analysis, one whole-program check, holds about 100 bytes of memory per byte of source.

DHAT over the debug Linux build on 2 copies (165 files) says where it goes:

- **Names.** A `QName` is a `Vec<String>` (`crates/nvs-hir/src/qname.rs:34`). A clone allocates every
  segment again, and `Display` joins a new `String` (`qname.rs:217`). `QName::parse`'s `split`,
  `to_string`, `clone`, `join` and `member` are 61% of a check's 4.9 million allocations and 79% of a
  cold index's 19.8 million. The top callers: `QName::parse` from `requires::is_program_scan`,
  `hierarchy::resolve_ref` and `deprecated::in_namespace`; `resolve_ref`'s `join` and `clone`; a clone
  of an `FxHashMap<String, QName>` imports table; `resolve::owned_enum`'s `member`. On the full tree a
  check makes 30.5 million allocations, 213 per expression.
- **Two parses.** The autoload survey parses into its own cache (`crates/nvs-hir/src/lenders.rs:82`),
  which never reaches the index's `ParseCache` (`crates/nvs-lsp/src/parse_cache.rs:534`). A cold index
  counts `parsed=2890` for 1,445 files.
- **A session per worker.** Each worker keeps one `Session` for its life (`crates/nvs-lsp/src/workers.rs:615`),
  adopting every parse and output its jobs touch. So each worker ends up with its own copy of a large
  part of the tree, and the peak grows by about 120 MB per worker.
- **A graph per entry.** Each entry's analysis resolves the whole graph it reaches
  (`crates/nvs-lsp/src/document.rs:1809`): `loaded=25385` for 1,445 files, about 17.5 per file. A
  whole-program check loads each file once. The cost grows with how far one file's references
  reach, not with the file count. The registry copies are islands of 80 files. A tree of 16 copies
  in which every class names its counterpart in the next copy, plus several modules and many programs
  that autoload the shared folder beside their own (1,780 files), loads 382,291 files, 215 per file. A
  cold call there takes 22 s and 104 s of CPU on `main`, and 20 s on 0.0.7. A project with a large,
  tightly coupled shared folder takes minutes.
- **A file with errors defeats the saved index.** On that tree with 1,661 files in error, a warm call
  analysed them again: 8.5 s and 4.25 GB, against 1.3 s and 177 MB with none in error.
- **A failed save says nothing.** `indexed` drops the save's error (`crates/nvs-lsp/src/server.rs:4123`),
  and `encode` refuses the whole file for one path that is not UTF-8
  (`crates/nvs-lsp/src/disk_index.rs:258`). `nvs code` does not prepare the data folder
  (`crates/nvs-cli/src/main.rs:483`), so nothing ever reports why no index file was written.
- **The check's IR.** `nvs check` lowers the whole program for its copy and form warnings
  (`crates/nvs-cli/src/main.rs:1774`). The IR's instruction lists are its largest live item, 29 MB of a
  105 MB peak on 165 files. The expression table (25 MB) and the syntax tree (about 20 MB, 17 times the
  source) are next.
- **No index at all.** The index file lives in the data folder beside the binary
  (`crates/nvs-config/src/data.rs:730`). Where that folder cannot be written, as in a root-owned
  install or a read-only mount, nothing is saved and nothing is said, so every `nvs code` call is
  cold. Reproduced with 0.0.7 installed under `/opt`: 3.4 s, then 2.9 s, both 2.6 GB.

Priority ordering: this is the **latency** of every tool call and the **memory** a developer's machine
needs, and nothing here touches the request path or request isolation.

## Standing decisions

**The proof is a count.** Every bound is a count from a debug build, never a clock
(`rule:programs/less-work-is-taken`). Stage 1 adds two counters to the debug `work:` line that
`NOVIS_COUNT_WORK` prints (`crates/nvs-diagnostics/src/work.rs:122`): `allocations=`, every allocation
of every thread, and `peak_heap=`, the process's highest live heap in bytes. Both live in the
`Accounting` allocator (`crates/nvs-runtime/src/budget.rs:1455` has the per-thread peak beside them),
behind `cfg(debug_assertions)`, so a release build pays nothing. **Cost**, in a debug build alone: one
relaxed atomic add per allocation and per free, one more per allocation for the count, and a relaxed
load of the peak, written only when it rises. `peak_heap` varies a little with thread timing, so every bound
on it has 10% room. Allocation and parse counts are exact.

**The bounds are ratios of the fixture's own size**, so a change to the fixture does not move them: peak
heap per source byte, allocations per token (the `compile:` line's `tokens=`), parses per file and loads
per file. The fixture is `large_program` (`crates/nvs-cli/tests/start_cost.rs:128`), the one the
start-cost guards already use. Its copies are islands, which hide the cost of reach, so stage 1
gives it the coupling of the measured tree: every class of copy `k` names its counterpart in copy
`k + 1` in one method's return type, and the last names the first. Without that, the loads-per-file
bound passes on a fixture where nothing reaches far. The final bounds (stage 9):

| Figure | Cold `nvs code refs` | Whole-program `nvs check` |
|---|---|---|
| peak heap per source byte | the measured bound (59.5 at one worker, 74.3 at every core), never raised | the measured bound (62.2), never raised |
| allocations per token | ≤ 4 | ≤ 4 |
| parses per file | 1 | 1 |
| loads per file | ≤ 1.1 | 1 |

Stage 1 writes the two tests at today's figures plus 10%. Each later stage lowers the bounds its work
moved, in the same slice, to the new figure plus 10%. A bound is never raised. If stage 9's bounds are
not met when its items are done, the session profiles again with the recipe below, fixes the largest
site it names, and repeats. It does not loosen a bound.

**The goal ends on the allocation, parse and load bounds, not on a peak of 14 or 24** (the user's
answer to decision d35). The peak bounds were 24 bytes per source byte for a cold `code refs` and 14
for the check. Stage 9's site work cannot reach them. The check peaked at 56.19, and its syntax trees
are about 15% of that peak, so freeing each tree once its file is done still leaves about 48. The
rest is the program's signatures, its expression table, the effect summaries and the record surfaces,
which the lowering reads across files. A one-line program's check peaks at 1.04 MB, so the fixed
cost is about a tenth of the large program's. Reaching 14 needs a streaming front end: each file
parsed again per lowering pass, per-file expression tables and compacted signatures. That spends
CPU, about 40k more allocations, which breaks the bound of 4 per token, and simplicity to buy memory,
which ranks last. So the peak bounds stay at their measured figures (`CODE_ONE_WORKER` 59.5,
`CODE_EVERY_CORE` 74.3, `CHECK` 62.2), each lowered when a slice moves it and never raised. A
later goal owns any further peak cut, with its own design. **Cost:** none; the peaks stay where
they are measured.

**The profile recipe.** In `novis-test`, on a tree under `/var/tmp`, run the debug build under
`valgrind --tool=dhat --num-callers=60`. The debug build allocates through the platform heap, so DHAT
sees every block. Rank the sites by the first frame whose name holds `nvs_`, by blocks, by bytes, and
by bytes live at the global peak. Stage 1 turns this into `bun nv start-cost --profile <command>`, which
prints those three tables, so no session writes the script again.

**The worker count for a test** comes from `NOVIS_INDEX_WORKERS`, read only in a debug build
(`crates/nvs-lsp/src/workers.rs:272`). A release build always sizes the pool to the machine. No setting
is added for users: the root fix is a peak that does not grow with the workers, never a cap on them.

**A `QName` is one shared string.** It holds the whole name, `App\Shop\Cart`, in one `Arc<str>`, and
nothing else. A clone is one reference-count increment. `Display` writes the string as it is. A
segment is a slice found by searching for `\`, which a name of a few segments makes cheaper than any
stored offset. `segments()` changes from `&[String]` to an iterator of `&str`, and every caller is
adapted. The type stays `Eq + Hash` on its text. `join(&[String], …)` and `from_segments` stay, so
a caller that keeps a namespace as a list of strings is unchanged; stage 4 decides whether a
namespace becomes text too. Names still sort segment by segment (`QName::cmp_segments`), so
`A\B` sorts before `AB` as it did. Interning is
declined: it needs a table that lives as long as the process, and the language server would grow it
with every name it ever saw. **Cost:** none in memory; a segment walk is a scan of a short string.

**The survey parses through the index's cache.** An editor's survey (`Documents::surveyed`,
`crates/nvs-lsp/src/document.rs`) reads through the map the session's `ParseCache` pins
(`Survey::over`), so each file loads at the id the analysis gives it, and parses each file through
that cache (`Lender::walk_through`). The cache keeps the parse with its trivia and index, as the
analysis would. A handover after the walks was declined: the survey's map gives its own ids and
its parses have no trivia, so the cache could not have used them. Only the cache's parses are read:
a survey's walk keeps no class graph in it (`ParsesOnly`). The index then parses only a file the
survey did not reach or one that changed since. **Cost:** none. A file the survey reads and no
analysis reads keeps its parse until the next settle frees it.

**A part reads its plan's resolved graph.** The index's peak grows with its workers because every
part resolves its entry's whole graph again (`analyse_entry`, `crates/nvs-lsp/src/index.rs:3802`).
At 15 workers a cold `code refs` loads each file 41.6 times, against 8.04 at one worker, and peaks
at 4.44 times the one-worker peak, about 7.7 MB more per extra worker on `large_program`. So a
plan sends its resolution back in an `Arc` (`Resolution`, `crates/nvs-lsp/src/document.rs`: the
module, the map, the loaded files and the `autoload` map, each shared). `nvs-hir` and `nvs-types`
hold no `Rc`, so both are `Send + Sync`. The server hands that `Arc` to every part of the graph, and
a part checks its own files' bodies against it and resolves nothing (`index::analyse_part`). A part
of a graph no plan resolved, or whose plan ran at another change counter, resolves it itself. This
landed: at 15 workers the loads fell to 4.52 per file, as at one worker, and the allocations from
135.7 to 86.7 per token, but the peak only from 4.44 to 4.09 times.

*The second cause:* each worker folds the graph's signatures into its own interner
(`nvs_types::partial::fold_signatures`, `crates/nvs-types/src/check.rs:294`, kept by `keep_fold`
at `:539`), so each holds a copy of every signature of the tree. So a plan also sends its session's
interner and the signature parts it folded, and a part's session starts from them. A part
interns its own types in a layer over the plan's interner
(`TypeInterner::layer_over_shared`), as every interner sits on the `Core` base, so it copies
neither the interner nor the graph. A plan flattens its session's interner before it shares
it (`Graph::flatten_interner`), so a shared interner sits on the `Core` base alone and a
worker's plans never chain interners that keep each other alive. A worker's kept check outputs name types in its own
interner, so a worker that adopts a plan's interner drops them, as a rebuild does. This landed
(`crate::graph::SharedSignatures`): the parts and the folded table sit in `Arc`s, and a
`SignatureTable` records a walk's lookups in a thread-local keyed on its address, so one table is
read on many threads. At 15 workers the peak fell from 4.09 to 1.72 times the one-worker peak,
and the allocations from 86.7 to 70.3 per token. The 1.25-times bound moved to stage 9, because
this stage had its two sessions. A DHAT profile of `code refs` on the registry tree after it
ranks, by bytes live at the peak, `ExprInfo` (13.5%), the AST's `Arg`, `Stmt` and `Expr` vectors
(27%), the syntax index (8.5%) and the `MethodSig` tables. The interner's vectors are not among
them, so a layered interner was not the first thing tried. Stage 9's probes later found the
per-part copy was 0.56 MB of each part on the 100-copy tree, and the layer took it.

*Measured and declined:* an empty `Session` per job, the first plan for this stage. At one worker
it lowered the peak from 27.7 MB to 23.9 MB, but raised allocations from 31.4 to 36.45 per token,
because each job collected every signature again. At every core the peak stayed near 5 times.
A bound is never raised, and it missed the cause. A locked cache shared by the workers stays
declined: sharing goes through the server thread, as it does now. **Cost:** one `Arc` of a graph's
resolution per graph in flight, which the parts share, and one interner layer per part with
only the part's own types. A part's type lookup reads one more map, and a worker's plan after
a part copies the plan interner it sat on once.

**Each file is resolved once per cold index.** A cold settle plans the whole tree first and resolves
each file once, sharing its resolved surface with every entry that reaches it, instead of resolving
each entry's graph again (`crates/nvs-lsp/src/index.rs:3892`, `document.rs:1809`). A file whose
resolution depends on the entry that reaches it, through a lent autoload map
(`rule:ide/an-autoloaded-file-borrows-its-programs-map`), is resolved once per lender. That is why the
bound is 1.1 loads per file and not 1. If a shared surface cannot give the same diagnostics as today's
per-entry resolution, the `.lspt` suite says so, and the session keeps per-entry resolution for that
case alone.

*What landed first, and how:* the trace showed the loads were not shared surfaces at all. Every
class file of `large_program` sorts before `app.nvs`, borrows its map, and its turn came first. So
seven class files each resolved their own graph through the same map (100 to 420 files each), and
the survey's walk of `app.nvs` loaded all 421 once more: 1902 loads. A program that lends its map
now takes its turn before the first file it lends to (`SymbolIndex::turn_of`). The turn order
stays fixed by the tree alone, and both the serial loop and the split cursor follow it. The
program's one resolution indexes every class file under its roots, and their own turns skip.
This changes which analysis owns a lent file's record, from the first class file in path order
to the lender. A record then sees the names the lender's entry declares, as `nvs check` of the
program does. Loads fell to 842: the survey's walk and the lender's plan. One part then held
the whole graph, so the one-worker peak rose from 27.5 MB to 36.0 MB, over its bound. A part
now checks at most 128 files (`index::PART_FILES`): 21.8 MB and 794k allocations, both under
the figures before.

*The survey's walk loads the `require` chain alone.* The survey's walk of the lender resolved
its whole program, 421 loads, beside the lender's own analysis. The map is whole once the chain
is read, because a declaration in an autoloaded file joins no map. So `Lender::walk` resolves
only the chain (`nvs_hir::requires::resolve_chain`), and the map's roots own each autoloaded file.
Loads fell to 1.00 per file at one worker and at every core. Keeping the survey's resolution for
the lender's analysis was declined: the survey would need the analysis's roster, lints and
extension classes, and it holds a resolved program per lender. Simplicity and less work both
favour the chain. The trade: a file only an autoloaded file requires, outside every root, is no
longer owned by the lender, and borrows by the directory test alone. The rule records it.
`analyse_lent` reading a shared surface was not built, because the fixture loads each file once
without it (`### Backlog`).

**The check lowers one file at a time.** The warnings read across files in three places, all found
in stage 8's first session. The ownership pass reads every callee's effect summary, solved over the
whole program after the forms pass (`ownership::run`, `crates/nvs-ir/src/ownership.rs:168`). Its
lent body is a copy of the callee's body, built with the union of the slots every caller lends it
(`lend_to_callees`, `:429`). The forms pass reads summaries solved before it, and its `judge`
(`crates/nvs-ir/src/forms.rs:1883`) walks a callback's callees' bodies to learn whether one can
fail. The summary is only known from lowered IR, so it cannot be collected before lowering.

So the check lowers in passes, in a new `nvs_ir` module beside `lower`, and each pass frees a
file's IR before it lowers the next:

1. *The survey.* Each file is lowered, and each function keeps its name, its parameter count, its
   effect parts before the forms pass (`effects::Own`), its own "can fail" bit with its direct
   callees for `judge`, and whether it recorded a form candidate. The synthesized tail, the
   exception constructors and the delegation forwards, is lowered once and kept.
2. The summaries before the forms pass and the transitive "can fail" table are solved. A file
   with a form candidate is lowered again, its forms are judged from those tables, and its
   functions' effect parts after the forms pass are taken. In every other file they equal the
   survey's, because the forms pass rewrites only a function with a candidate.
3. The summaries after the forms pass are solved.
4. Each file is lowered, its forms judged, `run_function` run on each function with those
   summaries, its lend sites found from each callee's parameter count and summary, and its
   rereads and hand cuts found. Its rows are kept and its IR freed.
5. Each file that holds a lent callee is lowered again, and each lent body is built with the
   union of the slots its callers lend.
6. The rows are put in `link`'s order: every file's method rows, then every file's script rows,
   then the tail's, then the lent bodies' by callee position and parameter. `copies::warnings`
   and `forms::warnings` then name each span once, as today.

The warnings are exactly today's. A test lowers the whole program the old way and compares, on
`large_program` and on the `tests/warnings` cases. `nvs run` and `nvs build` keep the
whole-program lowering, because code generation needs every function.

*Measured on `large_program`* (20 copies, 190,597 source bytes, 40,029 tokens), debug: the check
peaks at 33.4 MB with 702k allocations, and at 23.1 MB with 502k without the warnings. The
files' lowering makes 91k allocations and holds 8.4 MB, `link` 17k, the rereads and hand cuts
17k, and the ownership pass 71k and 1.1 MB more. **Cost:** one more lowering of every file, plus
one for each file with a form candidate or a lent callee: about 91k allocations more (17.5 to
about 19.8 per token, under the bound of 20), for a peak about 9.5 MB lower (175 to about 125
bytes per source byte). That spends simplicity and CPU for memory, against the ordering. It is
taken because the goal's bound of 14 bytes per source byte cannot hold while the whole program's
IR, 44 bytes per source byte alone, is live at once. The comparison test keeps the two paths
from drifting.

*Declined:* each file's IR kept encoded between the passes, because decoding allocates nearly
what lowering does and adds a second format to keep in step. Lowering in call-graph order,
callees first, because a pending caller's IR stays live, so the peak is the longest chain of
files. A summary read off the typed tree, because it must match the IR's effects exactly and
nothing would keep it in step.

**A resolved call shares its signature's parameter lists.** `MethodSig`'s `params`,
`param_names`, `inout`, `covariant`, `defaults` and `param_text` are each an `Arc<[T]>`, and
`ResolvedCall` and `nvs-ir`'s `ArgSig` hold the same slices. Six slices were taken over one
`Arc` of a parameter struct, the plan before this: a slice keeps every reader's `.iter()`, index
and `.len()` as they were, so no reader in `nvs-ir`, `nvs-lsp` or `nvs-cli` changed, and both
make no allocation per call. One struct would save five more pointers per call, about 80 bytes,
and would rewrite every reader. Simplicity ranks above memory, so the slices stand. A `Codec` impl
per element type writes a slice as a `Vec` is, so a stored record's bytes did not change.
**Cost:** a 16-byte refcount header per list per signature, and none per call.

**A check reserves no room it cannot count from its own walk.** Reserving the check cache's
outputs from the program's file count, and a class's method map through
`SignatureTable::entry`, saved about 300 allocations and was declined. In the language
server's index a part walks at most 128 files of the program, so the first gave each worker
room it never filled. The second copied every class signature a folded table shares into
each worker. A cold `code refs` at every core peaked at 283.69 bytes per source byte against
160.22 without them. A reservation is taken only where its count is what the walk itself
fills, such as a method body's parameters or a function count.

**A parser list takes exactly its room.** The parser pushes a list's items onto one open list
per element type and moves them into a `Vec` of exactly their number when the list closes
(`take_exact`, `crates/nvs-syntax/src/parser/mod.rs`). A class body takes the open member
list out while it reads, so an anonymous class in a method body starts a list of its own.
A list collected straight into a `Vec`
kept its last doubling's room for as long as the tree lived, and an `if` with one arm kept room
for four. `shrink_to_fit` at each close was declined: the counting allocator counts a `realloc`
as an allocation, so it adds one per list, and the open lists make one per non-empty list,
never more than the doublings did. **Cost:** each item is moved twice, and the open lists live
as long as one file's parse.

*Measured and declined:* trimming the cache's copy of each walked file's table in a partial
check (`check_files`). It freed 1% of the check's peak for one `realloc` per file, which spends
work to buy memory, against the ordering.

**A one-shot check keeps each walked file's record, not its facts.** A run with a store that
writes its records right after the check (`nvs check`, `run`, `build`, `test`; not a server,
which defers them) turns on `Session::keep_records`. `CheckCache::keep_walked`
(`crates/nvs-types/src/partial.rs`) then encodes each walked output into its record as the
walk ends (own file first, else every file of the program, as `records::prepare` chose), keeps
the output without its expression facts, and moves the facts into the program's table, which
took a clone before. The CLI gives `Graph::check_wanting` a `RecordWriter`, and the walk
hands each record to its sink as the file's walk ends (`check_program_partial`'s `sink`): it
hashes the file's reads, encodes the payload and writes it to the store
(`cache::record::write`), so one record is live at a time. The stamps take the reads the sink
hashed. The outputs are freed after (`Session::forget_kept_records`). A server keeps its
records and collects them with `records::prepare` (`Session::take_kept_record`). A later check
that reads such an output decodes its facts once (`CheckCache::current`). The other way out,
the program's table reading the cache's per-file tables, was declined: it rewrites every
reader of `ExprTypeTable`, and the record is work the run did anyway, now done once instead of
after the check. **Cost:** the record's bytes per walked file, from its walk until it is
written, against a second copy of its facts. Measured on `large_program`: 94.5 to 87.19
bytes per source byte, 15.03 to 14.76 allocations per token, 85.92 once each record was
written as it was taken after the check, and 84.04 once each is written as its walk ends. A record that names files in an
order `records::prepare` would not use (a program file with no path) is not written, and the
next run checks that file.

**A resolved call boxes its type-argument facts.** The eight facts only a member on a
written-type roster needs (`written_class` to `path_graph`) are one `WrittenTypeArg` behind
`ResolvedCall::written_args`, an `Option<Box<_>>`. A reader calls `written()`, which returns an
empty static set for every other call, and a writer calls `note_written`, which boxes nothing for
a `None`. A `ResolvedCall` is 256 bytes, down from about 380, pinned by
`an_entry_costs_a_bounded_number_of_bytes`, and the record format moved to 10. The check's peak
fell from 95.8 to 94.5 bytes per source byte. **Cost:** one allocation more per call on a roster,
which is a few calls in a program.

**An edit to a lent file is analysed from that file, and filed under its lender.** A lender owns
every file it lends its map to (stage 7's turn order), so an edit to one class file queued a
partial turn of the lender, which resolved its whole program again: 423 reads for one edit on
`large_program`, against a bound of 102. `SymbolIndex::unlend_parts`
(`crates/nvs-lsp/src/index.rs`, called at the end of `revalidate`) takes each file a lender lends
to out of the lender's partial turn and queues a turn of that file in its place
(`SymbolIndex::unlent`). The turn borrows the map and resolves only what it reaches: 101 reads.
What it finds is filed under the lender (`merge_lent`): each record keeps the lender as its
owner, and a file the turn read that the lender did not is added to the lender's reads. The file
keeps its record until its turn (`drop_for_turn`), so a request finds the turn that names what it
asks about (`next_reading`). The first form made the file its own entry from then on, so which
files were entries, and which entries read a file, depended on the edits that came before: a
cached index and a fresh one differed (`incremental::a_cached_analysis_reports_what_a_fresh_one_does_after_every_kind_of_edit`),
and a request settled the whole queue (`walk::references_check_only_the_files_that_name_the_symbol`).
A cold index and a whole turn of the lender are unchanged. **Cost:** one pair of paths per file
waiting on such a turn. A lender's reads only grow until its next whole turn: a reference an edit
removes stays among them, so a later edit of that file may queue the lender once more.

**The index file goes to the user's cache folder** when the data folder cannot be written: the
platform's cache folder and `nvs` in it, `%LOCALAPPDATA%\nvs` on Windows,
`~/Library/Caches/nvs` on macOS, and `$XDG_CACHE_HOME/nvs` or `~/.cache/nvs` elsewhere. It is created
privately (`create_private_root`, `crates/nvs-config/src/data.rs:778`). `nvs code` prints one line on
standard error naming the folder it could not write and the folder it used. With neither folder
writable, the call runs cold and says so in that line. Only the index file moves. The compiled-code
cache keeps its own rule.

**`outline` reads one parse.** It parses the named file and lists its declarations, as the editor's
document symbols do, with no index and no survey. A file with a parse error lists what the parser
recovered, as the index does today. The cold-index cases in `start_cost.rs` then drive `nvs code
refs`, which still builds the whole index, so stages 5 to 7 keep measuring it. Measured on `refs`,
every figure matched `outline`'s, so the bounds stayed. `bun nv start-cost --code` and `--profile
code` drive `refs Registry1\App` too.

**Each file's `use` maps are built once, by the resolver.** `nvs_hir::UseMaps` holds the map in
force at each top-level statement, one `Arc` per run of `use` lines, on `Module::use_maps`. A
pass reads `UseMaps::before(stmt)` and skips the `use` lines. A file the resolver did not collect
builds its maps when a pass reads it (`Module::use_maps`), so a stale or absent entry never
changes a result. The maps keep every pass's own scoping, including a later `use` of a short
name replacing the earlier one. The resolver's own walk keeps its first-wins map for the
duplicate-import error. **Cost:** one map per run of `use` lines per file, as long as the
`Module` lives: about the size of the file's `Import` entries again.

**A function's blocks share one list of its instructions.** `BasicBlock::insts` is an
`ir::InstList`: the range `start..end` of an `Arc<Vec<Inst>>` every block of the function
holds. It reads as a `[Inst]`, so none of the 225 reading sites changed. `Lowering::finish`
moves each block's pooled list into one list of exactly their number. A pass that changes
instructions goes through `Function`: `edit_insts` and `edit_inst` edit in place and allocate
nothing, and `rewrite_insts` and `retain_insts` build the function's list again with one
allocation. A clone of a function shares the list, and its first edit copies it once
(`Arc::make_mut`). The other two designs rewrote every reader: a `Range<u32>` the readers
index the function's list with, and a `Function::insts(block)` accessor. Simplicity of the
implementation favoured the shared list. **Cost:** an `Arc` header per function, and
`edit_inst` takes one refcount step per block of the function. A function whose blocks were
built one list each, such as a synthesized forward, is copied into one list at its first
edit. Measured on `large_program`: 383,121 to 377,739 allocations, about 1.4%. The estimate
of 5% counted every block, and a block whose pooled list was already exact made none before.

**A record's writer reuses its thread's lists.** `record::encode_with` takes its output and
type lists and its file and type maps from a thread-local `Spare`, and gives them back
emptied. A pool passed in by the caller was declined: `encode_with` has callers in
`nvs-types`, `nvs-ir` and `nvs-lsp`, and each would carry it. **Cost:** per thread that
writes records, the largest record's lists and maps, at most 1 MiB (`SPARE_BYTES`), for as
long as the thread lives. That is bounded by the worker count, never by the traffic.
Measured on `large_program`: 369,015 to 352,868 allocations.

**Each fallible site keeps its own landing block.** Sharing one between two sites was weighed
and declined. A landing block's raise site and its `Propagate` frame carry the statement's line
(`Lowering::source`, `frame_label`), so only two sites on one line with equal temporaries,
pending refs, locals and try frames could share one. More decisive: the ownership pass rewrites
a landing block's releases only when exactly one error edge reaches it
(`crates/nvs-ir/src/ownership.rs`, the edge counts in the borrow search and `staged_release`).
A shared block turns those rewrites off, so compiled code would keep refcount operations it
drops today. That spends request-path latency to save compile-time allocations, against the
ordering. **Cost:** none; the IR keeps one landing block per fallible instruction.

**A string literal is cooked once per lowering.** Keeping the cooked text across a file's two or
three lowerings was weighed and declined for now. It needs `InstKind::ConstStr` to hold a shared
string, read at 105 sites in 28 files across `nvs-ir` and `nvs-codegen`, and a per-file table
of cooked literals that lives across the passes. It saves at most one allocation per literal per
extra lowering. `large_program` has one or two literals per file, so its count would move by a
few hundred of 332k. The registry tree ranks `cook_single_quoted` at 1.8% of blocks, so a profile
that ranks it first reopens this. **Cost:** none; each lowering keeps its own exact `String`.

**The built-in components' classes are built once per process.** Every check seeded the
built-in manifests' signatures again, and they are the binary's. `ext_lib::BuiltIns` builds
them once, from the first set that starts with built-in manifests: their types in a frozen
interner layer over the `Core` base, and each class in an `Arc` every table shares
(`SignatureTable::seed_shared`). A later set uses them when it starts with the same manifests
(`Arc::ptr_eq`, else `==`), and when its interner sits on that layer
(`TypeInterner::sits_on`); a fresh interner is layered over it. Any other interner, or a set
that starts with other built-in manifests, seeds them itself, as before. Putting the
components in the `Core` base itself was declined: the base would need the manifests, which
`nvs-types` cannot load, and a check with no built-ins would carry their types. **Cost:** one
copy of the built-in classes and their types for the life of the process, which each check
used to build and free. Only the first set is kept, so it never grows.

**What stops it.** One attempt per item and two sessions per stage. An item that cannot land in one
attempt goes to `### Backlog` with what blocked it.

**Lanes.** Stages 3 and 4 (`nvs-hir`, and every caller of `QName`) touch nearly every crate, so they run
in order and alone. Stage 2 (`code.rs`, `data.rs`, `server.rs:4136`) is disjoint from stages 3 to 9 and
may run as a side goal beside stage 3. Stages 5, 6 and 7 share `nvs-lsp` and run in order. Stage 8
(`nvs-cli`'s check path, `nvs-ir`) is disjoint from stages 5 to 7 and may run beside them once stage 4
is done.

## Stages

### 1. the debug build counts the process's peak heap and allocations, and two tests pin a cold nvs code call and a whole-program check at today's figures

- [x] `crates/nvs-runtime/src/budget.rs:1455`: a process-wide live and peak byte count and an allocation
  count in `Accounting`, behind `cfg(debug_assertions)`. `rule:programs/memory-priority`.
- [x] `crates/nvs-diagnostics/src/work.rs:122` and `crates/nvs-cli/src/main.rs:871`: `allocations=` and
  `peak_heap=` on the `work:` line.
- [x] `crates/nvs-lsp/src/workers.rs:272`: `NOVIS_INDEX_WORKERS` in a debug build alone.
- [x] `crates/nvs-cli/tests/start_cost.rs:128`: `large_program` links each copy's classes to the next
  copy's, as § *Standing decisions* says, and the existing bounds of `every_command_on_a_large_program_stays_within_its_counted_work`
  are measured again on it.
- [x] `crates/nvs-cli/tests/start_cost.rs:397`: `a_cold_code_call_on_a_large_program_stays_within_its_counted_work`
  and `a_whole_program_check_on_a_large_program_stays_within_its_counted_work`, each with the ratios of
  § *Standing decisions* at today's figures plus 10%. Run both once by name.
  - [x] both tests, with the ratios, written and green on the island fixture
  - [x] bounds measured again once `large_program` links its copies (the item above)
- [x] `tools/nv/cmd/start-cost.ts:1`: `--profile <command>` runs the recipe in `novis-test` and prints
  the three tables, and `--code` prints cold and warm wall, CPU and peak memory of `nvs code outline`
  and `nvs check` on 18 copies of the registry library, at one worker and at every core. Its header
  says both.
  - [x] `--code` written and run once: cold `code outline` 1,270 MB at one core and 2,319 MB at every
    core, cold `check` 1,136 MB, warm `outline` 0.4 s
  - [x] `--profile` written, with unit tests of its ranking
  - [x] `--profile check` run once in WSL, and its three tables read

### 2. nvs code keeps its index where the data folder cannot be written, and outline reads one parse of one file

- [x] `crates/nvs-config/src/data.rs:822`: the user's cache folder, beside `developer_for`, with its
  per-platform test.
- [x] `crates/nvs-lsp/src/server.rs:4136`: `index_file_of` falls back to it, and
  `crates/nvs-cli/src/code.rs:725` prints the one line. `nvs_code_keeps_its_index_where_the_data_folder_cannot_be_written`
  in `crates/nvs-cli/tests/code.rs:1`.
- [x] `crates/nvs-lsp/src/server.rs:4123`: a save that fails prints one line naming the index file
  and the reason, and `crates/nvs-lsp/src/disk_index.rs:258` writes a path that is not UTF-8 by its
  bytes, so one such path no longer refuses the whole file. `an_index_with_a_path_that_is_not_utf8_is_saved`.
- [x] `crates/nvs-lsp/src/index.rs:3943`: a file with errors keeps its entry and its stamp as a clean
  file does, so a warm call on an unchanged tree analyses nothing whatever the errors.
  `a_warm_code_call_analyses_no_file_with_errors` in `crates/nvs-cli/tests/code.rs:1` (`parsed=0`).
- [x] `crates/nvs-cli/src/code.rs:1081`: `outline` from one parse, with
  `outline_reads_one_file_and_builds_no_index` (`read=1 parsed=1`, no index file written).
- [x] `docs/rules/tooling/nvs-code-answers-about-the-project.md:251`: where the index file lives, the
  fallback, the line it prints, and `outline`'s one parse. Then `bun nv rules --render`.

### 3. a QName is one shared string: a clone allocates nothing and printing one builds no string

- [x] `crates/nvs-hir/src/qname.rs:34`: the `Arc<str>` representation, `parse` (`:55`), `join` (`:68`),
  `member` (`:123`) and `Display` (`:217`). `a_qname_clone_allocates_nothing` and
  `a_qname_writes_itself_without_allocating` in its test block, reading the allocation count.
- [x] Every caller of `segments()` and of a `QName` built from segments, crate by crate, until
  `cargo build` and `cargo clippy --all-targets -- -D warnings` are green.
- [x] `crates/nvs-cli/tests/start_cost.rs:397`: lower the two tests' allocation bounds to the new figures.

**Split:** an `Explore` subagent lists every file that calls `segments()` or `QName::from_segments`,
grouped by crate. Writing subagents adapt one crate each, and the crates are disjoint. None of them
builds, and the session builds once they all end.

### 4. the name resolver's hot paths make no name they then throw away

- [x] `crates/nvs-hir/src/hierarchy.rs:1082`: `resolve_ref` looks a name up by `&str` and clones only
  the result. `resolve_ref_allocates_at_most_its_result`.
  - [x] `resolves_to` compares a written name with a known one and allocates nothing.
  - [x] `resolve_ref_allocates_at_most_its_result` passes.
- [x] `crates/nvs-hir/src/requires.rs:1223` and `:1125`: `is_program_scan` and `record_name` compare
  text and parse no name.
  - [x] `is_program_scan` reads `resolves_to`.
  - [x] `record_name` keeps the name it resolves, so it builds only its result.
- [x] `crates/nvs-types/src/deprecated.rs:518` and `crates/nvs-hir/src/resolve.rs:386`: `in_namespace`
  and `owned_enum` build no name to compare.
  - [x] `owned_enum` joins its key on the stack and builds the name only when it is found.
  - [x] A deprecation lookup on a class with no deprecation builds no key.
- [x] `crates/nvs-hir/src/aliases.rs:155`: the imports table is shared, never cloned whole. The clone
  site is the caller of `RawTable<(String, QName)>::clone_from` in the stage-1 profile.
  - [x] Each alias shares an `Arc` table (`aliases::Imports`).
  - [x] `members::check_stmts` borrows its namespace and imports in every nested block.
- [x] Run `bun nv start-cost --profile check` and `--profile code` (`code refs`), and fix each `QName`
  site still in the top ten by blocks. Lower the allocation bounds.
  - [x] About 130 `to_string()` comparisons read `as_str`, and `SymbolTable` is keyed by `QName`.
  - [x] The bounds are the new figures plus 10%.

### 5. the autoload survey's parses are the analysis's parses, so a cold index parses each file once

- [x] `crates/nvs-hir/src/lenders.rs:82`: the survey's parses can be taken whole after its walks.
  Built as a survey that parses through the cache (§ *Standing decisions*).
- [x] `crates/nvs-lsp/src/document.rs:795` and `crates/nvs-lsp/src/parse_cache.rs:534`: `survey_tree`
  puts them in the `ParseCache` under each file's stamp (`parse_cache.rs:118`).
- [x] `crates/nvs-cli/tests/start_cost.rs:397`: `a_cold_index_parses_each_file_once`
  (`parsed=` equals the files under the root). Lower the bounds.

### 6. a part reads its plan's resolved graph, so the index's peak does not grow with its workers

- [x] `tools/nv/cmd/start-cost.ts`: `--callers <site>` ranks one DHAT site's callers by blocks and
  by bytes live at the peak, alone on the kept profile or after `--profile`.
- [x] `crates/nvs-lsp/src/index.rs` `plan_entry`: the plan returns its `Resolution` in an `Arc`
  with its files.
- [x] `crates/nvs-lsp/src/workers.rs` `Task::Part`: the part carries that `Arc`, and
  `analyse_part` (`index.rs`) checks the part's bodies against it and resolves nothing.
- [x] `crates/nvs-lsp/src/index.rs` `plan_entry` and `workers.rs` `Task::Part`: the plan also
  returns its session's interner and the signature parts it folded, and a part's session starts
  from them (*The second cause*, § *Standing decisions*).
- [x] `crates/nvs-cli/tests/start_cost.rs`: lower `CODE_EVERY_CORE` to the new figures. The
  1.25-times test moved to stage 9 (*What stops it*, § *Standing decisions*).
- [x] `docs/rules/ide/the-index-is-incremental-and-persistent.md`: a Declined bullet for the empty
  session per job, with its figures. `crates/nvs-lsp/src/workers.rs`'s *What it costs* says a part
  shares its plan's graph. Then `bun nv rules --render`.

### 7. each file's names are resolved once per cold index, not once per entry that reaches it

- [x] `crates/nvs-lsp/src/index.rs:3892`: the cold settle's plan resolves each file once and records its
  surface.
  - [x] trace which entries resolve on `large_program`: seven lent class files and the program
  - [x] a lender's turn comes before the first file it lends to, in `settle_one` and the split
  - [x] a part checks at most 128 files, so the one-worker peak stays under its bound
  - [x] `CODE_*` lowered to the new figures, and the `.lspt` suite green
  - [x] the survey's walk of a lender is the lender's only resolution (842 loads to 421)
- [ ] `crates/nvs-lsp/src/document.rs:1749` and `:1809`: `analyse_lent` reads a reached file's resolved
  surface and resolves only the entry's own files, per lender for a lent map. Moved to `### Backlog`:
  the fixture loads each file once without it.
- [x] `crates/nvs-cli/tests/start_cost.rs:397`: `a_cold_index_loads_each_file_once` (`loaded=` within
  1.1 times the files). The `.lspt` suite is the safety net: run `bun nv suite lsp-test tests/lsp/` once.

### 8. a whole-program check holds one file's IR at a time for its warnings

- [x] `crates/nvs-cli/src/cache/per_file/warnings.rs:9`: the callee summary the ownership pass reads,
  collected for every function before lowering.
  - [x] The design: what reads across files, the passes, and the cost (§ *The check lowers one
    file at a time*).
  - [x] `crates/nvs-ir/src/lower/mod.rs:1484`: `link`'s synthesized tail (exception constructors,
    delegation forwards) and the per-function `resolve_pending_checks` split into functions both
    paths call.
  - [x] `crates/nvs-ir/src/forms.rs:1482`: `run` split so a file's candidates are judged from
    given summaries and a "can fail" table; `judge` (`:1883`) reads the table where it walks bodies.
  - [x] `crates/nvs-ir/src/ownership.rs:168` and `:429`: `run` split into the summary, the
    per-function decisions, the lend sites and the lent bodies, each callable per file.
  - [x] The new module's survey and passes 2 to 6, returning the four row lists `link` gives.
- [x] `crates/nvs-cli/src/main.rs:1774`: lower, warn and free one file at a time.
- [x] `crates/nvs-cli/tests/start_cost.rs:397`: `a_whole_program_check_warns_as_the_whole_program_lowering_does`
  and `a_whole_program_check_holds_one_files_ir_at_a_time`. Lower the check's peak bound.

### 9. an expression, a statement and a token cost a bounded number of bytes, and the final bounds hold

- [x] `crates/nvs-types/src/expr_table.rs:2398`: the table reserves from the expression count it can
  know, and `ExprInfo`'s largest rare fields move behind a `Box`. A `size_of` test pins its size.
  - [x] `ExprInfo` boxes `ResolvedCall` and the observer and guard: 144 bytes, down from 448,
    pinned by `an_entry_costs_a_bounded_number_of_bytes`.
  - [x] `ResolvedCall` shares the facts it copies from its `MethodSig` (`param_tys`,
    `param_names`, `inout`, `covariant`, `defaults`, `param_text`): each is an `Arc<[T]>` on
    the signature, and a call site takes six refcount increments and no allocation.
  - [x] The program's table frees its doubling room once the walk records its last entry
    (`ExprTypeTable::trim`, called at the end of `check_files`).
- [x] `crates/nvs-syntax/src/ast.rs:1`: `Expr` and `Stmt` box their largest rare variants, with a
  `size_of` test for each.
  - [x] `ExprKind::Fn` boxes its `FnExpr`: an `Expr` is 96 bytes, down from 160.
  - [x] Each declaration statement and a `foreach` binding's written type are boxed: a `Stmt` is
    208 bytes, down from 352, and an `Arg` 128, down from 192.
  - [x] `an_expression_and_a_statement_cost_a_bounded_number_of_bytes` pins all three.
- [x] `crates/nvs-cli/tests/start_cost.rs`: `a_cold_index_peak_does_not_grow_with_its_workers`
  (written, `#[ignore]`d while red, 1.72 times now) passes, peak at `NOVIS_INDEX_WORKERS=1`
  against the machine's count, within 1.25 times. Find what each worker still holds with
  `start-cost --callers` on the sites below, fix it, remove the `ignore`, and lower
  `CODE_EVERY_CORE`.
  - [x] A worker's part keeps no second copy of an output it walked
    (`CheckCache::set_drop_walked`, `61bf4cead0`).
  - [x] A check finds what each file read in sorted lists of the graph's rows
    (`file_key::Surfaces`, `70053993ae`): every core 150.93, 1.82 times one worker.
  - [x] The parts of a plan share one `Surfaces` (`008b47d97d`): every core 138.52,
    1.67 times one worker.
  - [x] What the check holds per part, probed and cut.
    - [x] The probes found the attribute table was 2.26 MB of each part: it keeps an entry
      only for a declaration with an attribute (`a99025cce3`): every core 128.47.
    - [x] A kept signature fold shares its class graph (`d7da8df538`).
    - [x] A part interns its own types over its plan's interner (`eae6f614f9`): 1.36 times
      one worker on `large_program`, down from 1.52.
    - [x] Every enum table reads `Core`'s enums from one process-wide table (`da13a6bce6`).
    - [x] The attribute table keeps a scope only for a class with an attribute, and
      `class_decl` finds a parent through the symbol table (`ade37bb6c2`): every core
      91.3 MB on the 100-copy tree, down from 93.8.
    - [x] `build_analysis`'s program-sized lists per part: the parts of a plan share one
      list of its reads, and send no `skipped` list (`195da211f4`): every core 102.37,
      1.24 to 1.26 times one worker.
    - [x] Every use a record lists shares the file's path and its method's name
      (`10b60b914d`): every core 99.24, one worker 79.75; 1.26 to 1.28 times.
    - [x] The check cache boxes each output, and a worker forgets a part's outputs once
      its records are built (`b78fd8425b`): a `FileOutput` is 2.8 KB inline, so each
      worker's map kept 0.71 MB. Every core 81.82 alone, 1.22 to 1.24 times one worker.
    - [x] A stub output keeps its file's errors, so a cold index flags a file whose body
      erred (`ce747192cf`).
  - [x] The test passes, its `ignore` is removed, and `CODE_EVERY_CORE` is lowered (102.7).
- [x] Run `bun nv start-cost --profile check` and `--profile code` (`code refs`) again, and fix the
  largest site by bytes live at the peak until the final bounds hold.
  - [x] The parser's call arguments, statements, `if` arms, array items and parameters take
    exactly their room (`take_exact`, `crates/nvs-syntax/src/parser/mod.rs`).
  - [x] What the check keeps live across files during its walk: the cache's `FileOutput` of every
    walked file beside the program's table. A one-shot check with a store keeps each walked
    file's record instead (`CheckCache::keep_walked`): 87.19 bytes per source byte, down
    from 94.5.
  - [x] A one-shot check writes each kept record to the store as it is encoded, so the
    payloads and the kept parts are not live at once (`records::prepare_each`): 85.92.
  - [x] A one-shot check writes each file's record as its walk ends, so one record is live
    at a time (`nvs_types::partial::RecordSink`, `nvs_lsp::graph::RecordWriter`): 84.04.
  - [x] `ResolvedCall`'s rare fields behind one `Option<Box<_>>` (`WrittenTypeArg`): 264 bytes,
    down from about 380.
  - [x] Class, interface and enum member lists and `match` arms take exactly their room too:
    82.45, and `code refs` 95.64 at one worker.
  - [x] The check's peak is not at the walk's end: 15.49 MB before `exprs.trim()`, with 2600
    entries in room for 5120, against 15.72 MB at the run's end, in the lowering.
  - [x] A landing block reserves its releases once, and a body records each callee's label
    once (`BodyWriters::note_call`).
  - [x] The check's test counts a run without `--count`, whose own lexing and node tree were
    0.33 allocations per token: 14.43, bound 15.9.
  - [x] A lean parse cache builds no syntax index (`nvs_syntax::parse_with_trivia`): 14.11.
  - [x] A terminator's targets, a merge's edges and `effects::types` allocate once or not at
    all; a visible method call builds no member text; a record's types reuse their buffers;
    a call in parameter order lowers into one list, and `arg_slots` is shared: 13.76, bound 15.2.
  - [x] A callee's label is one exact allocation (`QName::member_text`, `ResolvedCall::label`),
    a declared class's resolved name is the declaration's own (`resolve_ref_in`), a positional
    call shares its file's slot list, and the deprecation check copies only kept uses: 13.53,
    bound 14.9.
  - [x] Every `nvs-types` reference with the symbol table in reach shares the declared name, an
    alias lookup builds none, and a test-code, grant, namespace or ancestor lookup builds no
    key: 13.26, bound 14.6.
  - [x] The signature, check, enum and declaration passes read each file's `use` maps, built
    once by the resolver (`nvs_hir::UseMaps`): 13.25.
  - [x] The lowering's allocations, toward 4 per token.
    - [x] A function's effect parts build their type and definition maps only for a callable
      it runs, and a listed callee builds no name: 13.16.
    - [x] The ownership pass rebuilds only the blocks it changes, the effect summaries grow in
      place, and a join copies only the slots it adds: 12.39.
    - [x] The ownership pass's walks share one function's lists: 12.35.
    - [x] A landing block's backtrace label shares its function's part (`ir::FrameLabel`):
      12.24, bound 13.5.
    - [x] `start-cost --callers` matches a frame at any depth, so a frame that is not an
      allocation site, such as `to_string`, names its callers.
    - [x] A raise site shares its function's file and member (`ir::Site`), and an `Inst` is 144
      bytes, down from 176 (`crates/nvs-ir/tests/inst_size.rs`).
    - [x] A call's temporaries are released and forgotten in place, and the rereads and
      hand-cut walks visit a statement's parts with no list (`rereads::Parts`): 12.03, bound 13.3.
    - [x] An operand is judged against the arguments and holes after it with no list
      (`lower::Later`), a landing block reserves its locals with its releases, a read's root
      borrows its name, a call's argument types reuse a pooled list (`ArgTypes`), and
      `MethodSig::param_quals` is shared: 11.97, bound 13.2.
    - [x] A function's blocks grow one list (`lower::Building`), and a method binds its
      parameters into a map sized for them with no copy of a name: 11.71, bound 12.9.
    - [x] The hierarchy, member, alias and constant passes read the resolver's `use` maps
      (`UseMaps::shared_before`): 11.68.
    - [x] A one-shot check with a sink keeps no copy of a walked output
      (`CheckCache::keep_walked`): 11.43, bound 12.6.
    - [x] A parser checkpoint reuses the last one's buffers and copies no lexer
      (`lexer::LexerMark`): the registry check 427,427 to 420,670 allocations.
    - [x] `Env`'s clones and `QName`'s `to_string` in the lowering.
      - [x] A `try` region's landing edges share one environment while nothing rebinds between
        them (`lower::EdgeEnv`): 11.42.
      - [x] A revocation check reads the call's class name with no copy, and
        `InstKind::ClassDescConst` and `InstKind::New` share the resolved name
        (`QName::shared`): 11.41.
      - [x] A method call's label is one exact allocation, a class row's method list builds a
        label only for a program with test code, a frame's text is built at its exact length,
        and a static call borrows its method name from the source: 11.25, bound 12.4.
      - [x] A join edits an incoming edge's own environment in place (`merge_envs`), and a
        definitely-assigned local is one shared name (`Live`, `nvs-types`): 11.20.
      - [x] The field and static-property instructions' class names (`FieldGet`, `FieldSet`,
        `FieldTake`, `LendPoison`, `FieldIsInit`, `FieldSlot`, `StaticGet`, `StaticSet`) are
        the resolved name's own `Arc<str>`: 11.11, bound 12.3.
      - [x] `ResolvedCall::method` shares the signature's own name: `ClassSignature::methods`
        is keyed on `Arc<str>`, and `resolved_call` takes its key: 11.01, bound 12.2.
    - [x] A block builds its instructions in a pooled list and keeps an exact copy
      (`lower::exact_list`), the ownership pass sizes its definitions map once (`defs_of`),
      and a function's span tables are pooled the same way (`ids::exact_spans`): 10.85,
      bound 12.0.
    - [x] A local bound again shares the name an earlier bind made (`lower::local_name`):
      10.76, bound 11.9.
    - [x] A loop's header scan and a join copy no name they already have, and the start-cost
      test prints its raw counts: 430,949 allocations.
    - [x] A function's block list is pooled (`lower::pooled_blocks`), the reread scan reads a
      statement's heads in place, and a static call borrows its method's name: 427,524,
      10.68, bound 11.8.
  - [x] The clones the profile ranks under `Clone>::clone`, toward 4 per token.
    - [x] An anonymous function's literal is an `Arc` in `ExprKind::Fn`, so the lowering keeps
      it with no copy: 426,159.
    - [x] `CoreShape`'s field lists are `Arc` slices: 424,545, bound 11.7.
    - [x] A lean parse records no modifier positions (`parse_with_trivia`): 422,616.
    - [x] `assignable` copies a union's members onto the stack (`Members`), `substitute` reads
      a type variable in place, and `single_value_base` copies no type it leaves unchanged:
      420,885, 10.51, bound 11.6.
    - [x] `Ty`'s heap variants are shared slices, so the 67 `get(..).clone()` sites and
      `TypeInterner::intern` copy no list.
      - [x] `Union` and `Intersection` are `Arc<[TypeId]>`, gathered in the interner's
        kept list: 419,988.
      - [x] `Class`'s arguments and `CallableSig`'s parameters, an empty list static
        (`ty::shared_list`): 419,803.
      - [x] `Shape` is `Arc<[ShapeField]>`: 419,367.
      - [x] `SingleValueString`, `TypeVar`, `ShapeOfCallables` and `EnumCase`'s case are
        `Arc<str>`: 419,285, 10.47, peak 82.02.
    - [x] `TypeInterner::union_members` returns the interned slice.
    - [x] A folded signature table shares each part's `ClassSignature` (`Arc`), and the
      program's marks live beside them (`signatures::Marks`): 417,644, peak 72.39, bound
      79.7; `code refs` at one worker 84.99, bound 93.5.
    - [x] `Uses` names are `Arc<str>`, and `check_files` absorbs the declared and resolved
      sets by reference: 410,445, 10.25, bound 11.3; `code refs` 14.18, bound 15.6.
    - [x] `build_class_layouts` moves each class's attribute list: 410,142.
    - [x] The next ranked clones: `lower_if`'s `then_env`, `retrieval.rs:228`'s
      `current_imports.clone()`, `open_loop_header`, `lower_coalesce`, `landing_block`,
      `infer_class_const` (`members.rs:251`).
      - [x] An attribute scope shares its file's `use` map (`each_declaration` passes the
        `Arc`).
      - [x] Every environment copy in the lowering goes through `Lowering::fork_env`, which
        reuses a map a join or a dead arm freed (`recycle_env`, at most 8 kept).
      - [x] A class constant's read moves its name into its entry: 410,055.
    - [x] A new profile after this group (after `0beb0f235d`), and its largest site by blocks.
    - [x] The sites that profile ranks, toward 4 per token.
      - [x] Ending a loop iteration copies none of its frame's sets (`end_iteration_at`):
        409,591.
      - [x] A method body copies its label only for a route read or call it keeps
        (`RouteTable::note_bodies`, `note_calls`): 407,795.
      - [x] An instance call borrows its method's name from the source
        (`infer_method_call`): 407,193, 10.17.
      - [x] A landing block shared between two fallible sites with the same releases: weighed
        and declined (§ *Standing decisions*, *Each fallible site keeps its own landing block*).
      - [x] A body records each callee as its shared class and method name
        (`BodyWriters::note_call`, record format 11): 405,908.
      - [x] `generics::Bindings` and `MethodSig::type_params` and `type_bounds` are keyed
        on shared names: 405,043.
      - [x] The `require` walk shares a declared class's name (`requires::record_name`
        through `resolve_ref_in`): 404,508, 10.11, bound 11.2.
    - [x] A new profile after `2f223b7568`, and its largest sites.
      - [x] A `use` line's target shares its declared name (`SymbolTable::name_of`), and the
        resolver's `use` maps take the targets it parsed (`UseMaps::of_imports`): 404,301.
      - [x] A member or constant lookup builds no visited set (`member_declared`,
        `resolve_const_owned`), and `warn_override` walks nothing with no deprecation:
        400,254, 10.00, bound 11.0.
      - [x] An anonymous object's fields take exactly their room (`open_fields`): peak
        72.31; `code refs` at one worker 84.85 and 13.93, bounds 93.4 and 15.4.
      - [x] A `Core` roster lookup builds no name, and the route walk builds a label only
        for a callee it has not visited: the registry check 339,636 to 338,763.
      - [x] The `require` walk builds no name for a `Core` class
        (`QName::text_is_core`): 338,631.
      - [x] `StaticCall`, `ClassConstAccess`, `StaticPropertyAccess` and `ClassNameConst`
        keep a named class with no `Box<Expr>` (`ast::ClassTarget`), and `StaticCall`'s type
        arguments are a boxed slice, so an `Expr` stays at 96 bytes: the registry check
        338,631 to 334,080; peak 72.03, bound 79.3; `code refs` 84.56, bound 93.1.
      - [x] The structural levers (### Next).
        - [x] A new profile after `4a8be6c035`: `Box<Expr>` 2.8% of blocks.
        - [x] A binary expression boxes its two operands once (`ast::Operands`): the
          registry check 334,194 to 331,895.
        - [x] `MethodCall`'s receiver kept with no box when it is a variable (`ast::Receiver`):
          331,895 to 330,952.
        - [x] `PropertyAccess`'s receiver the same way: 330,354.
        - [x] `Assign`'s target and value in one box, and `Ternary`'s three
          (`ast::AssignSides`, `ast::TernaryParts`): 329,909; peak 71.40, bound 78.6;
          `code refs` 83.93 and 13.85, bounds 92.4 and 15.3.
        - [x] A new profile after `d55c12c7b3`: `Box<Expr>` 0.7% of blocks.
        - [x] The maps that rehash while the check fills them (### Next).
          - [x] The effect summaries' map is sized from its function count. The check cache's
            and the method map's reservations were taken out again (`3439edebaf`): they
            raised a cold `code refs` at every core to 283.69, over its bound.
          - [x] A method body's scope and live set have room for its parameters
            (`LocalScope::with_params`, `Live::with_room`): 329,619.
          - [x] The span-to-`ExprId` map: weighed. `shrink_to_fit` at `trim` moved no figure,
            because the map is over half full when the walk ends.
          - [x] `Uses`' map and the lowering's `Env`: not needed once the bounds held, and kept
            in ### Backlog.
        - [x] Each pass reads a `namespace` line's segments from the file's `use` maps
          (`UseMaps::namespace_of`): the large check 396,908 to 391,193, 9.77, bound 10.8;
          `code refs` 13.47, bound 14.9.
        - [x] A class or interface looked up or compared by name reads the `QName`'s text:
          the slot checks, the admitted classes, the carrier and value-object tests, a written
          class's owner rosters, the method flattening, and three interface tests (`e3da6c410a`,
          `89ce1ed0e1`): 388,379, 9.70, bound 10.7; `code refs` 13.43, bound 14.8.
        - [x] A new profile after `89ce1ed0e1`: `Vec<Inst>` 5.8% of blocks, the `ValueId`
          lists 3.0%.
        - [x] The `require` walk and the constant pass read the resolver's `use` maps and
          `namespace` segments (`Harvest::uses`, `d3cb3f798a`): 386,204, 9.65; `code refs` 13.38.
        - [x] A call's arguments are kept inline up to seven (`ids::Args`, `fd0f964360`):
          383,961, 9.59.
        - [x] The ownership pass's reach walk reuses its function's scratch lists
          (`Walk::reached_avoiding_call`, `d34856a0f1`): 383,274.
        - [x] Every call's argument list is built as an `Args`, none converted from a `Vec`
          (`79466c5217`): 383,121, 9.57.
        - [x] A function's instructions in one list: a block's `insts` is a range of one
          shared list (`ir::InstList`), and a pass edits through `Function::edit_insts`,
          `edit_inst`, `rewrite_insts` or `retain_insts` (`2083056544`): 377,739, 9.44,
          bound 10.4.
        - [x] A new profile after `2083056544`: `Box<ResolvedCall>` 2.1% of blocks, the `Arg`
          lists 1.7%, `cook_single_quoted` 1.6%.
        - [x] The ownership pass's walks reuse one function's release list and `Scratch`
          (`76f242cadd`): 377,436.
        - [x] An effect summary's slots share their names, and a lookup builds none
          (`effects::OwnedSlot`, `SlotKey`, `0ce1d101b2`): 369,015, 9.22, bound 10.2.
        - [x] A record is written into the lists its thread's last record emptied
          (`record::Spare`, `b38fd3fbda`): 352,868, 8.82, bound 9.8.
        - [x] A declaration surface writes its rows in one shared buffer (`Surface::row`,
          `5b370d0270`): 350,397; `code refs` 13.31, bound 14.7.
        - [x] A new profile after `5b370d0270`: `Box<ResolvedCall>` 2.2% of blocks, the
          `Arg` lists 1.7%, `cook_single_quoted` 1.7%.
        - [x] A declaration surface's members reuse one cut list and name a member in one
          allocation (`20649a0a07`): the registry check 283,769 to 281,351.
        - [x] A local's name is copied once per body, and its scope, `Live` and the body's
          `LocalBinding` share it (`ca45372793`): 342,543, 8.56, bound 9.5; peak bound 77.7;
          `code refs` 13.08, bounds 92.3 and 14.4.
        - [x] An integer literal with no `_` reads its digits from the source
          (`31ce23814f`): 341,402, 8.53.
        - [x] An inherited method row shares its declaring class's name and parameter lists
          (`MethodEntry`, `a0e6144b9b`): 338,287, 8.45.
        - [x] A slot or parameter check shares the resolved class name (`SlotCheck::Class`,
          `field_classes`, `ParamChecks::classes`, `8553e54053`): 337,096, 8.42.
        - [x] A branch's environment is copied into a map an earlier function freed (the
          thread's `ENV_MAPS`), a join keeps the map it replaces (`merge_into`), and a loop's
          exit moves its header's map (`61960f4ec7`): 336,248.
        - [x] `cook_str_literal`: weighed and declined for now (§ *Standing decisions*, *A
          string literal is cooked once per lowering*).
        - [x] A new profile after `656ec0f991`: `Box<ResolvedCall>` 2.3% of blocks, the `Arg`
          lists 1.9%, `cook_single_quoted` 1.8%.
        - [x] A method's return check builds its label only for a diagnostic (`8e57d92077`):
          332,908; the hand-cut scan visits an `if` condition's operands with no list
          (`f4f2db1062`): 332,800, 8.31, bound 9.2; `code refs` 12.99, bound 14.3.
        - [x] The sites that profile ranks next (### Next).
          - [x] A function's effect parts keep their callee names in one exact string
            (`effects::Callees`, `db902c62b9`): 331,637, 8.28.
          - [x] A method's parameter check builds its label only for a test it emits
            (`0a4762afac`): 330,766.
          - [x] `uses::insert_member`: weighed. It makes one allocation per distinct name and
            none for a repeat, so nothing is left to take.
          - [x] The workers' peak measured: each extra worker adds about one part's facts
            (### Next).
        - [x] The values kept inline in a map or a list, and the profile after `ce747192cf`.
          - [x] `size_of` of each value the check keeps per file or class: `MethodSig` 248,
            `ClassSignature` 592 (in an `Arc`), `ResolvedCall` 248, `ExprTypeTable` 2,312
            (once per output, boxed), `AddedStored` 112, `UnresolvedCall` 96.
          - [x] A parse's syntax index rows are 40 bytes and take exactly their room, and
            `parse` keeps its trivia at its length (`f7bfe068c5`): `code refs` 72.83 at one
            worker, bound 80.2, and 87.76 at every core, bound 96.6.
          - [x] A resolved call keeps its `extend` target and route slots in its box of rare
            facts: 208 bytes (`fc24921ca1`): the check 62.98, bound 69.3.
          - [x] `MethodSig`'s rare fields behind one box (`RareSig`, `c7a6fcf2d2`): 152 bytes,
            down from 248; `core_class` stays inline, since every `Core` row has one
            (`0c053531b5`).
          - [x] A route link's facts boxed beside its call (`RouteLinkFacts`, `0c053531b5`):
            an `ExprInfo` is 112 bytes, down from 144. The check 60.79, bound 66.9; `code refs`
            at one worker 72.62, bound 79.9.
          - [x] An index file's save writes its body once, after its header, with an
            incremental checksum (`disk_index::Encoded`, `1e1089fad1`): `code refs` at one
            worker 71.03, bound 78.2. On `large_program` the save is not the peak.
          - [x] A walk node keeps its scalars in itself (`walk::Fields`, `ce5eb27478`), and
            an index record walks a file once (`written_keys_in`, `f4e16c003c`): 430,097.
          - [x] The deprecation table builds a name only for a deprecation it finds
            (`ceec9adcbf`): `code refs` 414,077, 10.34, bound 11.4; the check 8.00, bound 8.8.
          - [x] A new `code refs` profile, and its largest sites (### Next).
            - [x] The profile after `ceec9adcbf` (`.agent-tmp/profile-code.txt`).
            - [x] A walk node's children take exactly their room, from one open list per
              thread (`walk::close`, `6c9d2b49d1`).
            - [x] A name's postings are one sorted list, and a name already posted copies no
              key (`index::add`, `ebd44340cc`): `code refs` 64.79, bound 71.3.
            - [x] A record's uses and a parse's trivia are exact copies of their thread's
              lists (`5ff9db4d52`, `9efd4e00eb`): `code refs` 398,975, 9.97, bound 11.0;
              the check 319,015.
            - [x] `QName`'s `Display` and `QName::join` in `code refs`.
              - [x] An occurrence's name is an `Arc<str>`: a type's shares its `QName`, and a
                file's uses of one member share one copy (`index::Spelled`, `2cfd9f6942`):
                393,240, 9.82, bound 10.8.
              - [x] The deprecation notices read the resolver's `use` maps (`03a39b7892`):
                384,340.
              - [x] `FileScope::class_at` and `resolved_name` share a declared class's name
                (`SymbolTable::joined_name`, `82df91bed7`): 380,320, 9.50, bound 10.5.
            - [x] Each check's seed of the built-in components' signatures, shared
              (`ext_lib::BuiltIns`, `e6dfb36798`): `code refs` 355,705, 8.89, bound 9.8, peak
              bound 70.1; at every core 11.96 and 84.75, bounds 13.2 and 93.2.
            - [x] A profile of `code refs` on `large_program` itself, and its largest sites
              (`bun nv start-cost --profile code --large`, `34ae12387e`).
              - [x] A read of the classes above a class shares their names, a file's read
                hashes take exactly their room, and a class with no enum or constant builds no
                name for those tables (`45220de45e`): `code refs` 322,390, 8.05, bound 8.9;
                the check 309,064, 7.72, bound 8.5.
              - [x] A worker shares the server's pins and its plan's part digests
                (`afb86ad90f`): every core 74.02 to 75.56, bound 83.1; one worker 63.07,
                bound 69.4; 1.13 to 1.25 times one worker.
            - [x] The workers test holds with room: it measured 1.25 in one of five runs,
              and 1.10 and 1.13 after the two slices below.
              - [x] A part frees each file's stub output before it builds that file's record
                (`2202df5ff1`): one worker 61.44, bound 67.6; every core 74.55 to 75.78;
                1.12 to 1.24 times one worker.
              - [x] An empty `ExprTypeTable` keeps the fields most files leave empty in two
                boxes made on their first write (`Rare`, `56595a9713`): 344 bytes, down from
                2,312; every core 71.40 to 72.01, bound 79.3; 1.10 to 1.13 times one worker.
              - [x] The per-part fixed tables, built once in the plan: not needed for the
                bounds, and kept in ### Backlog as a lever on the every-core peak.
            - [x] The `large_program` profile's allocation sites in the index.
              - [x] The index lexes a file with no token list, and again only for a file
                with a `use` line, into its thread's list (`7e00ea7e81`): 315,608.
              - [x] A read's hash walks a class's ancestors into its thread's list
                (`55962915bc`), and sorts the used and missed names in one list
                (`3823032e4d`): 309,813.
              - [x] An autoloaded file's path is compared with its class name in place
                (`6641ee1280`): 304,093.
              - [x] A record's used and missed names are the check's shared names
                (`e007d616ba`), a used class shares its name, and a member's symbol is one
                exact allocation (`def4eb2878`): `code refs` 290,928, 7.27, bound 8.0; the
                check 295,137, 7.37, bound 8.2.
              - [x] The shape scan keeps a namespace as its text (`2d97f53480`): 289,248.
            - [x] The profile after `2d97f53480` (`.agent-tmp/profile-large-code2.txt`),
              and its largest sites (### Next).
              - [x] An autoload probe builds its path in one allocation, and a recorded
                probe moves its paths into the trace (`8959c7a255`): the check 292,718.
              - [x] A name posted once keeps its posting in the map's slot
                (`index::Posted`, `de1882c7ce`): `code refs` 280,676.
              - [x] An index record walks a file into one flat list of its nodes
                (`walk::flat_of_stmts`, `c420e7978e`): `code refs` 269,659, 6.74.
              - [x] `requires::record_name`'s names, shared per class
                (`Harvest::built`, `6b9747773f`): `code refs` 269,108, the check 292,248.
              - [x] `Surfaces::record` and `each_read`: a file's names sort in its thread's
                list (`file_key::Sorted`, `580ae27bd5`): `code refs` 265,270, 6.63, bound
                7.3; the check 291,346, 7.28, bound 8.0 (`06c7777c09`).
              - [x] A new `large_program` profile of `code refs` and of `check`, and their
                largest sites (### Next).
                - [x] The workers test three times: 1.16, 1.17 and 1.18.
                - [x] The `code refs` profile (`.agent-tmp/profile-large-code3.txt`).
                - [x] A file's hierarchy pass compares a name with `Revocable` by its text
                  (`7c9a79c622`), and an extension set hashes its manifests' text as it is
                  written (`776006b58b`): the check 291,010, `code refs` 264,832.
                - [x] The sink carriers' names are built once per process, and the
                  topmost-declaration walk copies no ancestor list (`f362a7a801`): the
                  check 290,246, `code refs` 264,034.
                - [x] A written `Core` class name shares the process's `Core` table name
                  (`core_lib::resolve_ref_in`, `55485ab88f`): the check 289,689, 7.24;
                  `code refs` 263,358, 6.58.
                - [x] The `check` profile (`.agent-tmp/profile-large-check.txt`).
                - [x] A declaration's name in the index is one shared string, and the
                  postings share it and each used and missed name (`067e622bbd`):
                  `code refs` 256,221.
                - [x] The effect summaries borrow each function's name (`acbe730aac`): the
                  check 286,567.
                - [x] A pass that walks a declaration shares its declared name from the
                  symbol table (`SymbolTable::declared_name`, `76738ec6e3`): the check
                  284,301, `code refs` 254,069.
                - [x] A frame label is one allocation (`cc5559ff50`): the check 281,850,
                  7.04.
                - [x] The sites both profiles rank next (### Next).
                  - [x] An effect join reserves its new slots once, and copies a whole set
                    into an empty one (`42d9fc6880`): the check 280,986.
                  - [x] The override and covariance checks read a class's methods in place
                    (`eccfb16161`), and a class's member reads take their map's room once
                    (`a35a46de40`): the check 280,622.
                  - [x] The class layout table takes its room once (`39f8c74531`).
                  - [x] A function's frame label and member are one shared string
                    (`c3a42def29`): the check 278,533.
                  - [x] A class with no nested enum, alias or attribute builds no owner name
                    (`cc407bdd77`): the check 277,810, 6.94; `code refs` 252,207, 6.30.
                  - [x] The sites left (### Next).
                    - [x] A class's own method map takes its room once (`e936ca2e99`):
                      `code refs` 252,107.
                    - [x] `start-cost --profile` runs `nvs` with a store, as the tests do
                      (`e21ab1b97c`), and a profile of `check` taken with it.
                    - [x] A record's path in the store and its payload are each one
                      allocation (`3e6dfdb9f7`, `aab5681e1b`): the check 265,877, 6.64,
                      bound 7.4.
                    - [x] A one-shot check with no store keeps no copy of a walked output
                      (`20f061e20c`).
                    - [x] A file's declaration surface is written in its thread's buffers,
                      and a copy of its rows shares them (`245db61ffa`): the check
                      257,628, 6.44, bound 7.1; `code refs` 240,992, 6.02, bound 6.7.
                    - [x] A `namespace` line is split once per file, and the member check
                      reads the resolver's `use` maps (`9e6d4ffca9`): the check 255,632,
                      `code refs` 238,792.
                    - [x] An import's short name is a slice of its target (`162f24945f`),
                      and a file's line index is one exact allocation (`c7a1d965c4`).
                    - [x] The sole-body and override passes share each method's name
                      (`ea0aedde29`, `3711aefe63`): the check 251,741.
                    - [x] A record's method declarations share the callers' list's symbols
                      (`40a75a0858`), a file's name table is one string (`8fc4069c8e`), and
                      a record's declaration list is sized first (`c96f089540`): `code
                      refs` 229,685, peak 57.52.
                    - [x] A visibility check builds its member text only for an error
                      (`1373538fd5`, `4b70b31c9c`), the front-end key hashes the
                      manifests' text as written (`5e88468386`), and the layout walks share
                      one `Seen` (`db47e2811c`): the check 247,015.
                    - [x] A declaration's modifier list is inline (`ast::Modifiers`,
                      `e30eb21127`): the check 245,259, `code refs` 227,844.
                    - [x] A lowered function's name is its frame label's shared string
                      (`ir::Function::name`, `59d98f948f`): the check 241,248.
                    - [x] A method's label is one shared string from the check to its
                      lowering (`ExprTypeTable::shared_method_label`,
                      `Lowering::of_method`, `ebcbd7dd7a`): the check 238,640, 5.96, bound
                      6.6; `code refs` 226,619, 5.66, bound 6.3 (`b0798eb142`).
                    - [x] A call instruction shares its resolved call's label, built once
                      (`ResolvedCall::label`, `CallLabel`, `3842a1ad8d`): the check
                      237,843, peak 60.03.
                    - [x] A generator's and an anonymous function's label is one
                      allocation (`lower::member_label`, `506b5acb36`): the check 237,572.
                    - [x] A frame label keeps its function's label and its file apart, and a
                      raise site shares both (`ir::FrameLabel`, `lower::shared_file_name`,
                      `ae3bdd8cbf`): the check 233,519.
                    - [x] A constructor's promoted stores share one class name
                      (`dac8bd2773`), and the ownership and effect passes fill their
                      thread's pooled type, block-index and definitions maps (`pool`,
                      `46405aa12f`, `3bde7b4a82`): 225,761.
                    - [x] A declaration's written modifiers are kept inline
                      (`WrittenList`, `a1d9be4370`): 224,325.
                    - [x] A method's entry environment reuses a freed map
                      (`Lowering::fresh_env`), and the release order is the thread's list
                      (`8ed9a00108`): 220,684, 5.51, bound 6.1 (`765c239562`).
                    - [x] The conformance checks read a class's links and method names in
                      place (`ec76432bdd`): 216,363.
                    - [x] A method's signature lists are built straight into their shared
                      slices, and an empty one shares the static slice (`a8c12a44df`,
                      `a76823b706`): 203,146.
                    - [x] A property read copies its name once, and an effect slot shares
                      its class label (`f7157707d3`): 200,269.
                    - [x] A body's live set and name map are its thread's (`Live`,
                      `locals::give_back_names`, `eafd73f50e`): 196,805.
                    - [x] The reread scans reuse one list, short positional slot lists are
                      the process's, and a property access borrows its name (`b8779d7dc0`,
                      `ad7d78ea6b`): 193,778, 4.84, bound 5.4; `code refs` 5.08 and 5.90,
                      bounds 5.6 and 6.5 (`d7989858bd`).
                    - [x] A signature fold shares each part's member reads and file uses
                      in an `Arc` (`0193cf03b6`), a found member's use shares its declared
                      symbol (`aa6b077d98`), a store's temp path is one allocation
                      (`8d2307cfab`), and a method's label shares its reads' key
                      (`41e3282828`): the check 188,081.
                    - [x] A method call on its resolved class shares the call's label
                      (`face21243b`): 187,679.
                    - [x] A function the check's per-file passes free gives its
                      instruction, block and span lists, and its file's function lists, to
                      the next one (`give_back_part`, `920cb5d226`, `f1b8cf4ceb`): 177,034,
                      4.42, bound 4.9; `code refs` 4.97 and 5.79, bounds 5.5 and 6.4
                      (`0f8dc5b482`).
                    - [x] A checked body names its member by a source slice
                      (`deprecated::BodyOf`, `32ec449989`), a member that reads nothing
                      shares one empty set (`fb3cf561f6`), a class property read borrows its
                      name (`40ae780496`), and a freed function's parameter type list serves
                      the next method (`PARAM_LISTS`, `c66c8acdf8`): the check 171,693.
                    - [x] A lexer keeps its outer mode inline (`lexer::Modes`, `191fbd9eba`),
                      and a file's modifier lists are one list (`ast::ModifierRuns`,
                      `67edd2b66d`): the check 170,673, 4.26, bound 4.7; `code refs`
                      194,268, 4.85, bound 5.4, and 5.68 at every core, bound 6.3
                      (`f137d9e7c4`).
                    - [x] A class's recorded property types share the signature's names
                      (`ClassSignature::properties` on `Arc<str>`, `ba107330de`), a syntax
                      index reads its rows from the thread's flat walk (`1d5ae2f35d`), and
                      the project walk lists folders with `read_dir` (`e8e3f156d3`): the
                      check 170,196; `code refs` 175,019, 4.37, and 202,296 at every core.
                    - [x] The `code refs` bounds lowered from two runs of the file
                      (`da1b477dcd`): one worker 59.5 and 4.9, every core 74.3 and 5.6, the
                      check's peak 62.2.
                    - [x] The built-in manifests' member types are read once per process:
                      the first `hir_classes` hands its parse to `BuiltIns::build`
                      (`de1b6d9344`): `code refs` 172,475, the check 167,755.
                    - [x] Every enum table reads the built-in components' enums from one
                      process-wide table (`BuiltInEnums`, `aafa7431cf`): `code refs` 170,516,
                      and 192,402 at every core.
                    - [x] A union already interned is found by its members with no list built
                      (`TypeInterner::find_union`, `499b402d6f`): the check 166,544;
                      `code refs` 169,407, and 191,295 at every core.
                    - [x] The peak bounds of 14 and 24 are out of reach of site work; the
                      user's answer to d35 keeps them at their measured figures (§ *Standing
                      decisions*).
                    - [x] A new `code refs` profile (`.agent-tmp/profile-large-code6.txt`).
                    - [x] A file's short names are posted with no list (`7af448bece`), and a
                      lexer's token queue and a parser's lookahead are the thread's
                      (`3d1c495eca`): `code refs` 166,897, 188,787 at every core; the check
                      165,750, 4.14.
                    - [x] An expression table keeps each entry beside its span in one list
                      (`911fd41194`), an index record's type names and the project walk's
                      listings use one list each (`07ecc36a7f`, `786285c740`), and the class
                      layouts' walks reuse their lists (`07e9b69bb2`): the check 164,037.
                    - [x] A file's expression table starts from the lists and maps the last
                      file's table emptied (`PartSpare`, `dcfd6c7faf`, `807036d762`): the
                      check 160,583, 4.01; `code refs` 162,232, 4.05.
                    - [x] A property's name is the signature's shared string from the
                      check's record to the field instructions and the effect slots, and a
                      `Core` secret-return row is shared (`e2a261c625`): the check 154,711,
                      3.86; `code refs` 160,412, 4.01, and 181,763 at every core.
                    - [x] A file's `Uses` sets fill the thread's spare tables and keep one
                      exact copy (`Uses::settle`, `12af9e88f4`): the check 154,089, 3.85;
                      `code refs` 159,590, 3.99, and 181,430 at every core.
                    - [x] A class's member names sit in one string per kind (`NameSet`,
                      `673a5e886e`): the check 152,956, 3.82; `code refs` 158,608, 3.96,
                      and 180,535 at every core.
- [x] `crates/nvs-cli/tests/start_cost.rs:397`: the final bounds of § *Standing decisions*. Run the
  stage's tests once by name, then `bun nv start-cost --code`, and write its figures under `### State`.
  - [x] The bounds are written (`e6845c00d2`), and the figures are under `### State`.

### 10. the changed commands have their feature proofs, and the website says what changed

- [x] `nvs code`'s `about.md` and help say where the index file lives and the line it prints, at the
  paths `bun nv proofs --id 'nvs code'` names. `rule:testing/feature-proofs`.
- [x] Each page `bun nv site --check stale` names after the change, reread and stamped with
  `bun nv site --stamp`.
- [x] `website/src/data/changes.json:1`: `fixed` `nvs code` (the index is kept where the data folder
  cannot be written, and a cold call's memory), `changed` `nvs code outline` (reads one file), `fixed`
  `nvs check` (a whole-program check's memory). `rule:testing/every-change-reaches-the-website`.
- [x] `bun nv proofs --owed --goal lean-front-end`, and every proof it names is written.

### 11. the goal is verified once, and every failure is fixed

- [x] Run the check the pack names for this stage. At a full gate it is `looper verify`, and at a close a build and this goal's tests, by name.
- [x] Only if it is red: fix every failure it names in one pass, never deleting or loosening a test. Then run it once more, and it is green.

## Handoff

### State

Stage 11 is done. The build, `cargo clippy --all-targets -- -D warnings` and
`an_enumeration_of_the_programs_classes_releases_in_proportion_to_its_classes` are green, and
`bun nv close --goal lean-front-end` is green. Its first run named three reds, all fixed in one
pass: a broken rustdoc link in `crates/nvs-hir/src/lenders.rs`, the stale stamps and missing
`changes.json` entry of the three `Core\Program` enumerations, and five stale question entries
and `llms-full.txt`. The goal is closed without the full gate, which runs at a later goal.

Stages 1 to 9 are done, and the final bounds hold (`e6845c00d2`: the check at 3.82 allocations
per token and 56.47 peak bytes per source byte, `code refs` at 3.96 and 54.53 with one worker
and 4.51 and 65.86 at every core; 1.00 parses and loads per file; the workers ratio 1.20).
Stage 10 is done (`d09eb2a292`, `6bf13779c7`, `b5972d144b`), and `bun nv proofs --gate --goal
lean-front-end` is green with nothing owed. The last owed proof was the `implementingWith`
size bench, whose instructions grew with slope 1.25. The cause predates this goal:
`Core\Program::implementing`, `implementingWith` and `constructors` staged every row until one
`ArrayNew`, so the nth constructor's landing block released the n - 1 rows before it. Each now
writes its row into a staged array as it is built (`open_enumerated_array`,
`crates/nvs-ir/src/lower/expr.rs`). The script's releases went from 483, 1,675 and 6,363 to 171,
283 and 507 at 16, 32 and 64 classes. The check's `peak_heap` at 16 to 128 classes went from
1.47 to 10.35 MB to 1.37 to 3.49 MB. The recorded ramp is flat, at 420M to 967M instructions
from 4 to 64 classes. `an_enumeration_of_the_programs_classes_releases_in_proportion_to_its_classes`
(`crates/nvs-ir/src/lower/tests.rs`) pins it.

### Next

1. Nothing in this goal. The full gate of a later goal runs `looper verify` over its work, and
   the tests named below are the ones that may go red there.
2. The nightly 48852666865 (at `e3a5a4e8ea`) was read: each of its seven red jobs was fixed by a
   later commit. The yanked `owned_ttf_parser` by `fefd14707b`, the cost guards' release compile
   error by `ea5665beec`, the request-gate test by `7ff4351194`, macOS `zero_growth` by
   `e459bcad95`, and aarch64 `a_disk_change_grows_nothing` most likely by `6db3e2779e`. The
   next nightly confirms the last one. No nightly has run since, so the acceptance sweep
   lists this run again.
3. Push run 48973092234 (at `a786f45b5d`) was read: every failure it names was fixed by a
   later commit (`e702ede9ac`, `6f322cb87d`, `080b06f0f3`, `79a8ba6243`, `05e85f441c`,
   `b9964b4c58`, `4ae61b79d7`, `9d20a59bd6`, `6db3e2779e`, `79d1b5c4c1`). Its asan job and
   Linux conformance 2/2 stopped in the `nvs-runtime` unit tests with no failure line. The
   next nightly or push run settles that; read it before work on it, and if it stops again,
   run that binary's tests alone under WSL.

Tests that may go red at the full gate, from this session: an `nvs-ir` or `nvs-codegen`
test that pins the IR of `Core\Program::implementing`, `implementingWith` or `constructors` as
one `ArrayNew` with entries (each is now an empty `ArrayNew` and one `ArraySet` per row at an
integer key; no `nvs-ir` lower test named these calls before this session's).

Tests that may go red at the full gate, from the session before: an `nvs-hir` member test that
pins the order of "did you mean" candidates from one class (a class's names are now listed in
sorted order, not a hash set's order), and a test that reads a `ClassMembers` set as a
`FxHashSet<String>` (every test target builds, so none is expected).

Tests that may go red at the full gate, from this session: an `nvs-server` or `nvs-runtime`
test that polls an aborted stream once and expects its error at once (it yields once first,
and the two found were changed), a test that expects a chunk in flight at an abort to be
dropped (it is sent), and an `nvs-types` test that reads a walked output's `Uses` capacity
(it is exact).

Tests that may go red at the full gate, from the session before: an `nvs-lsp` test that counts
a resting heap's blocks or compares a record's rows by pointer with the parse its own
analysis made (a record now shares the cache's equal rows once the server goes quiet;
none is expected).

Tests that may go red at the full gate, from the session before: an `nvs-lsp` test that expects
an edited lent file to become its own entry, or to list itself among a file's readers (it
stays its lender's), and an `nvs-lsp` test that compares a compacted record's name with a
check's `Arc<str>` by pointer (the compact copies each name once).

Tests that may go red at the full gate, from two sessions before: an `nvs-ir` or `nvs-codegen`
test that compares a field or static-property instruction's `field` or `name` with a
`String` (every test target builds, so none is expected), and an `nvs-types` test that
compares a `Core` secret-return row with `(String, Vec<String>)` (the one found was
changed).

Tests that may go red at the full gate, from two sessions before: an `nvs-types` test that pins
a stored record's bytes (the entries and spans are written as the two lists they were,
so none is expected), an `nvs-types` test that reads a part table's capacity or checks
two parts on one thread and compares their maps' iteration order (a part now starts from
the last absorbed part's emptied maps), and an `nvs-hir` `lenders` test that pins the
order `sources` returns (the walk keeps `read_dir`'s order, depth first).

Tests that may go red at the full gate, from three sessions before: an `nvs-syntax` test that
drives a `Parser` after `parse_all` returned and reads its lookahead's room (it is given
back at the end, and a later peek reads the lexer's end again; none is expected), and an
`nvs-lsp` index test that relied on `short_names`' list (the posting order is the same).

Tests that may go red at the full gate, from four sessions before: an `nvs-types` extension test
that loads two different built-in sets in one process and reads the second's enums or
member names (only the first set is shared, as with `BuiltIns`; any other set is read
as before), an `nvs-types` enum test that counts `EnumTable::iter`'s entries for a set
with built-in components (they are listed once, under the table's own entries, as
before), and an `nvs-types` interner test that reads a union through the general index
(unions are kept in their own map; `find` and `intern` read it, and every test target
builds).

Tests that may go red at the full gate, from five sessions before: an `nvs-syntax` index test
whose parent or end ids depended on the tree walk (the flat walk gives the same pre-order,
so none is expected), an `nvs-hir` `lenders` test of a symbolic link or an unreadable
folder (each is skipped as before), a `lenders` or `nvs-cli` test that pins the order
`sources` returns (it is `read_dir`'s order, depth first, as the crate's walk was), and an
`nvs-types` or `nvs-ir` test that compares a `property_types` entry or a
`ClassSignature::properties` key with a `String` (every test target builds).

Tests that may go red at the full gate, from six sessions before: an `nvs-fmt` or `nvs-syntax`
test that reads `Parsed::modifiers` as a `Vec<Vec<WrittenModifier>>` (every test target
builds, so none is expected), an `nvs-syntax` lexer test that relied on popping the outer
mode (it is never popped now; the old stack panicked there), and an `nvs-types` test of a
deprecated, test-only or restricted member that relied on `window` copying its name (the
same tables are read with the same keys).

Tests that may go red at the full gate, from this session: an `nvs-types` test that reads
`SignatureTable::uses` or `member_reads` values as `Uses` (they are `Arc<Uses>`; every
test target builds, so none is expected), an `nvs-ir` test that pins a lowered function's
instruction, block or span list at its exact capacity after the check's passes ran on the
same thread (none was found), and an `nvs-cli` test that reads a temp file's name as
`format!`'s output (the name is the same text).

Tests that may go red at the full gate, from this session: an `nvs-types` test that pins
a method's `inout` or `param_names` list as non-empty for a method with no parameters
(none was found; they were empty before too), an `nvs-types` test that compares two
positional calls' slot lists by pointer across files (short lists are now one per process),
and an `nvs-types` test that relied on a `Live` or `LocalScope` map's iteration order
(`record_locals` sorts by name).

Tests that may go red at the full gate, from the session before: an `nvs-ir` test that builds a
`FrameLabel` with `frame` and `line` or reads them (every test target builds, so none is
expected), an `nvs-ir` lower test that pins a phi's or a release's order where a reused
entry environment iterates in another order (each join and `release_all_locals` sort their
names, so none is expected), and an `nvs-ir` test that compares a `SitePart`'s `file` or
`member` with a `String` (every test target builds).

Tests that may go red at the full gate, from the session before: an `nvs-ir` or `nvs-codegen`
test that compares an IR call's `target`, `ctor`, `method` or `fallback` with a `String`
(every test target builds, so none is expected), and an `nvs-types` test that pins a
record's bytes (the label is not written, so none is expected).

Tests that may go red at the full gate, from two sessions before: an `nvs-ir`, `nvs-codegen`
or `nvs-cli` test that compares `Function::name` with a `String` through `contains` or a
map key (every test target builds, so none is expected), and an `nvs-types` inline-snapshot
test that relied on a row's owner being moved, not copied (the text is the same).

Tests that may go red at the full gate, from this session: a test that reads
`Import::short_name` as a field or a `Marks::sole_bodies` or `overridden_methods` key as a
`String` (every test target builds, so none is expected), an `nvs-lsp` `workspace/symbol`
test of a name outside ASCII (it folds with `to_lowercase`, as before), an `nvs-lsp` record
test whose method declaration's symbol was compared by pointer (it is now the callers'
list's `Arc`), and an `nvs-syntax` or `nvs-fmt` test that relied on a repeated modifier in
a hand-built list (`Modifiers::push` keeps each once; the parser already dropped repeats).

Tests that may go red at the full gate, from the session before: an `nvs-lsp` `surface` test whose
rows relied on a map's order for two declarations of one symbol (they join in the order
written, as before, and `a_symbol_declared_twice_joins_one_row_and_a_second_walk_gives_the_same_rows`
passed), an `nvs-lsp` index test that compacts rows another holder shares (their symbols
keep their room), and an `nvs-hir` member or `resolve` test of a duplicate `use` written
with a leading `\` or a file whose `use` lines follow a class (the member check now reads
the resolver's maps after a run of `use` lines; none is expected).

Tests that may go red at the full gate, from the session before: an `nvs-cli` test that runs a
one-shot check with no store and then reads the session's kept outputs (they are stubs now,
as with a store, so a later check walks the file again), and an `nvs-types` signature test
that pins a class map's capacity (none is expected).

Tests that may go red at the full gate, from the session before: an `nvs-hir` alias test of a
class body with only constants or cases that collide (the pass now returns before its
collision check; that check reports only an alias or an enum, so none is expected), and an
`nvs-ir` mutation test that reads an armed site's label as the frame label's `String` (it is
copied from the shared label, so none is expected).

Tests that may go red at the full gate, from the session before: an `nvs-lsp` test that compares a
`Declaration`'s `symbol` with a `String` (every test target builds, so none is expected), and
an `nvs-hir` hierarchy or member test that calls `collect_links_with` or
`collect_members_with` (each takes the symbol table now; every test target builds). From the
session before: an `nvs-lsp` test that pins an extension set's digest (the same bytes are hashed, so none is expected), and an `nvs-types`
or `nvs-lsp` test of a written `Core` name with another case, such as `core\Arr` (it misses
the table and is built as before, so none is expected). From the session before: an
`nvs-hir` `requires` test that counts the names a walk built (none is expected).

Tests that may go red at the full gate, from the session before: an `nvs-lsp` index test that
reads a postings map's value as a `Vec` (every test target builds, so none is expected),
and an `nvs-lsp` references or attribute-key test whose answer relied on the record walk's
tree (the flat list gives the same nodes in the same order, as
`a_flat_walk_lists_the_trees_nodes_in_order` pins).

Tests that may go red at the full gate, from the session before: an `nvs-lsp` test that builds a
`LookedUp` with `String`s or compares its lists with `String`s (every test target builds,
so none is expected), and an `nvs-hir` autoload test of a braced `namespace` whose name span
has no text (a name under it is now the bare name, not one with a leading `\`). From the
session before that: a test that pins a stored
record's bytes or the format number 12, and a test that reads an `ExprTypeTable` field by
name (the fields are private to `expr_table.rs`, and every test target builds, so none is
expected).

Tests that may go red at the full gate, from this session: an `nvs-lsp` `file_key` test
that compared an ancestor list with `String`s (none was found; every test target builds), and
an `nvs-diagnostics` test that relied on a cloned `Pins` keeping its own map after a
`pin_key` of a path already pinned (it is shared until a change, so none is expected).

Tests that may go red at the full gate, from the session before: a test that pins a `TypeId`'s
number or an interner's length in a check whose set has the built-in components (their
types now sit in a layer under the check's interner, so its own types number after them),
and a test that loads two different built-in sets in one process and counts the second's
allocations (only the first set is shared).

Tests that may go red at the full gate, from this session: an `nvs-lsp` test that compares an
occurrence's `symbol` with a `String` or a `&str` (the build found two, in `tests/index.rs`,
and every test target builds, so none is expected).

Tests that may go red at the full gate, from the session before: an `nvs-syntax` test that pins a
walk's order (each node's children are pushed in the order they were before, so none is
expected), and an `nvs-lsp` test that reads a postings map's value as a `BTreeSet` (every
test target builds, so none is expected).

Tests that may go red at the full gate, from the session before: an `nvs-syntax`, `nvs-lsp`,
`nvs-types` or `nvs-fmt` test that builds a `walk::Node` with a `Vec` of fields, or compares
`node.fields` with a list (every test target builds, so none is expected); an `nvs-types`
deprecation test of a nested enum in an `extend` block (its owner is the extended type, as
before).

Tests that may go red at the full gate, from the session before: an `nvs-types` or `nvs-ir`
test that builds an `ExprInfo::RouteLink` with its fields inline, or a `MethodSig` with
`type_params` or `route_slots` (every test target builds, so none is expected).

Tests that may go red at the full gate, from this session: a test that pins a stored record's
bytes or the format number 11, and an `nvs-syntax` test that reads an index row's `parent`
as an `Option<usize>` (every test target builds, so none is expected).

Tests that may go red at the full gate, from the session before: an `nvs-types` `partial` test
that counts the allocations of a check that keeps outputs (one box per kept output), and an
`nvs-lsp` test that counts a worker's kept outputs or checks after a part (a worker forgets
a part's outputs, and a later check of the file walks it again, as it did before).

From the session before: an `nvs-lsp` or `nvs-cli` test
that compares a `Site`'s path with a `PathBuf` or an occurrence's caller with a `String`
(every test target builds, so none is expected).

From the session before: an `nvs-lsp` test that builds an
`Analysis` or reads its `skipped` list, or pins `keep_green`'s verdict for a part whose
reads were another part's (every test target builds, so none is expected).

From the session before: an `nvs-types` derive test of a
class whose parent is declared twice (the symbol table names the first declaration, and
the old index kept the last; a second declaration is an error, so none is expected); an
`nvs-ir` lower test that builds `EnumTable::default()` and counts its entries (`iter` now
lists `Core`'s enums too).

From the session before: an `nvs-types` attribute or
`test_inherit` test that read an empty entry of a member with no attribute (a missing entry
gives the same answer to every reader, so none is expected); an `nvs-lsp` test that pins a
part's interner length or counts its types (a part's `own_len` is now only its own types); a
`partial` test that reads a kept fold's graph after the cache reused it.

From the session before: an `nvs-lsp` test that pins a
part's recorded reads where the part's own parse cache held fewer files than its plan's
(the part now hashes the plan's rows, so a file it had no parse of is no longer in the
shared read), and a `graph` test that calls `share_signatures` on a shared `&Graph`.

Tests that may go red at the full gate, from the session before that: an `nvs-lsp` test that counts a
worker's checks or walks of a file a cold index's part walked before (its output is now
kept without facts, so a later check walks it again), and a `file_key` or `graph` test whose
recorded read hash covers a class declared in two files (its rows now hash in symbol order,
not file order).

Tests that may go red at the full gate, from this session: an `nvs-ir` test that builds an
`effects::Own` with a `Vec<String>` of callees (every test target builds, so none is
expected).

Tests that may go red at the full gate, from this session: an `nvs-ir` lower test that
pins a phi's or a release's order where a reused environment map iterates in another order
(every join sorts its names, and the warnings comparison test passed, so none is expected).

Tests that may go red at the full gate, from this session: an `nvs-ir` or `nvs-codegen`
test that compares a `SlotCheck::Class`, a `field_classes` entry or a `MethodEntry` with
`String`s (every test target builds, so none is expected).

Tests that may go red at the full gate, from this session: an `nvs-lsp` `locals`, `rename`,
`extract` or `inline` test that builds a `LocalBinding` with a `String` name (every test
target builds, so none is expected), and an `nvs-types` or `nvs-ir` test of an integer
literal with a radix prefix and a `_` (the prefix is cut from the cleaned text, as before).

Tests that may go red at the full gate, from the session before: an `nvs-types` test that pins a
record's bytes after a failed encode on the same thread (the writer's lists are emptied
either way, so none is expected), and an `nvs-lsp` `surface` test that relied on a row's
text buffer keeping its doubling room. Every test target builds. From the session before:
an `nvs-ir` lower or ownership
test whose verdict read a block's instructions after an edit by position in a rebuilt block
(each pass's rewrite keeps the old order, so none is expected). Every test target builds.

Tests that may go red at the full gate, from this session: an `nvs-ir` ownership test of a
move whose release sits first on one path and later on another (`excess_releases` now finds
that pair as two neighbours in the sorted list), and none from the `Args` slice.

Tests that may go red at the full gate, from this session: an `nvs-hir` `requires` test whose
file has a `use` line inside a nested block (the walk reads the top-level statement's map,
as the other passes do), and an `nvs-ir` or `nvs-codegen` test that names an argument list's
type as `Vec<ValueId>` where it is not compared (an `Args` compares equal to a `Vec`). From
the session before: an `nvs-hir` or `nvs-types` test
that hands a pass a `UseMaps` built from other statements than the ones it walks (a
`namespace` line it does not list is split again, so the result holds). From the sessions
before: none from the `Assign` and `Ternary` slice, and a test outside `nvs-syntax` that matches a `MethodCall` or
`PropertyAccess` receiver's `kind`, an `nvs-lsp` test of `each_child_expr`'s order (a
variable receiver is still yielded first), and a parser test that builds a `Binary` by hand.

Tests that may go red at the full gate, from the `ClassTarget` slice: an `nvs-syntax` `visit` test that
counts a static call's or a class constant's children (a written class is no child now), an
`nvs-syntax` parser test that compares a hand-built `StaticCall` with `class: Box::new(..)`
(none was found by the build), and an `nvs-ir` rereads or hand-cut test whose verdict read a
named class as an expression.

Tests that may go red at the full gate, from this session: an `nvs-hir` `use_maps` test that
relied on a target parsed apart from the resolver's import, and a `members` or `signatures`
test of a cyclic hierarchy whose diagnostics counted a repeat visit. From the group before: an
`nvs-types` test that builds a
`MethodCalls` or `MethodSig::type_params` from `String`s, or pins the record format at 10.

Tests that may go red at the full gate: an `nvs-types` test that expects
`SignatureTable::iter` to list a lazy `Core` class only a mark copied in; an `nvs-lsp` test that counts parse cache hits where a
worker found a parse of an older text at the file's id (it now parses the new text); an
`nvs-lsp` `incremental` test that counts the work of a burst where a result read
a file whose rows moved between its send and its read (that result is now sent again); an
`nvs-lsp` test that expects a lender's whole turn to file a lent file that waits on its own
turn; an `nvs-types` or `nvs-cli` test that reads a
cached output's rows, diagnostics or table after a check with a record sink (the cache keeps a
stub with only the counts, stamps and reads); an `nvs-syntax` test that relied on `Lexer`
being cloned by a checkpoint; an `nvs-hir` alias, hierarchy, member or `require`
constant test whose file's `use` maps differ from what the pass built itself (an unbraced
`namespace` between `use` lines, or a `use` after a class); an `nvs-ir` or `nvs-codegen` test that builds an
`Inst::raise_site` or a `SourceConst` from an `nvs_render::Source` (it is an `ir::Site` now);
an `nvs-ir` rereads or hand-cut test, if the `Parts` visitor changed a verdict; an `nvs-ir`
test that compares a `Propagate`
terminator's `frame` with a string, or relies on `Summaries` rounds replacing a summary
rather than growing it; an `nvs-cli` test that reads a session's checked
output, `recorded()` or `kept_record()` after a one-shot run with a store (the record is written
during the walk and the output freed after); an `nvs-lsp` index test that expects an edited lent
file to stay the lender's record, or counts the lender's partial turn after such an edit; an
`nvs-ir` lower test that pins a `Propagate` label as a `String`; an `nvs-hir` `lenders` test or an `nvs-lsp` test that
expects a lender to own, or lend to, a file only an autoloaded file requires, or that pins a
lender's `reads()` to include autoloaded class files; an `nvs-cli` `check` test of a class file
whose lender search relied on that; an `nvs-lsp` test that pins which entry owns a lent file's
record, or counts the analyses of a cold settle; one that counts the parts of a split (at most
128 files a part); one that counts parse cache misses, parses or loads after a survey; one that
counts loads, checks or signature parts per worker part; an `nvs-types` test that reads a
table's recorded lookups from another thread; and an `nvs-ir` lower test that relies on
`forms::run`'s old order of applying the rewrites (every fast one first, then every retarget).
The full gate has not run on stages 3 to 8.

### Backlog

- Stage 7's second item, not built: `analyse_lent` (`crates/nvs-lsp/src/document.rs`) reading a
  reached file's resolved surface and resolving only the entry's own files. On `large_program`
  each file loads once without it, because one lender resolves the whole tree. A tree of several
  programs that each autoload one shared library still resolves the library once per program.
  Building it needs a resolved surface per file that does not depend on the map that reached it,
  and a fixture with several programs over one library to measure it.
- The cost guards' release-allocator soak and the asan hang of nightly 48605834825 are not
  settled: push run 48703480598 passed asan, and its cost guards stopped earlier, at the
  release build `ea5665beec` fixes. The next nightly after a push settles both. If the soak
  times out again, `the_release_allocator_serves_the_corpus_while_cores_rest`
  (`crates/nvs-cli/tests/release_soak.rs:670`) is the test to read.
- The per-part fixed tables of a cold index, built once in the plan and shared through
  `Resolution`: about 0.13 MB of each part on `large_program` is the attribute table, the
  expression table, the enum table and the seeded lists, built again per part. It is a lever
  on the every-core peak, not needed for the bounds. The attribute table borrows the files'
  statements (`AttributeTable<'a>`), so it must own or share its sites first.
- `Uses`' map and the lowering's `Env` have no count to reserve from. Not needed for the
  bounds.
