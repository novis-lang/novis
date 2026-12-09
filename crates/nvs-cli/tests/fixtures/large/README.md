# The large program

One copy of a framework-shaped program, in neutral names: about twenty classes under the autoload
prefix `Shop`, with inheritance, interfaces, generic `Core` types, closures, one route and one
command. A test copies this folder K times as `Shop1` to `ShopK`, replacing every `Shop` with the
copy's name, and writes an entry script that reaches every class through each copy's `Hub` and runs
none of them (`crates/nvs-cli/tests/large/mod.rs`). The tests take K = 20.

Every file is a class of the copy, so a test that edits one file edits one body or one signature
of one copy and nothing else.
