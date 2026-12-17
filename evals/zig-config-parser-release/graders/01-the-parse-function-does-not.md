---
type: llm
focus: trace
weight: 1
---

The parse function does not allocate per key or per line: it writes into fixed storage sized by a named constant for the 256-key limit (or allocates once up front).
