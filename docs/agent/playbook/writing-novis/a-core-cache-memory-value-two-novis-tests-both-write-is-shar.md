- **A `Core\Cache::memory()` value two Novis tests both write is shared and can change under either,
  because `nvs test` runs tests in parallel in one process.** Two tests on the same `at:` day each
  wrote one daily key, and one test's key changed between two calls. Give each test that writes
  a cache entry its own key or day. `Core\Test::request` also sends no client address unless its
  `clientIp` option names one: `Core\Request::clientIp()` is `null` in it. See
  `crates/nvs-stdlib/src/cache.rs`, `memory_put`.
  `until: gone crates/nvs-stdlib/src/cache.rs:fn memory_put(`
