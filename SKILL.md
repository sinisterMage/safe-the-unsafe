---
name: safe-the-unsafe
description: Safety discipline for writing, changing or reviewing code in memory-unsafe languages (C, C++ and Zig), built on NASA/JPL's Power of Ten rules and TigerBeetle's TigerStyle, quoted from the original documents. Use it whenever you are about to create or edit .c, .h, .cpp, .cc, .hpp or .zig files, start a new C, C++ or Zig project, add code to firmware, a kernel module, a driver, a parser, a network protocol, a database, an emulator or a game engine written in one of those languages, set up compiler warnings, hardening flags, sanitizers or static analysis for native code, or review native code for memory safety. Use it even when the user never says "safety". It also checks the language choice first. If the job could be done in Rust or another memory-safe language, say so before writing unsafe code.
---

# Safe the Unsafe

C, C++ and Zig do not stop you from reading freed memory, writing past a buffer, or
overflowing an integer into a security hole. This skill gives you a discipline to make up for
that. It is not a lint list. It is a small set of rules that make a program **analyzable**:
bounded loops, no recursion, no allocation after startup, dense assertions, maximum warnings
and static analysis. Together these let tools and reviewers show that the program stays inside
its limits.

The rules come from two documents. Every passage quoted from them is copied word for word
and marked with its source. Everything else is this skill's guidance on applying them.

- **[P10]**: Gerard J. Holzmann, *The Power of Ten – Rules for Developing Safety Critical Code*,
  NASA/JPL Laboratory for Reliable Software.
- **[TS]**: TigerBeetle, *TigerStyle* (`docs/TIGER_STYLE.md`).

