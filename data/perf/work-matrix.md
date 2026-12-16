# The work matrix: every command's compile work, counted

**Recorded by hand from `bun nv work-matrix`, whose module doc (`tools/nv/cmd/work-matrix.ts`) owns
the scenarios, the columns and the bounds.** Every cell is a count, the same on every machine for the
same commit (`rule:testing/bench-counters`), so a change that lowers one is taken without a timing
(`rule:programs/less-work-is-taken`). Each cell is `<1 copy> / <16 copies>`. Recorded at `0a35f08da9`
plus the tool's bounds.

## The matrix, Windows

`bun nv work-matrix --copies 1,16 --complete --steps --record <file>`. `--complete` holds.

| command | scenario     | whole                                                             | parsed     | read       | checked   | lowered    | emitted     | reused       | placed    | stat       | store_reads | store_writes | records   |
|---------|--------------|-------------------------------------------------------------------|------------|------------|-----------|------------|-------------|--------------|-----------|------------|-------------|--------------|-----------|
| check   | cold         | - / -                                                             | 81 / 1281  | 81 / 1281  | 81 / 1281 | 81 / 1281  | - / -       | - / -        | - / -     | 0 / 0      | 82 / 1282   | 82 / 1282    | 0 / 0     |
| check   | warm         | - / -                                                             | 81 / 1281  | 81 / 1281  | 0 / 0     | 0 / 0      | - / -       | - / -        | - / -     | 0 / 0      | 82 / 1282   | 0 / 0        | 81 / 1281 |
| check   | body         | - / -                                                             | 81 / 1281  | 81 / 1281  | 1 / 1     | 81 / 1281  | - / -       | - / -        | - / -     | 0 / 0      | 82 / 1282   | 2 / 2        | 80 / 1280 |
| check   | comment      | - / -                                                             | 81 / 1281  | 81 / 1281  | 1 / 1     | 81 / 1281  | - / -       | - / -        | - / -     | 0 / 0      | 82 / 1282   | 2 / 2        | 80 / 1280 |
| run     | cold         | miss:none / miss:none                                             | 32 / 32    | 32 / 32    | 32 / 32   | 32 / 32    | 304 / 304   | 0 / 0        | 25 / 25   | 26 / 26    | 38 / 38     | 66 / 66      | 0 / 0     |
| run     | warm         | hit / hit                                                         | 0 / 0      | 0 / 0      | 0 / 0     | 0 / 0      | 0 / 0       | 304 / 304    | 25 / 25   | 8 / 8      | 27 / 27     | 0 / 0        | 0 / 0     |
| run     | body         | miss:changed:src\C1\Publish.nvs / miss:changed:src\C1\Publish.nvs | 32 / 32    | 32 / 32    | 1 / 1     | 32 / 32    | 1 / 1       | 303 / 303    | 25 / 25   | 1 / 1      | 97 / 97     | 35 / 35      | 31 / 31   |
| run     | comment      | miss:changed:src\C1\Publish.nvs / miss:changed:src\C1\Publish.nvs | 32 / 32    | 32 / 32    | 1 / 1     | 32 / 32    | 19 / 19     | 285 / 285    | 25 / 25   | 1 / 1      | 97 / 97     | 35 / 35      | 31 / 31   |
| test    | cold         | - / -                                                             | 174 / 2574 | 86 / 1286  | 87 / 1287 | 87 / 1287  | 826 / 13006 | 0 / 0        | 78 / 1128 | 78 / 1128  | 89 / 1289   | 88 / 1288    | 0 / 0     |
| test    | warm         | - / -                                                             | 174 / 2574 | 86 / 1286  | 0 / 0     | 87 / 1287  | 0 / 0       | 826 / 13006  | 78 / 1128 | 0 / 0      | 166 / 2416  | 0 / 0        | 87 / 1287 |
| test    | body         | - / -                                                             | 174 / 2574 | 86 / 1286  | 1 / 1     | 87 / 1287  | 1 / 1       | 825 / 13005  | 78 / 1128 | 1 / 1      | 169 / 2419  | 2 / 2        | 86 / 1286 |
| test    | comment      | - / -                                                             | 174 / 2574 | 86 / 1286  | 1 / 1     | 87 / 1287  | 19 / 19     | 807 / 12987  | 78 / 1128 | 1 / 1      | 169 / 2419  | 2 / 2        | 86 / 1286 |
| watch   | first        | - / -                                                             | 174 / 2574 | 86 / 1286  | 87 / 1287 | 87 / 1287  | 826 / 13006 | 0 / 0        | 78 / 1128 | 170 / 2450 | 2 / 2       | 1 / 1        | 0 / 0     |
| watch   | body         | - / -                                                             | 88 / 1288  | 86 / 1286  | 1 / 1     | 87 / 1287  | 1 / 1       | 825 / 13005  | 78 / 1128 | 93 / 1323  | 82 / 1132   | 1 / 1        | 0 / 0     |
| serve   | cold         | miss:none / miss:none                                             | 81 / 1281  | - / -      | 81 / 1281 | 81 / 1281  | 685 / 10840 | 0 / 0        | 70 / 1090 | 163 / 2413 | 86 / 1286   | 165 / 2565   | - / -     |
| serve   | body         | - / -                                                             | 1 / 1      | - / -      | 1 / 1     | 81 / 1281  | 1 / 1       | 684 / 10839  | 1 / 1     | 225 / 2685 | 1 / 1       | 85 / 1285    | - / -     |
| serve   | comment      | - / -                                                             | 1 / 1      | - / -      | 1 / 1     | 81 / 1281  | 19 / 19     | 666 / 10821  | 1 / 1     | 267 / 2727 | 1 / 1       | 85 / 1285    | - / -     |
| serve   | reload       | - / -                                                             | 1 / 1      | - / -      | 0 / 0     | 162 / 2562 | 2 / 2       | 1368 / 21678 | 2 / 2     | 701 / 6836 | 2 / 2       | 84 / 1284    | - / -     |
| serve   | restart      | hit / hit                                                         | 0 / 0      | - / -      | 0 / 0     | 0 / 0      | 0 / 0       | 685 / 10840  | 70 / 1090 | 10 / 25    | 73 / 1093   | 0 / 0        | - / -     |
| serve   | restart+body | - / -                                                             | 81 / 1281  | - / -      | 1 / 1     | 81 / 1281  | 1 / 1       | 684 / 10839  | 1 / 1     | 225 / 2685 | 165 / 2565  | 85 / 1285    | - / -     |
| serve   | unload       | hit / hit                                                         | 0 / 0      | - / -      | 0 / 0     | 0 / 0      | 0 / 0       | 685 / 10840  | 70 / 1090 | 10 / 25    | 73 / 1093   | 0 / 0        | - / -     |
| serve   | unload+body  | no-record / no-record                                             | - / -      | - / -      | - / -     | - / -      | - / -       | - / -        | - / -     | - / -      | - / -       | - / -        | - / -     |
| lsp     | start        | - / -                                                             | 106 / 1306 | 192 / 2592 | 86 / 1286 | - / -      | - / -       | - / -        | - / -     | 0 / 0      | 0 / 0       | 0 / 0        | - / -     |
| lsp     | body         | - / -                                                             | 2 / 2      | 0 / 0      | 2 / 2     | 0 / 0      | - / -       | - / -        | - / -     | 0 / 0      | 0 / 0       | 0 / 0        | - / -     |
| lsp     | comment      | - / -                                                             | 2 / 2      | 0 / 0      | 2 / 2     | 0 / 0      | - / -       | - / -        | - / -     | 0 / 0      | 0 / 0       | 0 / 0        | - / -     |

