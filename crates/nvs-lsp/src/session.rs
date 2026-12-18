//! What the editor keeps from one analysis to the next: the parse of every
//! file, the checked output of every file's bodies, and the one interner both
//! name their types against.
//!
//! [`Session`] is the handle of the change graph (`crate::graph`). It lives in
//! the document store for as long as the server runs, and every analysis
//! borrows it. A keystroke then parses the file it changed and checks the
//! bodies of that file alone. Every other file is taken from the session, or
//! checked by the index's analysis that owns it.
//!
//! # Decision: a checked output is valid while its recorded reads are
//!
//! A file's bodies are checked again when one of the reads its output
//! recorded moved. The reads are the file's own text and the surface rows
//! (`crate::surface`) of what the file's last check used and failed to find,
//! and of every class above the classes it declares. `crate::file_key` says
//! what each read hashes. The reads are recorded from the uses its stored
//! output listed, so a check records them after the walk. A body-only edit
//! keeps every row, so it checks the edited file's bodies alone. A surface
//! edit checks the files that read the rows it changed. A file added to the
//! graph, a file that left it, a graph row and an attribute move a read of
//! every file, and the settle after them checks each file once. The count of
//! anonymous functions before a file is the one input `nvs_types` checks
//! itself.
//!
//! Two entries whose graphs differ give different reads. So an analysis
//! checks only the bodies of the files it will own: the index's analysis of
//! an entry leaves out every file another entry indexed, and an open
//! document's analysis leaves out every file but the document
//! (`crate::document::analyse_through`). A file left out whose reads moved is
//! not checked and keeps the reads it had, so the next analysis that owns it
//! checks it. A cold settle therefore checks each file once, whatever the
//! number of entries that read it, and a keystroke checks the document's
//! bodies alone.
//!
//! # Decision: a file's first open on the server's thread checks it once
//!
//! The workers check the tree in sessions of their own, freed once the queue
//! empties, and their outputs name types in their own interners, so none of
//! them moves into this session. The first open of a file therefore checks
//! that file alone, the same work at any project size, and a reopen checks
//! nothing, because this session keeps the output. The editor asks for
//! semantic tokens and code lenses right after an open, and both read the
//! checked analysis, so taking the open's diagnostics from the index would
//! save no check. `tests/walk.rs`'s
//! `opening_a_file_of_a_settled_tree_checks_nothing` pins both.
//!
//! A file left out without a current output is missing from the analysis's
//! expressions and diagnostics. Its route rows are built from its class
//! declarations, without walking a body, so a link to one of its methods is
//! checked as `nvs check` checks it (`nvs_types::links`). The open document's
//! other diagnostics that compare the rows of several files, such as two
//! routes on one path, see only the files whose output is current. `nvs
//! check` reports them whole.
//!
//! # Decision: one interner, shared and copied on write
//!
//! A cached output names its types by [`TypeId`](nvs_types::TypeId), so every
//! check runs against the one interner of the session. An [`Analysed`] keeps
//! an [`Arc`](std::sync::Arc) of it, because a reader looks a type up long
//! after the check. A check interns into the session's copy with
//! [`Arc::make_mut`](std::sync::Arc::make_mut), which copies the interner only
//! while a kept analysis still shares it. An id is never renumbered, so every
//! analysis reads its own ids in the copy it holds. It is an `Arc` and not an
//! `Rc` because `nvs serve` keeps a session on its compile threads
//! ([`Session`]'s public methods), and one atomic count per analysis costs the
//! editor nothing it measures.
//!
//! The interner grows with the distinct types the project and its edits
//! produce, and an edit that writes a new literal type adds one. So the
//! session builds a new one once it has twice the types it had at the first
//! settle after it was made. A later settle takes the size again only when
//! the session keeps more signature parts and checked outputs than at the
//! last take, as on a warm start that checks the files it opens one by one. Edits alone keep that size, so
//! a little growth on every compile still reaches the cap. The request that reaches the cap
//! still checks against the current interner. The editor's next idle turn
//! checks every program it analysed into the new one, which is one full
//! settle, far apart, and the session moves to it in one step
//! (`crate::graph`). Under `nvs serve`, which settles after every compile,
//! the cap is twice the interner of the program's first full check, and the
//! compile after the move checks every body again.
//!
//! # What it costs
//!
//! `crate::parse_cache` says what a parse costs. Per file of the tree, the
//! session also keeps its checked output, which is the file's part of the
//! expression table, its diagnostics and its rows, and its recorded reads, 32
//! bytes a read. Measured with the runtime's live-byte counter on the
//! generated tree of `tests/incremental.rs`, twenty programs and a forty-class
//! library (100 files of about 220 bytes of text each), when each output kept
//! one 32-byte key in place of its reads: the session kept about 19 KB a file.
//! A parse is about 10 KB of it, and the checked output, its key and the
//! file's share of the interner are the other 9.5 KB. The reads add 32 bytes
//! per name the file's check used or failed to find and per class it
//! declares, and 64 bytes for its shared inputs and its text. The index
//! entry (`crate::index`) is another 5 KB. All of it grows with a file's
//! text, at roughly 45 times its size for the parse alone. Each part is freed
//! when the file leaves the tree. The interner is bounded by twice its size at
//! its first settle.
//!
//! Per file of each error-free program the editor analysed, the graph also
//! keeps the file's lowered part (`crate::graph`, the copy warnings): its
//! functions' stubs, summaries and warning rows. Encoded, as `nvs check`
//! stores it, a part of the generated large program's 32 files is 3,620 bytes
//! on average and 11,398 at most, before its warning rows; in memory it is
//! larger by the stubs' own allocations. A file read by two entries keeps one
//! part for each. The parts go when the entry leaves the tree, and the long
//! idle frees them with the rest of the graph.
//!
//! Because an analysis checks only the bodies it will own, a session on a
//! worker keeps the checked output of its own parts, and the workers together
//! keep about one copy of the tree's. The live bytes of a settled tree of
//! 972 files are about 228 MB (`crate::workers` gives the rest).
//!
//! The whole server, measured with `bun nv lsp-start` on release builds on
//! Windows and on Linux in WSL. Each figure includes the process's fixed part,
//! so a per-file figure is an upper bound. On six copies of the tree it
//! generates (486 files):
//!
//! - **Compact**, a warm start that analyses nothing: 64.8 MB private on
//!   Windows and 56.3 MB anonymous resident on Linux, about 133 KB and 116 KB
//!   a file. The peak is 136 MB on both.
//! - **Full**, after a cold index that parsed and checked every file: 400.5 MB
//!   private on Windows and 357.7 MB resident on Linux, about 824 KB and 736 KB
//!   a file. The peak is 1185 MB paged on Windows and about 960 MB resident on
//!   Linux, while the workers check.
//!
//! So a warm start peaks at about an eighth of a cold one. On twelve copies
//! (972 files) a cold index holds 687 MB private on Windows and 616 MB
//! resident on Linux, and peaks at 2002 MB and 1812 MB. Two hundred public
//! edits after it grow the server by at most 0.006 MB an edit on Windows and
//! 0.012 MB on Linux after the fiftieth, and its data folder stays at 12.9 MB.
//!
//! The rows of each file and what its check used and failed to find
//! (`crate::file_key`) cost memory for the time they buy. On the same tree,
//! measured with `bun nv lsp-start --copies 12 --cold --edits 5 --kind <kind>`
//! on a build before them and on one after, four runs each: after the cold
//! index, the server held about 460 MB private and peaked at about 900 MB
//! paged before, and about 550 MB and 1015 MB after. That is about 90 MB, or
//! 95 KB a file, which does not grow with edits. Before, five edits to a
//! member, a private constant or a public constant each checked the 972 files
//! again, 4861 files in all, and the server then held 680 to 1000 MB. After,
//! a new member and a private constant check no other file, five edits to a
//! public constant that one file reads check 11, and the server then holds
//! about 500 MB. Five comment edits check no other file on either build.
//!
//! [`Analysed`]: crate::Analysed

/// The handle every caller keeps of the change graph: the parses, the checked
/// outputs, their recorded reads and the interner one server keeps across
/// analyses.
///
/// `nvs serve` keeps one per process under `[opcache] incremental`, made by
/// [`Graph::lean`](crate::graph::Graph::lean) and used through the graph's
/// public methods, so a reload parses the files whose text moved
/// and checks the bodies whose reads moved. Its compile has no file left out.
pub type Session = crate::graph::Graph;
