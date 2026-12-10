`nvs meta --json` prints a description of the whole `Core` library as one JSON object.

The object has these keys: `classes`, `enums`, `exceptions`, `interfaces`, `attributes`,
`directives`, `settable` and `capabilities`. A class has its methods, and each method has its name,
signature, parameters, return type and documentation. `directives` lists every key of `nvs.toml`.
`settable` lists each key a request may change with `Core\Config::set`. `capabilities` lists each
method that needs a capability (a permission in `nvs.toml`), and the capability it needs.

With a file, as in `nvs meta --json cart.nvs`, the command also reads that program. It adds the key
`program` with the classes, enums and type aliases of the program. The documentation of a
declaration is the `///` comment above it. A property can have the modifier `readonly` or `lateinit`
(set after the constructor). In the signature of a property, the modifier comes before the type, as
in `lateinit ?Customer $buyer`. The key `type` of that property is `?Customer`. Each parameter of a
method has a `type` too. The command loads each `.nvsx` extension listed in `nvs.toml`, as
`nvs run` does.

`--json` is required. A method that is not in `capabilities` needs no capability.