Full citations and the exact versions used are in [Sources](#sources).

## 0. First: should this be unsafe code at all?

> If you can write your app in Rust or anything memory safe, do it rather than use this.

Before you write **new** C, C++ or Zig, check whether a memory-safe language would do the job.
It's fine to stay in an unsafe language when one of these holds:

- You are changing an existing C/C++/Zig codebase. Don't propose a rewrite for a feature or a
  fix.
- The target has no mature memory-safe toolchain (some microcontrollers, DSPs, niche
  architectures).
- The code must be C ABI glue, a kernel module, a bootloader, or something else whose
  constraints are fixed by the host.
- The user has already chosen the language and given a reason, or plainly states the choice.

If none of these applies and the user is starting something new, say once, briefly, that a
memory-safe language would remove whole classes of bugs this skill can only reduce. Then ask
whether to continue. If they continue, write down the reason (for example in a short
*Why C?* note in the README) and don't bring it up again. For edits to an existing codebase, skip this step
and apply the rules.

## 1. Load the language file

Read the file for each language you will touch. Each one maps the rules below onto that
language's traps and gives tested compiler, analyzer and sanitizer settings.

| Language | File | Also use |
|---|---|---|
| C | [references/c.md](references/c.md) | [assets/clang-tidy-c.yaml](assets/clang-tidy-c.yaml), [check-rules](README.md#rule-checker) |
| C++ | [references/cpp.md](references/cpp.md) | [assets/clang-tidy-cpp.yaml](assets/clang-tidy-cpp.yaml), [check-rules](README.md#rule-checker) |
| Zig | [references/zig.md](references/zig.md) | [check-rules](README.md#rule-checker) |

Build the checker once with `cargo build --locked --release --manifest-path <skill-dir>/Cargo.toml`.
Use `<skill-dir>/target/release/check-rules` wherever the guides say `check-rules`, or install it
as described in the [README](README.md#rule-checker).

For mixed projects (Zig calling C, C++ with a C API), load both files. The boundary between
them is where the bugs are.

## 2. Decide before you write

[TS]: "An hour or day of design is worth weeks or months in production". The rules below are
much easier to follow when these decisions come first, so settle them before the first
function:

1. **Limits.** Give every loop, queue, buffer, input size, connection count, retry count and
   nesting depth a named constant maximum, such as `request_size_max` or `peers_max`. [TS]:
   "Put a limit on everything because, in reality, this is what we expect—everything has a
   limit." An input with no natural bound gets a bound: reject inputs above it.
2. **Memory budget.** Derive the memory you need from the limits, allocate it at startup, and
   know the total. That is what makes rule 3 possible.
3. **Assertion-failure policy.** Choose crash or recover (see rule 5) and write it down.
4. **The error boundary.** Decide which conditions are *operating errors*: bad input, I/O
   failure, a full disk. Return and handle those. Everything else is a *programmer error*:
   assert it.
5. **Warnings and analyzers on day one.** Set up the flags and the analyzer config from the
   language file before writing code (rule 10). Adding them later means a flood of
   warnings.

## 3. The rules

The ten rules are P10's, in P10's order. TigerStyle agrees with all ten and adds detail, which
is merged into each rule. Every rule has a reason. When you're unsure whether something
breaks a rule, go back to its reason.

### Rule 1: Simple control flow, no recursion

[P10 #1]: "Restrict all code to very simple control flow constructs – do not use goto
statements, setjmp or longjmp constructs, and direct or indirect recursion."

[TS]: "Use only very simple, explicit control flow for clarity. Do not use recursion to ensure
that all executions that should be bounded are bounded."

*Why:* without recursion the call graph is acyclic. Tools can then prove termination and
derive a static bound on stack depth. *In practice:*

- Early returns are fine. [P10]: "this rule does not require that all functions have a single
  point of return".
- Replace recursive algorithms (tree walks, recursive-descent parsers, flood fill) with a loop
  over an explicit stack. Give that stack a fixed capacity from your limits, and treat
  exceeding it as an operating error, for example an input that is nested too deeply.
- Non-local jumps (`goto` cleanup chains, `setjmp`/`longjmp`, C++ exceptions used for control
  flow) are covered in each language file.

### Rule 2: Every loop has a fixed upper bound

[P10 #2]: "All loops must have a fixed upper-bound. It must be trivially possible for a
checking tool to prove statically that a preset upper-bound on the number of iterations of a
loop cannot be exceeded."

[TS]: "all loops and all queues must have a fixed upper bound to prevent infinite loops or tail
latency spikes. … Where a loop cannot terminate (e.g. an event loop), this must be asserted."

*In practice:* walking a linked list, retrying a syscall, reading until EOF and draining a
queue all get an iteration cap. When the cap is hit, P10 says "an assertion failure is
triggered, and the function containing the failing iteration returns an error". A loop that
must never end gets the reverse treatment: "it should be statically provable that the
iteration cannot terminate" [P10].

### Rule 3: No dynamic allocation after initialization

[P10 #3]: "Do not use dynamic memory allocation after initialization."

[TS]: "All memory must be statically allocated at startup. No memory may be dynamically
allocated (or freed and reallocated) after initialization."

*Why:* most memory-safety bugs need an allocator: use-after-free, double free, leaks,
fragmentation, out-of-memory in the middle of an operation. [TS] adds that it "also makes for
more efficient, simpler designs". *In practice:*

- Size everything from the limits in step 2. Allocate once at startup, as static arrays or a
  single block carved into fixed pools. Then stop allocating.
- The stack counts as memory too. No variable-length arrays and no `alloca`. With no recursion
  either, [P10]: "an upper-bound on the use of stack memory can derived statically".
- Watch for hidden allocations: C++ containers, `std::function`, exceptions, `strdup`,
  `printf` in some libcs, Zig functions that take an allocator. The language files list them.
- If the user truly needs unbounded data (an editor buffer, an arbitrary-size file), that is a
  recorded deviation (section 4). Prefer a bound plus a clear error over unbounded growth.

### Rule 4: Short functions (70 lines, hard limit)

[P10 #4]: "No function should be longer than what can be printed on a single sheet of paper in
a standard reference format with one line per statement and one line per declaration.
Typically, this means no more than about 60 lines of code per function."

[TS]: "There's a sharp discontinuity between a function fitting on a screen, and having to
scroll to see how long it is. For this physical reason we enforce a hard limit of 70 lines per
function."

Use 70 as the hard limit. Don't just cut a function at line 70. Split along the grain, as [TS]
describes:

- "Centralize control flow. When splitting a large function, try to keep all switch/if
  statements in the "parent" function, and move non-branchy logic fragments to helper
  functions."
- "Similarly, centralize state manipulation. Let the parent function keep all relevant state in
  local variables, and use helpers to compute what needs to change, rather than applying the
  change directly. Keep leaf functions pure."
- Hard limit line length too: "Hard limit all line lengths, without exception, to at most 100
  columns".

### Rule 5: Assert, densely and meaningfully

[P10 #5]: "The assertion density of the code should average to a minimum of two assertions per
function. Assertions are used to check for anomalous conditions that should never happen in
real-life executions. Assertions must always be side-effect free and should be defined as
Boolean tests."

[TS]: "Assert all function arguments and return values, pre/postconditions and invariants. A
function must not operate blindly on data it has not checked."

What to assert, from [TS]:

- "Pair assertions. For every property you want to enforce, try to find at least two different
  code paths where an assertion can be added. For example, assert validity of data right before
  writing it to disk, and also immediately after reading from disk."
- "The golden rule of assertions is to assert the positive space that you do expect AND to
  assert the negative space that you do not expect because where data moves across the
  valid/invalid boundary between these spaces is where interesting bugs are often found."
- "Assert the relationships of compile-time constants as a sanity check". Every language here
  has static assertions, and they cost nothing at run time.
- "Split compound assertions: prefer `assert(a); assert(b);` over `assert(a and b);`." and "Use
  single-line `if` to assert an implication: `if (a) assert(b)`."

**Don't pad the count.** [P10]: "Any assertion for which a static checking tool can prove that
it can never fail or never hold violates this rule. (I.e., it is not possible to satisfy the
rule by adding unhelpful “assert(true)” statements.)" Two per function is an *average*. A
three-line accessor may need none, and a state-machine step may need eight.

**Assertions are not error handling.** [TS]: "Assertions detect programmer errors. Unlike
operating errors, which are expected and which must be handled, assertion failures are
unexpected." Never assert on external input. Validate it, return an error, and assert *after*
validation that the invariants now hold.

**Failure policy: the two sources differ, so choose one per project:**

- [TS]: "The only correct way to handle corrupt code is to crash. Assertions downgrade
  catastrophic correctness bugs into liveness bugs." Default to this for anything that can be
  restarted: servers, CLIs, tools, most libraries.
- [P10]: "When an assertion fails, an explicit recovery action must be taken, e.g., by
  returning an error condition to the caller of the function that executes the failing
  assertion." Use this where a crash is itself the disaster: flight software, medical devices,
  a kernel with no supervisor. Test the recovery paths, because they now run in production.

Either way, **assertions stay on in shipped builds**. P10 allows only that they "can be
selectively disabled after testing in performance-critical code": one by one and after
measuring, not globally. Each language has a trap that turns them off globally (`NDEBUG` in C/C++,
the `fast` build mode in Zig). The language files show how to avoid it.

### Rule 6: Smallest possible scope

[P10 #6]: "Data objects must be declared at the smallest possible level of scope."

[TS]: "Declare variables at the smallest possible scope, and minimize the number of variables
in scope, to reduce the probability that variables are misused." Also: "Don't introduce
variables before they are needed", and "Don't duplicate variables or take aliases to them". A
copy of some state is a second copy that can go stale. [TS] calls the gap between where a value
is checked and where it is used a "POCPOU (place-of-check to place-of-use), a distant cousin to
the infamous TOCTOU".

### Rule 7: Check every return value and every parameter

[P10 #7]: "The return value of non-void functions must be checked by each calling function, and
the validity of parameters must be checked inside each function."

[TS]: "All errors must be handled." It cites a study of production failures: "almost all (92%)
of the catastrophic system failures are the result of incorrect handling of non-fatal errors
explicitly signaled in software."

- If ignoring a result is truly correct, make that visible. [P10]: "it can be acceptable to
  explicitly cast the function return value to (void) – thereby indicating that the programmer
  explicitly and not accidentally decides to ignore a return value. In more dubious cases, a
  comment should be present to explain why a return value is irrelevant."
- Mark your own fallible functions so the compiler enforces this (`[[nodiscard]]` in C23/C++;
  Zig does it by default). Check the language file for the C attribute that `(void)` cannot
  silence on GCC.
- Error paths need tests. [TS]: "tests must test exhaustively, not only with valid data but
  also with invalid data, and as valid data becomes invalid."

### Rule 8: Keep the preprocessor (and metaprogramming) simple

[P10 #8]: "The use of the preprocessor must be limited to the inclusion of header files and
simple macro definitions. Token pasting, variable argument lists (ellipses), and recursive
macro calls are not allowed. All macros must expand into complete syntactic units."

On conditional compilation, [P10]: "with just ten conditional compilation directives, there
could be up to 2^10 possible versions of the code, each of which would have to be tested". Keep
`#if` to a minimum and justify each one. Zig has no preprocessor, but `comptime` has the same
failure mode. C++ templates have it too. The language files show how the rule carries over.

### Rule 9: Restrict pointers

[P10 #9]: "The use of pointers should be restricted. Specifically, no more than one level of
dereferencing is allowed. Pointer dereference operations may not be hidden in macro definitions
or inside typedef declarations. Function pointers are not permitted."

*Why* function pointers: [P10] says "if function pointers are used, it can become impossible
for a tool to prove absence of recursion, so alternate guarantees would have to be provided".
*In practice:*

- Prefer indexes into fixed arrays (handles) over raw pointers for links between objects. An
  index can be bounds-checked. A dangling pointer can't.
- Prefer a `switch` over an enum or tagged union to a table of function pointers or virtual
  dispatch.
- TigerStyle is more permissive than P10 here. It uses callbacks, and its naming rule "Callbacks
  go last in the list of parameters" assumes them. When a callback is required (an OS API,
  `qsort`, an allocator interface), keep it a non-recursive leaf and record the deviation.

### Rule 10: All warnings, zero warnings, static analysis

[P10 #10]: "All code must be compiled, from the first day of development, with all compiler
warnings enabled at the compiler’s most pedantic setting. All code must compile with these
setting without any warnings. All code must be checked daily with at least one, but preferably
more than one, state-of-the-art static source code analyzer and should pass the analyses with
zero warnings."

[TS]: "Appreciate, from day one, all compiler warnings at the compiler's strictest setting."

**Don't silence warnings to reach zero.** [P10]: "if the compiler or the static analyzer gets
confused, the code causing the confusion should be rewritten so that it becomes more trivially
valid. Many developers have been caught in the assumption that a warning was surely invalid,
only to realize much later that the message was in fact valid for less obvious reasons." A
`#pragma` that disables a warning, a `NOLINT`, or a cast added only to quiet a diagnostic is a
deviation (section 4), not a fix.

### TigerStyle additions

These come from TigerStyle beyond the ten rules. Apply them by default. The naming and
formatting items yield to an existing codebase's house style. The safety items do not.

- **Explicitly-sized integers.** "Use explicitly-sized types like `u32` for everything, avoid
  architecture-specific `usize`." In C/C++ that means `uint32_t`/`int64_t`, with `size_t` only
  at API boundaries that require it.
- **Index, count and size are different types.** "The usual suspects for off-by-one errors are
  casual interactions between an `index`, a `count` or a `size`. … To go from an `index` to a
  `count` you need to add one, since indexes are _0-based_ but counts are _1-based_. To go from
  a `count` to a `size` you need to multiply by the unit."
- **Show intent when dividing.** "use `@divExact()`, `@divFloor()` or `div_ceil()` to show the
  reader you've thought through all the interesting scenarios where rounding may be involved."
- **Simple conditions.** "Split compound conditions into simple conditions using nested
  `if/else` branches." and "Negations are not easy! State invariants positively." For example,
  `if (index < count)` rather than `if (index >= count)`.
- **Braces.** "Add braces to the `if` statement unless it fits on a single line for consistency
  and defense in depth against "goto fail;" bugs."
- **Buffer bleeds.** "Be on your guard for buffer bleeds. This is a buffer underflow, the
  opposite of a buffer overflow, where a buffer is not fully utilized, with padding not zeroed
  correctly." Zero buffers and struct padding before they cross a trust boundary: network,
  disk, IPC.
- **Run at your own pace.** "don't do things directly in reaction to external events. Instead,
  your program should run at its own pace." Queue the event, then process it in a bounded
  batch.
- **Explicit options.** "Explicitly pass options to library functions at the call site,
  instead of relying on the defaults."
- **Make leaks visible.** "Use newlines to group resource allocation and deallocation, i.e.
  before the resource allocation and after the corresponding `defer` statement, to make leaks
  easier to spot."
- **Simple return types.** "`void` trumps `bool`, `bool` trumps `u64`, `u64` trumps `?u64`, and
  `?u64` trumps `!u64`." Every extra state in a return type is a branch at every call site.
- **Names carry units.** "Add units or qualifiers to variable names, and put the units or
  qualifiers last, sorted by descending significance". For example, `latency_ms_max` rather
  than `max_latency_ms`.
- **Say why.** "Always motivate, always say why." Comments explain why the code is the way it
  is. In particular, every limit constant needs a comment justifying its value.
- **Dependencies.** "Dependencies, in general, inevitably lead to supply chain attacks, safety
  and performance risk, and slow install times." Don't add one without asking the user.

## 4. Deviations: allowed, never silent

The rules are strict on purpose. P10 calls them "somewhat strict – one might even say
Draconian". Sometimes one has to give: an OS API needs a callback, an existing codebase uses
`goto` cleanup, a data structure truly has no bound. When that happens:

1. Mark the site with a comment that `grep` can find, naming the rule and the reason:
   `// SAFETY-DEVIATION(P10-9): qsort needs a comparator; it is a leaf and cannot recurse.`
   [P10 #8] asks for exactly this for conditional compilation: "Each such use should be
   flagged by a tool-based checker and justified in the code." `check-rules`
   accepts a matching rule ID and nonempty reason on the same line or in a standalone
   comment immediately above it. Use `SAFETY-INIT: <reason>` for startup allocation and
   `SAFETY-DEINIT: <reason>` for shutdown deallocation.
2. Make up for what the rule protected, as [P10 #9] says: "alternate guarantees would have to
   be provided". If you add a callback, assert the call depth. If a buffer can grow, cap it and
   test the cap.
3. List every deviation in your final report to the user.

## 5. Existing codebases

Most real work is in code you didn't write. There:

- Apply the rules to the code you write or change. Don't refactor or reformat unrelated code to
  meet them. Instead, tell the user about serious violations you noticed (unbounded loops on
  untrusted input, unchecked allocations, recursion over untrusted data).
- Follow the house style for naming and layout. The safety rules (bounds, assertions, checked
  returns, no new allocation in hot paths) apply regardless.
- Tighten compiler flags gradually. As the OpenSSF hardening guide says, "It's usually
  impractical to enable all options at once. … enable one or a few options at a time". Ask
  before turning on `-Werror` in a project that has hundreds of warnings.
- If the code already uses `goto` cleanup or callbacks throughout, match it and note the
  deviation once in your report. Don't tag every existing site.

## 6. Done means verified

Don't report native code as done until you have run these steps, or said clearly which ones
you could not run and why. The exact commands are in the language files.

1. **Clean build** at the maximum warning settings from the language file, with zero warnings.
   Use both GCC and Clang if both are installed, because each catches things the other misses.
2. **Static analysis**: clang-tidy with the profile in `assets/`, and GCC's `-fanalyzer` for C.
   For Zig, the compiler, `zig fmt --check` and `check-rules`.
3. Run **`check-rules <paths>`** on the changed files. Review each finding, including
   any syntax the parser could not recognize. See [coverage and limits](README.md#what-the-checker-looks-for).
4. **Tests under instrumentation**: AddressSanitizer + UndefinedBehaviorSanitizer for C/C++
   (and ThreadSanitizer in a separate build if there are threads). For Zig, tests in the `debug`
   and `safe` modes (formerly `Debug` and `ReleaseSafe`) with the testing allocator.
5. **Negative-space tests**: invalid inputs, each error path, and each limit at exactly the
   maximum and at maximum + 1.
6. **Fuzz** anything that parses untrusted bytes. If you can't run a fuzzer in this session,
   leave a fuzz harness and say it hasn't been run.
7. **Report honestly**:
   - what passed and what was not run, for example because a tool wasn't installed;
   - the rough assertion density, as asserts divided by functions;
   - the list of deviations.

   Don't claim a check passed if it didn't run.

[TS] on why the human (and agent) understanding still matters: "Assertions are a safety net,
not a substitute for human understanding. … a fuzzer can prove only the presence of bugs, not
their absence."

## Sources

- **[P10]** Gerard J. Holzmann, "The Power of Ten – Rules for Developing Safety Critical Code",
  NASA/JPL Laboratory for Reliable Software. <https://spinroot.com/gerard/pdf/P10.pdf>
  (retrieved 2026-12-10; SHA-256 `2217f41df961b9ed25cc072700b6332d6193799ed09d83be48bf791d05025f54`).
- **[TS]** TigerBeetle, "TigerStyle", `docs/TIGER_STYLE.md` at commit
  [`ba8d4b3`](https://github.com/tigerbeetle/tigerbeetle/blob/ba8d4b347cbb29057fd52243d2909b7a830f9336/docs/TIGER_STYLE.md)
  (2026-07-16), Apache-2.0. Quoted text keeps the source's own markup and spelling.
- **[OSSF]** OpenSSF Best Practices WG, "Compiler Options Hardening Guide for C and C++", at
  commit [`816cacb`](https://github.com/ossf/wg-best-practices-os-developers/blob/816cacb72970b8ea9d02eaa42b1478d00fdd90e2/docs/Compiler-Hardening-Guides/Compiler-Options-Hardening-Guide-for-C-and-C%2B%2B.md)
  (2026-11-21). Used by the C and C++ files for flags.
- **[Zig]** The Zig Language Reference shipped with Zig 0.17.1 (`doc/langref.html`). Used by the
  Zig file.

Where this skill states compiler, analyzer or runtime behaviour, it was checked on GCC 16.2.1,
Clang/clang-tidy 23.1.5 and Zig 0.17.1 on x86_64 Linux. Toolchains change, so check the
installed versions (`gcc --version`, `clang --version`, `zig version`) before relying on a
detail.
