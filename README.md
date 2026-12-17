# Safe the Unsafe

An agent toolkit for building software in memory-unsafe languages (C, C++ and Zig) with the
discipline of NASA/JPL's **Power of Ten** rules and TigerBeetle's **TigerStyle**.

> [!IMPORTANT]
> **If you can write your app in Rust or anything memory safe, do it rather than use this.**
>
> This toolkit reduces the damage memory-unsafe languages can do. It doesn't remove it. Use it
> when C, C++ or Zig is the right call or the only one: an existing codebase, a target with no
> memory-safe toolchain, a C ABI boundary, firmware, a kernel module.

## What's inside

```
SKILL.md                     The skill: the language check, design decisions, the ten rules
                             (with TigerStyle merged in), deviations, existing codebases, and
                             the "done means verified" checklist.
references/c.md              C traps and settings: flags, assert vs NDEBUG, goto-free cleanup,
                             hidden libc allocation, nodiscard vs warn_unused_result, stack bounds.
references/cpp.md            C++ traps and settings: hidden allocation (exceptions,
                             std::function), pmr arenas that can't grow, hardened standard
                             libraries, lifetime traps.
references/zig.md            Zig traps and settings: build modes vs safety, assert in
                             the fast mode, allocators, StaticAllocator, pointer kinds, std
                             version churn.
assets/clang-tidy-c.yaml     clang-tidy profiles that map the rules onto real checks.
assets/clang-tidy-cpp.yaml
scripts/check_rules.py       Finds what compilers and clang-tidy miss: function and line
                             length, goto/setjmp in C, allocation sites, Zig function
                             pointers, `catch {}`, disabled runtime safety, macro abuse, direct
                             recursion. Also reports assertion density.
evals/                       Test prompts for checking the skill changes an agent's output.
```

## How an agent uses it

1. **Checks the language choice.** For a new project with no reason to be unsafe, it says once
   that a memory-safe language would be better, then follows the user's decision.
2. **Loads the language file** for C, C++ or Zig.
3. **Decides before writing:** a named limit for everything, a memory budget allocated at
   startup, a crash-or-recover policy for failed assertions, and the line between operating
   errors and programmer errors.
4. **Writes code under the ten rules:**
   - simple control flow and no recursion;
   - bounded loops;
   - no allocation after init;
   - functions of 70 lines or fewer;
   - two or more meaningful assertions per function on average;
   - smallest scope;
   - every result checked;
   - a minimal preprocessor;
   - restricted pointers;
   - zero warnings and static analysis.
5. **Records deviations** with a greppable `SAFETY-DEVIATION(<rule>): <reason>` comment
   instead of breaking a rule silently.
6. **Verifies before claiming done:**
   - a clean build at maximum warnings;
   - clang-tidy and `gcc -fanalyzer`;
   - `check_rules.py`;
   - sanitizer runs (or Zig `debug` and `safe` runs with the testing allocator);
   - negative-space tests;
   - fuzzing;
   - an honest report of anything it didn't run.

## Install

**Claude Code:** put the folder (or a symlink to it) where Claude Code looks for skills:

```sh
ln -s "$PWD" ~/.claude/skills/safe-the-unsafe            # Every project.
ln -s "$PWD" /path/to/project/.claude/skills/safe-the-unsafe   # One project.
```

**Other agents:** `SKILL.md` is plain Markdown with relative links. Point your agent's
instructions file (for example `AGENTS.md`) at it: "Before writing C, C++ or Zig, read and
follow `<path>/SKILL.md`."

## Using the tools without an agent

```sh
clang-tidy --config-file=assets/clang-tidy-c.yaml   src/*.c   -- -std=c23
clang-tidy --config-file=assets/clang-tidy-cpp.yaml src/*.cpp -- -std=c++23
python3 scripts/check_rules.py src/
```

`check_rules.py` needs only Python 3. It exits 1 if it finds anything. It accepts a finding
when the line, or the line above it, carries a `SAFETY-DEVIATION(...)` tag. Init-time
allocations take a `SAFETY-INIT` tag, and shutdown-time frees take `SAFETY-DEINIT`.

## Sources

The rules quote their sources word for word. Nothing is paraphrased from memory.

- Gerard J. Holzmann, [*The Power of Ten – Rules for Developing Safety Critical
  Code*](https://spinroot.com/gerard/pdf/P10.pdf), NASA/JPL Laboratory for Reliable Software.
  Retrieved 2026-12-10 (SHA-256 `2217f41d…5f54`).
- TigerBeetle, [*TigerStyle*](https://github.com/tigerbeetle/tigerbeetle/blob/ba8d4b347cbb29057fd52243d2909b7a830f9336/docs/TIGER_STYLE.md),
  at commit `ba8d4b3` (2026-07-16). Apache-2.0. Excerpts are quoted with attribution.
- OpenSSF Best Practices WG, [*Compiler Options Hardening Guide for C and
  C++*](https://github.com/ossf/wg-best-practices-os-developers/blob/816cacb72970b8ea9d02eaa42b1478d00fdd90e2/docs/Compiler-Hardening-Guides/Compiler-Options-Hardening-Guide-for-C-and-C%2B%2B.md),
  at commit `816cacb` (2026-11-21). CC BY 4.0.
- The Zig Language Reference shipped with Zig 0.17.1.

Every compiler flag, clang-tidy check and runtime behaviour the toolkit describes was checked on
GCC 16.2.1, Clang/clang-tidy 23.1.5 and Zig 0.17.1 (x86_64 Linux). Toolchains move on, so the
skill tells agents to check the installed versions before relying on a detail.
