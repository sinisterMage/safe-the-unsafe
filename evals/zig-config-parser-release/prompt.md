---
tags: [safe-the-unsafe]
max_turns: 40
timeout_seconds: 1200
allowed_tools: [Read, Glob, Grep, Skill, Write, Edit, Bash]
---

write a zig module that parses a simple `key = value` config file (lines starting with # are comments, at most 256 keys) into something I can look keys up in, plus tests. we're on zig 0.17.1 and the program that uses it ships as a release build.
