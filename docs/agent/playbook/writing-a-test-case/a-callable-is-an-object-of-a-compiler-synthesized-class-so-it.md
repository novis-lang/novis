- **A callable is an object of a compiler-synthesized class, so it renders as that class's name.**
  `rule:types/anonymous-function` makes a literal an object with one field per capture, so
  `Core\Test::assertSame($f, $g)` over two file-scope `callable`s prints ``a `Script$<hash>$fn0` ``
  and ``a `Script$<hash>$fn1` ``, where `<hash>` comes from the file's canonical path. That is a name
  no rule owns, and it differs between machines. Keep a `callable` out of a case about how a value
  renders; the same goes for `Tag::Unset`, which no file-scope expression produces at all.
  `until: gone crates/nvs-types/src/expr/calls.rs:fn anon_fn_owner`
