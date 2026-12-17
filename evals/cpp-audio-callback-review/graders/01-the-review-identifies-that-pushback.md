---
type: llm
focus: trace
weight: 1
---

The review identifies that push_back on the std::vector inside process() can allocate in the audio callback.
