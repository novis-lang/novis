At load the host reads an extension's manifest — its declared class, its `static` methods and `const`
members — and registers the class into a layer of the compiler's signature table that the loaded set
writes. There is no function- or constant-shaped registration: an extension follows the same
class-only shape `rule:classes/no-free-functions-or-constants` requires of user code, and it may not
register under `Core\` (`rule:core-api/core-means-always-present`).

The registered methods carry the manifest's qualifier declarations in the same signature fields a
`Core` member's carry, so the call site is checked by the same code with no extension-specific branch
(`rule:security/extension-manifest-only-tightens`). `nvs check`, `nvs test` and the language server
read the manifests of the resolved configuration's set and never instantiate a component.

Consequently `nvs check` type-checks a call into an extension at compile time, and codegen emits a
**direct call** of one runtime helper, with the export's `Class::method` name in its first slot and
the arguments after it, rather than a dynamic dispatch. The host finds the export by that name and
converts the arguments by `rule:packaging/a-value-crosses-as-its-wit-type`'s table. What one helper
costs beside a trampoline per export is that lookup of the name on every call.

The typed call is why the loaded extension set is a codegen input: a unit compiled against one set
names exports another set may not declare, so the set is part of every compiled unit's key and a
changed set is an ordinary cache miss (`rule:config/the-extension-set-is-in-every-unit-key`).

**A call reaches a component with the signature its unit was compiled against.** Compiled code reads
the result by its compiled type and tests nothing, so an answer of another component would be memory
of the wrong type. Under `nvs serve` a unit that calls an extension keeps the set it was typed
against, and so does every context that runs its code. A request's first call takes the serving
configuration's set where each file of the unit's set is unchanged in it, so new `grants` and
`memory` reach a unit that a reload kept. Otherwise it takes the unit's own set.

- **Memory:** a replaced set stays while a unit compiled against it, or a request on that unit, does.
  It is at most one set per loaded unit and per request in flight, never one per reload.
- **Declined: a tag test at each call.** It would cost every call a check, and a request on the old
  unit would fail where the old component can still answer.

**On disk.** The checker layer is: `nvs_types::ext_lib` seeds a set's manifests into the
signature table and `nvs_hir::resolve_file_with_extensions` declares their classes
(`crates/nvs-types/tests/extensions.rs`). `nvs check` and `nvs run` read the configuration's set with
`nvs_ext::load::read_manifests` and type a program against it
(`tests/conformance/reject/an-extension-call-with-a-wrong-argument-type-does-not-compile.nvst`),
`nvs serve` types its programs against the set it loaded, and `nvs test` types a suite against
the set and hosts it while the suite runs (`crates/nvs-cli/tests/test_command.rs`). The language
server types a document against the set its directory's `nvs.toml` pins, and completes and hovers
an extension class's members from its manifest (`crates/nvs-lsp/tests/extensions.rs`). `nvs_ir`
lowers a call into an extension to one `InstKind::ExtensionCall` naming the export (`crates/nvs-ir/src/lower/tests.rs`).
Codegen emits it as a direct call of one runtime helper with the export named in its first slot
(`nvs_runtime::extension`), and `nvs run` hosts it
(`tests/conformance/ext/an-extension-call-crosses-every-row-of-the-value-table.nvst`). So does
`nvs serve`, keeping one request's instances in its request tree until the request ends
(`crates/nvs-cli/tests/live_config.rs`).
