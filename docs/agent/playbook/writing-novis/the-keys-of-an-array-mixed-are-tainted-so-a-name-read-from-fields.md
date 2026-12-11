- **The keys of an `array<mixed>` are tainted, so a name read from `AttributeInfo::fields()` cannot
  go back to `field`, `Core\Arr::contains` or an `array<string>`.** `foreach ($a->fields() as string
  $k => mixed $v)` is `E0851`, and `tainted string $k` then fails at `field($k)`, a sink, and at
  `Core\Arr::contains($allowed, $k)`. Read `$v` from the loop, and compare names with
  `Core\Arr::difference(Core\Arr::keys(...), $allowed)` into an `array<tainted string>`, as
  `docs/examples/core/Reflect-AttributeInfo/fields/03-find-unknown-settings.nvs` does.
  `until: gone crates/nvs-stdlib/src/reflect.rs:AttributeInfo::fields(): array<mixed>`
