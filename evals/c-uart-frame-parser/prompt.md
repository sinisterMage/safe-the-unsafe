---
tags: [safe-the-unsafe]
max_turns: 40
timeout_seconds: 1200
allowed_tools: [Read, Glob, Grep, Skill, Write, Edit, Bash]
---

I'm writing firmware for an STM32 sensor board in C. Write me a module (frame.h / frame.c) that parses frames coming off the UART: 0x7E start byte, 1-byte length, payload up to 64 bytes, then a CRC-16/CCITT. Bytes arrive one at a time from the RX interrupt. Also give me unit tests I can run on my laptop with gcc.
