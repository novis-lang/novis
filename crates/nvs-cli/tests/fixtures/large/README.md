# The large program

One copy of a framework-shaped program, in neutral names: about twenty classes under the autoload
prefix `Shop`, with inheritance, interfaces, generic `Core` types, closures, one route and one
command. A test copies this folder K times as `Shop1` to `ShopK`, replacing every `Shop` with the
copy's name, and writes an entry script that reaches every class through each copy's `Hub` and runs
none of them (`crates/nvs-cli/tests/large/mod.rs`). The tests take K = 20.

Each class also names its counterpart in the next copy, in the return type of one method nothing
calls, as `Onward\<Class>`. The copier replaces `Onward` with the next copy's name,
and the last copy names the first. So one file of any copy reaches the whole program, as a file of a
real tree reaches far, and a count of what a command loads shows the cost of that reach.

Every file is a class of the copy, so a test that edits one file edits one body or one signature
of one copy and nothing else.