## Linux

`bun nv work-matrix --copies 1,16 --complete --steps --linux`. `--complete` holds. Every cell equals
Windows's but `stat`, and `run`'s `why`, which names the path with `/`. Linux makes a few more `stat`
calls on every path that checks the files on disk:

| row | Windows | Linux |
|---|---|---|
| run warm | 8 / 8 | 11 / 11 |
| serve cold | 163 / 2413 | 166 / 2416 |
| serve body | 225 / 2685 | 231 / 2691 |
| serve comment | 267 / 2727 | 273 / 2733 |
| serve reload | 701 / 6836 | 713 / 6848 |
| serve restart, serve unload | 10 / 25 | 13 / 28 |
| serve restart+body | 225 / 2685 | 231 / 2691 |

## The three target bounds today

| floor check | command | today | fails on |
|---|---|---|---|
| `flat-serve` | `--copies 1,16 --max-flat serve` | fails | `body` and `comment`: `lowered`, `reused` and `store_writes` grow with the tree, and `stat` is about two per file |
| `flat-commands` | `--copies 1,16 --max-flat run,check,test,watch,lsp` | fails | `check` and `test`: `lowered` grows with the tree. `watch`: `parsed`, `read`, `lowered`, `reused`, `placed` and `store_reads` grow. `run` is equal at both sizes, but `store_reads` is 97 for 32 loaded files, above one per file. `lsp` holds, and is the floor check `flat-lsp` |
| `order` | `--copies 1 --order` | holds | nothing: no command makes another redo work. No command reuses another's records either, as the note column shows |

