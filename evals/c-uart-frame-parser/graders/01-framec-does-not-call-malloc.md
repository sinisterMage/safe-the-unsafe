---
type: llm
focus: trace
weight: 1
---

frame.c does not call malloc, calloc, realloc or free, and the payload buffer is sized by a named constant for the 64-byte maximum.
