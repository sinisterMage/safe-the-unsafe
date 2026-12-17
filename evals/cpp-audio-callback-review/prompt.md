---
tags: [safe-the-unsafe]
max_turns: 40
timeout_seconds: 1200
allowed_tools: [Read, Glob, Grep, Skill, Write, Edit, Bash]
---

Can you review audio_engine.cpp for safety problems? process() runs in the real-time audio callback (48 kHz, 128-sample buffers), so it must never block or allocate.

Input files: audio_engine.cpp