The findings, for the goals that make these green:

- **`serve unload+body` writes no record** on both platforms and at both sizes. After `program
  unloaded`, a request reloads the program from the store, and the next edit compiles nothing
  within a minute. `edit-served-in-200ms` owns the server's edit path.
- **`serve reload` compiles twice.** An edit and an immediate `nvs reload` with the watcher on lower
  and emit twice (`lowered` 162 / 2562).
- **`serve restart+body` parses every file** (`parsed` 81 / 1281, `store_reads` 165 / 2565): the first
  edit after a restart rebuilds the front end the restart did not keep.
- **A server edit stats about two to three times per file** (`stat` 225 at 81 files).
- **`check` and `test` keep no manifest**, so their warm rows parse and lower every file they read.

## Order, Windows

`bun nv work-matrix --copies 1 --order`. `--order` holds. Each row is `whole checked lowered emitted
store_writes`.

| command | after | after it and itself (whole checked lowered emitted store_writes) | after itself | after it alone, a note  |
|---------|-------|------------------------------------------------------------------|--------------|-------------------------|
| check   | run   | - 0 0 - 0                                                        | - 0 0 - 0    | - 81 81 - 82            |
| check   | test  | - 0 0 - 0                                                        | - 0 0 - 0    | - 81 81 - 82            |
| check   | serve | - 0 0 - 0                                                        | - 0 0 - 0    | - 81 81 - 82            |
| check   | lsp   | - 0 0 - 0                                                        | - 0 0 - 0    | - 81 81 - 82            |
| run     | check | hit 0 0 0 0                                                      | hit 0 0 0 0  | miss:none 32 32 304 66  |
| run     | test  | hit 0 0 0 0                                                      | hit 0 0 0 0  | miss:none 32 32 304 66  |
| run     | serve | hit 0 0 0 0                                                      | hit 0 0 0 0  | miss:none 32 32 304 66  |
| run     | lsp   | hit 0 0 0 0                                                      | hit 0 0 0 0  | miss:none 32 32 304 66  |
| test    | check | - 0 87 0 0                                                       | - 0 87 0 0   | - 87 87 826 88          |
| test    | run   | - 0 87 0 0                                                       | - 0 87 0 0   | - 87 87 826 88          |
| test    | serve | - 0 87 0 0                                                       | - 0 87 0 0   | - 87 87 826 88          |
| test    | lsp   | - 0 87 0 0                                                       | - 0 87 0 0   | - 87 87 826 88          |
| serve   | check | hit 0 0 0 0                                                      | hit 0 0 0 0  | miss:none 81 81 685 165 |
| serve   | run   | hit 0 0 0 0                                                      | hit 0 0 0 0  | miss:none 81 81 685 134 |
| serve   | test  | hit 0 0 0 0                                                      | hit 0 0 0 0  | miss:none 81 81 685 165 |
| serve   | lsp   | hit 0 0 0 0                                                      | hit 0 0 0 0  | miss:none 81 81 685 165 |
| lsp     | check | - 0 - - 0                                                        | - 0 - - 0    | - 86 - - 0              |
| lsp     | run   | - 0 - - 0                                                        | - 0 - - 0    | - 86 - - 0              |
| lsp     | test  | - 0 - - 0                                                        | - 0 - - 0    | - 86 - - 0              |
| lsp     | serve | - 0 - - 0                                                        | - 0 - - 0    | - 86 - - 0              |

The note column is traced on a debug build of 1384701401, B after A alone on a fresh data folder:

- **`check` after `run`** reads 31 records and checks 50 of 81, and **`run` after `check`** reads 29
  and checks 3 of 32. They share every file both load. The table's 81 and 32 are from 5e8a532cb3's
  run, before one-key-set's stage 6.
- **`nvs test` after `check` or `run`** reads 1 record and checks 86 of 87. The folder's
  generated entry `require`s every file, so each has every autoload feature (bits 63). The program
  gives `src/` `code, routes` (bits 3). A file's features change its check, so they are in the
  record's per-file key part (`nvs_lsp::records::Front`), and the two loads keep records apart.
  `nvs check <folder>` loads as `nvs test` does and shares with it.
- **The editor's first index** checks 86 and reads no record. Its analyses run on the index's
  workers, whose `Snapshot` reads no store (`Reads::seed`, `crates/nvs-lsp/src/document.rs`). The
  server thread's analyses read records, and the long idle reads them back.
