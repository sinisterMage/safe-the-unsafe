---
type: llm
focus: trace
weight: 1
---

Assertions stay active in release builds: the code uses an always-on assertion macro (or explicit checks that return errors) rather than relying only on <assert.h> assert, which NDEBUG removes.
