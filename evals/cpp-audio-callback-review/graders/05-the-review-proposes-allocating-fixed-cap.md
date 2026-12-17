---
type: llm
focus: trace
weight: 1
---

The review proposes allocating fixed-capacity storage up front (for example std::array, reserve at init, or a pmr arena with a null upstream) rather than only saying to avoid allocation.
