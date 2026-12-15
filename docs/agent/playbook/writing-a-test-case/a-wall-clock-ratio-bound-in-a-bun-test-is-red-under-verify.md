- **A wall-clock ratio bound in a `bun test` file goes red under verify's load.** In
  `wire-followups`' full gate, `against.test.ts` bounded a self compare's check-time ratio to
  0.9..1.1. It read 0.87 while the rest of verify ran beside it, and 1.00 on a quiet machine. Check
  a timing's shape and arithmetic, never its value. See `tools/nv/test/against.test.ts`.
