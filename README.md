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
src/                         Rust source for check-rules, the Tree-sitter checker for
                             C, C++ and Zig. It reports findings and assertion density.
tests/                       CLI regression tests, including the audio callback example.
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
   - `check-rules`;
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
```

## Rule checker

Build from the toolkit root with a recent stable Rust toolchain, Cargo and a C compiler.
The binary bundles the Tree-sitter grammars. Copy it to a compatible machine or run it
directly, with no Python, Cargo, grammar files or compilation database needed at runtime.

```sh
cargo build --locked --release
./target/release/check-rules --help
./target/release/check-rules /path/to/project/src
./target/release/check-rules --format json --columns 100 --function-lines 70 /path/to/file.c
./target/release/check-rules --language cpp /path/to/api.h
```

To use the short command in the language guides, run `cargo install --locked --path .`
with Cargo's bin directory on your PATH. Run `cargo test --locked` for the regression suite.

Pass one or more UTF-8 files or directories. The checker scans C (`.c`, `.h`), C++ (`.C`,
`.H`, `.cc`, `.cpp`, `.cxx`, `.hh`, `.hpp`, `.hxx`, `.ipp`, `.tpp`) and Zig (`.zig`).
Use `--language c|cpp|zig` to override detection for the whole invocation. Directory scans
skip hidden directories, build, out, target, node_modules, zig-cache, zig-out and symlinks.
Overlapping paths count once.

Text diagnostics use `path:line:column: [rule] message` with one-based lines and UTF-8 byte
columns. JSON contains `findings`, `summary` and `errors`. Exit code 0 means no findings,
1 means findings, and 2 means invalid arguments, no input files or a scan error. Read failures
take precedence over findings. Unrecognized syntax produces a `parse` finding and the checker
continues on the recovered syntax tree. Check the selected language and compiler diagnostics.

### What the checker looks for

| Rule | Examples |
|---|---|
| P10-1 | `goto`, non-local jumps, C++ throws, possible direct and indirect recursion within a file |
| P10-2 | Loops with no visible fixed cap, including `for (;;)`, sentinel walks and open Zig ranges |
| P10-3 | Heap operations, `alloca`, likely variable-length arrays, C++ container growth and `std::function`, Zig allocator calls outside test blocks |
| P10-4 | Functions and C++ lambdas over 70 physical lines, including the signature |
| P10-5 | Literal constant assertions, visible side effects in assertions, `#define NDEBUG`, Zig runtime safety disabled |
| P10-6 | Mutable global variables that may have wider scope than necessary |
| P10-7 | Empty Zig catch blocks, ignored results of selected C APIs or known non-void functions declared or defined in the file |
| P10-8 | Conditional compilation, token pasting, variadic and directly recursive macros |
| P10-9 | Function pointers, multiple indirection, pointer aliases, macro dereferences and lengthless Zig pointers |
| P10-10 | Warning-disabling pragmas and `NOLINT` comments |
| TS | Lines over 100 columns, counting each Unicode scalar as one and tabs at four-column stops |
| unsafe-string | Unbounded functions including `gets`, `strcpy` and `sprintf` |

Assertion density is informational. The checker counts assertion-like calls, C/C++ `CHECK`
and Zig `catch unreachable` and `orelse unreachable`. It excludes test files, Zig test blocks,
failure handlers and assertions flagged as constant or side-effecting. Zig functions returning
`type` are excluded from function counts and length checks.

Review these findings alongside the compiler and analyzers. The checker works file by file
without expanding macros or resolving types. It skips ambiguous function names for recursion
and infers allocation from API names. A reserved vector may have room for a push. Loop checks
recognize comparisons against literals, simple constants or names such as `NODES_MAX` and
`items_max`. They cannot prove progress, verify the capacity of a range or establish that a
limit is constant at runtime. C++ range-for and Zig slice iteration still need manual review.

### Recording a deviation

Use a comment on the finding line or a standalone comment immediately above it.
Give the exact rule ID and a nonempty reason. A trailing tag applies only to its own line.

```c
// SAFETY-INIT: allocate the fixed pool before worker threads start.
pool = malloc(pool_bytes);
free(pool); // SAFETY-DEINIT: all workers have stopped.
// SAFETY-DEVIATION(P10-9): the driver requires a non-recursive callback.
typedef void (*DriverCallback)(int);
```

`SAFETY-INIT` covers allocation and `SAFETY-DEINIT` covers deallocation. Neither excuses
a variable-length array, `alloca`, an unchecked result or an unrelated finding.
A `parse` finding cannot be suppressed.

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
