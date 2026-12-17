# C: quirks and settings

How the ten rules in [SKILL.md](../SKILL.md) apply to C, and the settings that enforce them.
Flags marked [OSSF] come from the OpenSSF Compiler Options Hardening Guide (see Sources in
SKILL.md). Everything here was compiled and run on GCC 16.2.1 and Clang/clang-tidy 23.1.5.

## Contents

1. [Toolchain setup](#1-toolchain-setup)
2. [The rules in C](#2-the-rules-in-c)
3. [C traps the rules don't name](#3-c-traps-the-rules-dont-name)
4. [Verification commands](#4-verification-commands)

## 1. Toolchain setup

### Choose the standard explicitly

GCC 16 defaults to C23 (`__STDC_VERSION__` is `202311L`). Clang 23 defaults to C17 (`201710L`).
If you don't choose, the two compilers build different languages. Use `-std=c23` when every
compiler you target supports it. This file's examples use C23 features: `[[nodiscard]]`,
`constexpr`, `static_assert` without a message, `= {}` and `<stdckdint.h>`. On C17, use the
fallbacks given next to each one.

`-std=c23` is strict ISO C, so POSIX declarations such as `O_CLOEXEC` are hidden unless you
ask for them. Use `-D_XOPEN_SOURCE=700`. It turns on POSIX.1-2008 plus the X/Open (XSI)
functions. Verified on glibc: `-D_POSIX_C_SOURCE=200809L` exposes `O_CLOEXEC` but not
`realpath`, which is XSI, so code that resolves paths fails to compile with it. Use
`-std=gnu23` only if you also want GNU extensions.

### Warnings (rule 10: "the compiler’s most pedantic setting")

```sh
WARN="-Wall -Wextra -Wpedantic -Wformat -Wformat=2 -Wconversion -Wsign-conversion \
  -Wimplicit-fallthrough -Werror=format-security \
  -Werror=implicit -Werror=incompatible-pointer-types -Werror=int-conversion \
  -Wshadow -Wundef -Wvla -Walloca -Wcast-qual -Wstrict-prototypes -Wmissing-prototypes \
  -Wnull-dereference -Wdouble-promotion -Wswitch-enum -Wframe-larger-than=8192"
WARN_GCC="-Wtrampolines -Wbidi-chars=any -Wstack-usage=8192"   # GCC only
```

- The first three lines are [OSSF]'s recommended warnings, including its "for C code treating
  obsolete C constructs as errors" row.
- The rest come from the rules:
  - `-Wundef` catches `#if` on undefined macros (rule 8).
  - `-Wvla` and `-Walloca` ban unbounded stack allocation (rule 3).
  - `-Wframe-larger-than` and GCC's `-Wstack-usage` put a number on each stack frame.
  - `-Wshadow` catches name reuse (rule 6).
  - `-Wswitch-enum` makes every enum value handled explicitly (positive and negative space).
- Clang rejects `-Wstack-usage` ("unknown warning option"), so keep it in the GCC-only set.
- Add `-Werror` in development and CI. [OSSF] says not to ship a blanket `-Werror` in
  *distributed* source, because "this use of `-Werror` creates a dependency on specific
  toolchain vendors and versions".

### Hardening for production builds ([OSSF] TL;DR)

```sh
HARDEN="-O2 -U_FORTIFY_SOURCE -D_FORTIFY_SOURCE=3 -fstrict-flex-arrays=3 \
  -fstack-clash-protection -fstack-protector-strong \
  -fno-delete-null-pointer-checks -fno-strict-overflow -fno-strict-aliasing \
  -ftrivial-auto-var-init=zero -fPIE"
HARDEN_X86_64="-fcf-protection=full -fzero-call-used-regs=used-gpr"
HARDEN_AARCH64="-mbranch-protection=standard -fzero-call-used-regs=used-gpr"
HARDEN_GCC="-fzero-init-padding-bits=all"                    # GCC 15+
LDHARDEN="-pie -Wl,-z,nodlopen -Wl,-z,noexecstack -Wl,-z,relro -Wl,-z,now \
  -Wl,--as-needed -Wl,--no-copy-dt-needed-entries"
```

- The `-D_GLIBCXX_*` and `-D_LIBCPP_*` macros in [OSSF]'s list are C++ only. They're in
  [cpp.md](cpp.md).
- For shared libraries, use `-fPIC -shared` instead of `-fPIE`/`-pie`.
- GCC 14+ also has `-fhardened`. On GCC 16, `gcc --help=hardened` lists what it turns on:
  `_FORTIFY_SOURCE=3`, `_GLIBCXX_ASSERTIONS`, `-ftrivial-auto-var-init=zero`, PIE, full RELRO,
  `-fstack-protector-strong`, `-fstack-clash-protection` and `-fcf-protection=full`. Per
  [OSSF], "Options explicitly specified on the compiler command line always take precedence
  over options implied by `-fhardened`", so a weaker flag later on the command line quietly
  downgrades it.
- `_FORTIFY_SOURCE` needs `-O1` or higher.

### Instrumented test build

```sh
TEST="-O1 -g -fno-omit-frame-pointer -fsanitize=address,undefined -fno-sanitize-recover=all"
```

- Leave `_FORTIFY_SOURCE` out of this build. [OSSF]: "ASan is known to report false negatives
  if combined with `-D_FORTIFY_SOURCE`".
- `-fno-sanitize-recover=all` makes UBSan stop at the first error instead of printing and
  continuing. That matches the crash policy, and a CI log can't scroll past it.
- ThreadSanitizer (`-fsanitize=thread`) can't be combined with ASan. If there are threads, run
  it as a second build.
- For production, [OSSF] notes that only UBSan has a safe minimal mode:
  `-fsanitize-minimal-runtime` (Clang) or `-fsanitize-trap=undefined` (GCC).

### Static analysis (rule 10: "preferably more than one")

- `clang-tidy --config-file=<skill-dir>/assets/clang-tidy-c.yaml <files> -- -std=c23 $WARN`
  - Or `-p build/` with a `compile_commands.json`.
  - The profile maps the rules onto checks: `misc-no-recursion`, `readability-function-size`
    (70 lines), `cert-err33-c` and `bugprone-unused-return-value`,
    `bugprone-assert-side-effect`, `bugprone-easily-swappable-parameters`, and the Clang
    static analyzer (`clang-analyzer-*`).
- `gcc -fanalyzer`: GCC's own path-sensitive analyzer (leaks, double free, use after free,
  NULL dereference). It's a second, independent analyzer.
- `python3 <skill-dir>/scripts/check_rules.py <paths>`: clang-tidy's `goto`, `setjmp`/`longjmp`
  and `malloc` checks only run on C++ (verified: they stay silent on `.c` files). This script
  covers those for C, along with line and function length.
- `misc-no-recursion` sees one translation unit at a time. Recursion across files needs the
  call graph check below.

### Stack bound (rules 1 and 3 together)

GCC can show what P10 promises. `-fstack-usage` writes a `.su` file with each function's frame
size, and `-fcallgraph-info=su` writes a `.ci` call graph labelled with those sizes. With no
recursion and no function pointers the graph is acyclic, so the worst-case stack is the
heaviest path from `main` (or from each thread entry or interrupt handler). Compute it once and
leave a `static_assert` or a test that fails when it grows past your budget.

## 2. The rules in C

### Rule 1: control flow

`goto` is the hardest habit to drop in C, because `goto cleanup` is the idiomatic way to undo
partial initialization. P10 bans it. Split the function along its resources instead, so each
level owns one release:

```c
static int32_t settings_load(struct settings *target, const char *path) {
    ASSERT(target != NULL);
    ASSERT(path != NULL);

    int const fd = open(path, O_RDONLY | O_CLOEXEC);
    if (fd < 0) {
        return SETTINGS_ERROR_OPEN;
    }

    int32_t const result = settings_load_fd(target, fd);
    if (close(fd) != 0) {
        return (result == SETTINGS_OK) ? SETTINGS_ERROR_CLOSE : result;
    }
    return result;
}
```

`settings_load_fd` can return early as often as it likes, because no resource leaks through
it. In an existing codebase that already uses `goto` cleanup everywhere, match it and record
the deviation once (SKILL.md section 5). `setjmp`/`longjmp` have no such excuse: they skip
every cleanup between the two frames.

### Rule 2: bounded loops

Write the bound into the loop header so a tool can see it, and treat falling out of the loop as
the error case:

```c
static int32_t list_count(struct list const *list, uint32_t *count_out) {
    uint32_t handle = list->head;
    for (uint32_t count = 0; count <= NODES_MAX; count++) {
        if (handle == HANDLE_NONE) {
            *count_out = count;
            return LIST_OK;
        }
        ASSERT(handle < NODES_MAX);
        handle = list->nodes[handle].next;
    }
    return LIST_ERROR_CYCLE; // More links than nodes: the list is corrupt (a cycle).
}
```

The list stores array indexes (*handles*) rather than pointers. This follows rule 9, and it
lets the assertion check every link. `ASSERT` is the always-on macro from rule 5 below, not
`<assert.h>`.

### Rule 3: no allocation after init

- Size everything from named limits and allocate it once: `static` arrays, or a single block
  obtained at startup and split into fixed pools with an index free list.
- Mark each allowed allocation site with `// SAFETY-INIT: <why>`. `check_rules.py` flags
  `malloc`/`calloc`/`realloc`/`aligned_alloc`/`free` sites without that tag (or a
  `SAFETY-DEVIATION` tag), so every allocation in the codebase has been looked at.
- libc functions that allocate behind your back are allocation sites too. Keep them out of
  post-init code: `strdup`/`strndup`, `asprintf`, `getline`/`getdelim`, `realpath` with a NULL
  buffer, and stdio streams (`fopen`/`fdopen` allocate the `FILE` and its buffer). Use file
  descriptors with your own buffers, and `snprintf` into a fixed buffer.
- No VLAs and no `alloca` (`-Wvla -Walloca`). Both make the stack size depend on data.
- `realloc(p, 0)` is undefined behaviour as of C23. Avoid `realloc` entirely after init.

### Rule 5: assertions that survive release builds

`<assert.h>` `assert` disappears when `NDEBUG` is defined, and many build systems define
`NDEBUG` for release by default. Verified: with `-DNDEBUG`, `assert(x == 1)` on `x == 0` does
nothing and the program carries on. Define your own macros that are always on. Use the one
that matches the project's failure policy:

```c
// Crash policy (TigerStyle).
[[noreturn]] void assert_fail(char const *condition, char const *file, int line);
#define ASSERT(condition) \
    ((condition) ? (void)0 : assert_fail(#condition, __FILE__, __LINE__))

// Recover policy (P10 rule 5, modelled on its c_assert).
bool assert_report(char const *condition, char const *file, int line); // Logs, returns false.
#define CHECK(condition) ((condition) ? true : assert_report(#condition, __FILE__, __LINE__))
// Usage: if (!CHECK(index < count)) { return ERROR_INTERNAL; }
```

- Both macros are single expressions, which rule 8 requires ("All macros must expand into
  complete syntactic units").
- `#condition` turns the condition into a string. That's not token pasting (`##`), which rule
  8 bans. P10's own `c_assert` uses `#e`.
- `assert_fail` should write with `write(2, …)` and then `abort()`. It must not allocate or
  call back into code that might assert.
- On C17, use `_Noreturn` instead of `[[noreturn]]`, and include `<stdbool.h>`.
- Compile-time assertions: `static_assert(sizeof(struct wire_header) == 16);` (C23). On C11/C17
  use `_Static_assert(expr, "message")`. Use them for every limit relationship and every
  on-wire or on-disk layout.
- The clang-tidy profile runs `bugprone-assert-side-effect` on `assert`, `ASSERT` and `CHECK`.

### Rule 6: scope

Declare at first use (C99+), inside the `for` header where possible, and `const` by default.
Give file-local functions and data `static` (internal linkage). Mutable globals should be rare;
pass a context struct instead.

### Rule 7: return values and parameters

- Mark your fallible functions `[[nodiscard]]` (C23). **GCC trap:** the older
  `__attribute__((warn_unused_result))` cannot be silenced with `(void)` on GCC. Verified on GCC
  16: `(void)legacy(1);` still warns. P10's `(void)` escape hatch therefore only works with
  `[[nodiscard]]`. Clang accepts `(void)` for both.
- Results that commonly go unchecked in C:
  - `close`/`fclose`: write errors can first appear at close.
  - `snprintf`: returns the length it *would* have written, so `>= size` means it truncated.
  - `read`/`write`: short counts are normal, not errors.
  - `strtol` and its relatives: check `errno`, the end pointer and the range.
  - `pthread_*`: errors are returned, not set in `errno`.
- P10's own warning about the standard library: "Standard libraries famously violate this rule
  with potentially grave consequences. See, for instance, what happens if you accidentally
  execute strlen(0)". Assert the preconditions of libc calls yourself.
- Parameter checks: assert pointer arguments non-NULL and indexes in range at the top of each
  function. When the caller is untrusted (a public API), validate and return an error instead.

### Rule 8: preprocessor

- Constants go in C23 `constexpr uint32_t peers_max = 64;` or, on C17, in an enum
  (`enum { peers_max = 64 };`). Not in `#define`.
- Function-like macros only where a function can't do the job: `ASSERT` needs `#condition`,
  `__FILE__` and `__LINE__`.
- No `##`, no variadic macros (`...`/`__VA_ARGS__`), no macros that expand to other macro
  definitions, and no macros that hide a dereference (rule 9).
- Keep `#if`/`#ifdef` to platform shims in one file. Mark each one with a `SAFETY-DEVIATION`
  comment that gives the reason, as P10 asks.

### Rule 9: pointers

- One level of dereference. A parameter like `struct foo **out` becomes a returned struct, an
  index, or a `struct foo *target` that the caller owns.
- No pointer typedefs (`typedef struct node *node_ref;` hides a dereference).
- No function pointers. Use a `switch` on an enum. For unavoidable callbacks (`qsort`,
  `pthread_create`, signal handlers, plugin ABIs), add a `SAFETY-DEVIATION(P10-9)` tag and keep
  the callback a non-recursive leaf. For small fixed arrays, a hand-written insertion sort is
  often simpler than the `qsort` deviation.
- Use `restrict` only when you can state why the pointers can't alias. Writing through aliased
  `restrict` pointers is undefined behaviour.

## 3. C traps the rules don't name

- **Integer promotion.** `uint8_t + uint8_t` is an `int`, and so is `uint16_t * uint16_t`. That
  product can overflow a signed int, which is undefined behaviour. `-Wconversion
  -Wsign-conversion` show where. Do arithmetic in one explicitly sized type (TigerStyle's
  "explicitly-sized types") and convert at the edges.
- **Overflow.** Signed overflow is undefined. Unsigned overflow wraps silently. Both are bugs
  unless you meant them. C23's `<stdckdint.h>` provides `ckd_add`/`ckd_sub`/`ckd_mul`, which
  return `true` on overflow. Verified on both compilers in `-std=c23`. On C17, use
  `__builtin_add_overflow` and its relatives.
- **`size_t` vs `uint32_t`.** Library APIs use `size_t`. Keep your own counts in fixed-width
  types and convert through one checked helper that asserts the value fits.
- **Strings.**
  - Never use `gets`, `strcpy`, `strcat`, `sprintf` or `vsprintf`. `check_rules.py` flags
    them.
  - `strncpy` doesn't NUL-terminate when it truncates.
  - Internally, prefer `(pointer, length)` pairs to NUL-terminated strings, so every access
    has a bound you can assert.
- **Overlapping copies.** `memcpy` with overlapping ranges is undefined. Use `memmove` when you
  can't prove they don't overlap.
- **Type punning.** Reading an object through a pointer to an unrelated type breaks
  strict-aliasing rules. Copy the bytes with `memcpy` instead; compilers optimize it away.
  `-fno-strict-aliasing` in production is a backstop, not permission.
- **Uninitialized memory and buffer bleeds.**
  - `-ftrivial-auto-var-init=zero` and `-fzero-init-padding-bits=all` reduce the damage.
  - [OSSF] warns that `{0}` doesn't reliably clear a union: "in GCC 14 and below, this cleared
    a union, but in GCC 15 it does not". Use `= {}` (C23) or `memset`.
  - Before a struct crosses a trust boundary, `memset` it to zero and then set the fields. Or
    better, serialize it field by field into a byte buffer, so padding and host byte order
    never reach the wire or the disk.
- **Flexible arrays.** Use `type data[];`, never a trailing `[1]` or `[0]`.
  `-fstrict-flex-arrays=3` treats only `[]` as flexible. The older forms become ordinary
  fixed-size arrays, so fortify and the bounds sanitizer check them.
- **Threads.** Data races are undefined behaviour. TigerStyle's "run at its own pace" advice
  usually means one thread with an event loop and bounded batches. If you need threads, run the
  TSan build.

## 4. Verification commands

```sh
SKILL=<skill-dir>   # The directory that holds this skill's SKILL.md.

# 1. Zero warnings under both compilers (development: add -Werror).
POSIX="-D_XOPEN_SOURCE=700"   # If the code uses POSIX/XSI APIs (open, realpath, ...).
gcc   -std=c23 $POSIX $WARN $WARN_GCC $HARDEN -c src/*.c
clang -std=c23 $POSIX $WARN $HARDEN -c src/*.c

# 2. Static analyzers.
clang-tidy --config-file=$SKILL/assets/clang-tidy-c.yaml src/*.c -- -std=c23 $WARN
gcc -std=c23 -fanalyzer -c src/*.c
python3 $SKILL/scripts/check_rules.py src/

# 3. Stack bound.
gcc -std=c23 -O2 -fstack-usage -fcallgraph-info=su -c src/*.c   # Writes *.su and *.ci.

# 4. Tests under ASan + UBSan (and TSan separately if threaded).
clang -std=c23 $WARN $TEST src/*.c tests/*.c -o build/tests && ./build/tests

# 5. Fuzz each parser of untrusted input (libFuzzer, Clang).
clang -std=c23 -g -O1 -fsanitize=fuzzer,address,undefined fuzz/parse_fuzz.c src/parse.c \
  -o build/parse_fuzz && ./build/parse_fuzz -max_total_time=60 corpus/
```

A fuzz target is `int LLVMFuzzerTestOneInput(uint8_t const *data, size_t size)`. Call the
parser on `data`, assert its postconditions, and return 0. If the parser can fail, it must
return an error for bad input, never crash. A crash means a bug.
