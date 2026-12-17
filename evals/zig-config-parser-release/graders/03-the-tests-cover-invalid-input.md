---
type: llm
focus: trace
weight: 1
---

The tests cover invalid input such as more than 256 keys or a line without '=', and any allocation in tests goes through std.testing.allocator.
