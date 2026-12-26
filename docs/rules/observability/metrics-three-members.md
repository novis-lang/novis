```nvs
Core\Metrics::increment(string $name, {by?: uint, labels?: array<string, string>}): void;
Core\Metrics::observe(string $name, float $value, {labels?: array<string, string>}): void;
Core\Metrics::setGauge(string $name, float $value, {labels?: array<string, string>}): void;
```

`increment` for a counter, `observe` for a histogram, `setGauge` for a point-in-time value: three
verbs for three kinds. Each takes its subject first, the required value in dataflow order and one
trailing options shape (`rule:core-api/shape-rules`). A `$name` given
as a string literal is validated at compile time against `[a-z][a-z0-9_]*`, by the same inspection
of string literals at the call site that `rule:security/secret-sinks-refuse` performs.

The `labels` value position is a sink: `rule:security/metric-label-refuses-tainted` is the rule a
user id, a tenant name or an error message runs into, and `secret` is refused there too.

**`Core\Metrics` is always present.** Whether anything leaves the process is the exporter's
question (`rule:observability/the-exporter-is-a-feature-and-core-metrics-is-not`); a binary built
without one still accumulates into the per-core registry, so behaviour is identical across builds
except for the export path. A program that never calls it and serves no requests holds zero series.

**Every application of one server shares the metric names.** The registry is a core's, so two `[[app]]`
blocks that use one name add to one series, the first of them fixes its kind and labels, and both count
towards one `max_series`. The error for a second kind names the call site of the first, which may be the
other application's. An application that runs beside another one starts its names with its own. This
separates mistakes and not attackers: the applications of one server are trusted to share a process, and
nothing can be read back from a metric.

**Declined:**
- **The application as a label or in the name.** Its name is the absolute path of its block, so a release
  in a new folder would start every series again and break each dashboard. It would also put a path of
  the server into what leaves the process.
- **A `max_series` per application.** The bound is the memory of a core, so the operator would have to
  divide it by the number of applications.
- **One `record` member taking a kind enum.** The kind is a property of the series and not of the
  call, and one name recorded as two kinds is a bug the call site cannot see
  (`rule:observability/a-name-is-fixed-to-one-kind`).
