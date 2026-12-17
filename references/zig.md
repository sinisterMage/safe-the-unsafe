# Zig: quirks and settings

How the ten rules in [SKILL.md](../SKILL.md) apply to Zig. TigerStyle was written for Zig, so
many of its examples apply directly. Quotes marked [Zig] are from the language reference
shipped with Zig 0.17.1 (`doc/langref.html`). Every behaviour stated here was checked on Zig
0.17.1, x86_64 Linux.

## Contents

0. [Zig changes fast: check the version first](#0-zig-changes-fast-check-the-version-first)
1. [Build modes decide whether safety exists](#1-build-modes-decide-whether-safety-exists)
2. [The rules in Zig](#2-the-rules-in-zig)
3. [Zig traps](#3-zig-traps)
4. [Verification commands](#4-verification-commands)

## 0. Zig changes fast: check the version first

Zig hasn't reached 1.0, and its standard library changes between minor releases. Examples:

- In 0.17.1, `std.ArrayList` takes the allocator on each call, and `std.ArrayListUnmanaged`
  is a deprecated alias for it. Older code and tutorials use the managed form.
- The general-purpose allocator was renamed to `DebugAllocator`.
- In 0.17.1, `std.testing.allocator` is a `std.heap.SafeAllocator`.
- **Build modes were renamed** in 0.17.1 to `debug`, `safe`, `fast` and `small`
  (`std.lang.Optimize`, with `std.builtin` kept as an alias). The old names `Debug`,
  `ReleaseSafe`, `ReleaseFast` and `ReleaseSmall` still work but are marked "Deprecated, to be
  removed after 0.18.0". This file uses the new names. On older Zig, read `safe` as
  `ReleaseSafe` and so on.

Your memory of the std API is probably for an older version. Before you write std calls, run
`zig version`, then read the real source: `zig env` prints `.std_dir`, and `grep -n "pub fn"`
in the relevant file is faster and more accurate than recall. The language rules below change
much more slowly.

## 1. Build modes decide whether safety exists

This is the most important Zig fact for this skill. [Zig]:

> "Most Illegal Behavior is safety-checked. However, to facilitate optimizations, safety checks
> are disabled by default in the fast and small optimization modes. … When safety checks are
> disabled, Safety-Checked Illegal Behavior behaves like Unchecked Illegal Behavior; that is,
> any behavior may result from invoking it."

The same applies to assertions. `std.debug.assert` is `if (!ok) unreachable;` (lib/std/debug.zig
in 0.17.1). In the `fast` and `small` modes that `unreachable` isn't checked. It becomes
something the optimizer may *assume*, so a false assertion is undefined behaviour, not a crash.
Verified: an out-of-range index guarded by `assert` panics with "reached unreachable code" in
`debug` and `safe`. In `fast` and `small` no check runs, and the outcome is whatever the
optimizer made of it. Calling `@setRuntimeSafety(true)` in your own function does not change
this: the `unreachable` lives inside `std.debug.assert`, which follows the build mode.
Verified on 0.17.1 in a `fast` build.

What to do:

- **Ship the `safe` mode.** TigerBeetle's own `build.zig` does:
  `b.standardOptimizeOption(.{ .preferred_optimize_mode = .ReleaseSafe })`. On 0.17.1, write
  `.preferred_optimize_mode = .safe`. Verified on 0.17.1:
  - With a preferred mode set, `zig build --release` builds `safe`, and so does
    `zig build --release=fast`, because the project's preference wins.
  - `-Doptimize` then stops being an option ("invalid option: optimize").
  - Without a preferred mode, `-Doptimize=safe` works, and so does the old spelling
    `-Doptimize=ReleaseSafe`.
- If a measured hot loop needs the speed, turn checks off for **that block only** with
  `@setRuntimeSafety(false)`. Tag it `// SAFETY-DEVIATION(P10-5): <benchmark>`, and assert the
  loop's preconditions just before the block and its postconditions just after.
- For a check that must run in *every* mode, including someone else's `fast` build of your
  library, use `if (!ok) @panic("…")`, for example in a module-level `assert` of your own.
  Verified: `@panic` still fires in `fast`.

## 2. The rules in Zig

Zig enforces some rules in the compiler. Verified on 0.17.1, each of these is a compile error:

- an ignored non-void value ("value of type 'u32' ignored … all non-void values must be
  used"): rule 7;
- an unused local ("unused local constant") and a shadowed local ("local constant 'x' shadows
  local constant from outer scope"): rule 6;
- returning the address of a local ("returning address of expired local variable"): lifetime.

Zig has no preprocessor (rule 8) and no `goto` or exceptions (rule 1). The rest is up to you.

### Rule 1: recursion

[Zig] is clear about the risk: "Recursion is a fundamental tool in modeling software. However
it has an often-overlooked problem: unbounded memory allocation." It adds: "Although Zig code
is not yet protected from stack overflow". Use explicit stacks with fixed capacity, as
SKILL.md describes. `defer` and `errdefer` are simple, explicit control flow, so use them.

### Rule 2: bounded loops

Prefer `for (0..items_max) |index|` with the limit as a named constant. A `while (true)` event
loop asserts its invariants on every iteration, and the line after the loop is `unreachable`.
Traverse a linked structure the same way as in [c.md](c.md#rule-2-bounded-loops): a `for` over
the maximum, returning early when the walk ends, and an error if the loop runs out.

### Rule 3: allocation

Zig makes rule 3 easier than C does, because by convention every allocating function takes an
`std.mem.Allocator`. **A function that receives no allocator, and reaches no global one, cannot
allocate.** Use that:

- Pass allocators only to `init` functions. Data-plane functions take preallocated buffers, so
  their signatures show they don't allocate.
- **TigerBeetle's `StaticAllocator`** (`src/static_allocator.zig`) enforces the rule at run
  time. Its header says: "An allocator wrapper which can be disabled at runtime. We use this
  for allocating at startup and then disable it to prevent accidental dynamic allocation at
  runtime." It has three states, `init`, `static` and `deinit`. `alloc` asserts
  `self.state == .init`, and the program calls `transition_from_init_to_static()` once startup
  ends. Copy the pattern: it's small, and it turns a forbidden allocation into an assertion
  failure.
- When the bound is known at compile time, use [Zig]'s own advice: "Is the maximum number of
  bytes that you will need bounded by a number known at comptime? In this case, use
  `std.heap.FixedBufferAllocator`."
- Containers: in 0.17.1, `std.ArrayList` has `initCapacity` (allocate once, at init),
  `appendAssumeCapacity` (never allocates; asserts there is room), and
  `initBuffer` plus `appendBounded` (works over a fixed buffer and returns `error.OutOfMemory`
  when full). After init, use only the forms that don't take an allocator.
- Allocation failure is a value. [Zig]: "Zig programmers do not consider this to be a
  satisfactory solution. Instead, error.OutOfMemory represents heap allocation failure". Handle
  it at init, where it means the configured limits exceed the available memory.
- Tests: allocate through `std.testing.allocator`. Verified: a test that leaks 16 bytes prints
  the allocation's stack trace, and `zig test` exits 1 with "1 tests leaked memory".

### Rule 4: function length

There's no built-in function-length check. Run `zig fmt` first, then
`python3 <skill-dir>/scripts/check_rules.py`, which enforces the 70-line function limit and the
100-column line limit on `zig fmt` output.

### Rule 5: assertions

- `std.debug.assert` is right in `debug` and `safe` builds (section 1). Write
  TigerStyle's forms directly: `assert(a); assert(b);`, and `if (a) assert(b);`.
- **Compile-time assertions**, which TigerStyle relies on heavily:

  ```zig
  comptime {
      assert(@sizeOf(Header) == 64);
      assert(message_size_max % sector_size == 0);
  }
  ```

- `catch unreachable` and `orelse unreachable` are assertions too (they claim the operation
  cannot fail), with the same build-mode caveat. Use them only when failure really is a programmer error, never
  for I/O, parsing or allocation.
- Recover policy (P10): return an error. Use `if (!(index < count)) return error.Internal;` in
  place of an `assert`.

### Rule 6: scope

The compiler already forbids unused and shadowed locals. Beyond that, follow TigerStyle's advice
for large structs: "Construct larger structs _in-place_ by passing an _out pointer_ during
initialization." TigerStyle's own example:

```zig
fn init(target: *LargeStruct) !void {
  target.* = .{
    // in-place initialization.
  };
}
```

TigerStyle also says: "if the argument type is more than 16 bytes, then pass the argument as
`*const`. This will catch bugs where the caller makes an accidental copy on the stack before
calling the function."

### Rule 7: errors and return values

- Error unions must be handled with `try`, `catch` or a `switch`. `_ = f();` is P10's explicit
  "(void)". Use it only when the result is truly irrelevant, and comment why.
- `catch {}` swallows errors. It's a deviation, so tag it with the reason.
- Prefer explicit error sets on public functions (`error{InputTooLong, ChecksumMismatch}!T`)
  over inferred `!T`, so callers can `switch` over every case. A `switch` that misses a case is
  a compile error, which covers TigerStyle's positive and negative space for free.

### Rule 8: comptime is the preprocessor

`comptime` is much better than C macros, but rule 8's concern still applies: code that tools and
readers can't easily follow. Keep comptime to generics and constants. Every
`if (builtin.mode == …)`, `builtin.os.tag` or build-option branch is a build variant to test,
just as P10 counts `#if`.

### Rule 9: pointers

- Zig has several pointer types with different safety:
  - `*T` is a single item and can't be indexed.
  - `[]T` is a slice: pointer plus length, **bounds-checked** in safe modes.
  - `[*]T` is a many-item pointer with **no length and no bounds check**.
  - `[*c]T` is a C pointer: nullable, with C semantics.

  Turn `[*]T` and `[*c]T` into slices as soon as the length is known (`ptr[0..len]`), and
  assert the length.
- Function pointers (`*const fn`) and type-erased vtables are rule 9's concern. Prefer a tagged
  union with an exhaustive `switch`. `std.mem.Allocator` is itself a vtable. It's the standard
  interface, so accept it at init, where it's used, without tagging.
- `@ptrCast` and `@intFromPtr`/`@ptrFromInt` give up the type system's help. `@alignCast` is
  checked in safe modes. Keep these at one boundary module.

## 3. Zig traps

- **`undefined`.** [Zig]: "In debug and safe mode, Zig writes 0xaa bytes to undefined memory.
  … However, this behavior is only an implementation feature, not a language semantic, so it
  is not guaranteed to be observable to code." Reading undefined memory is Illegal Behavior
  that the safety checks don't always catch. Use `undefined` only for buffers that are fully
  written before they are read. A partly filled buffer that is sent over the wire is
  TigerStyle's "buffer bleed", so zero it with `@memset` first.
- **Integers.** Overflow and `@intCast` that loses bits panic in safe modes. Verified: "integer
  does not fit in destination type". Say what you mean:
  - `+%` wraps;
  - `+|` saturates;
  - `std.math.add` returns `error.Overflow`;
  - `@truncate` drops high bits on purpose.

  TigerStyle prefers explicit sizes over `usize`, but slice lengths are `usize`. Convert once,
  at the boundary, with `@intCast` (checked in safe modes).
- **Division.** TigerStyle: "Show your intent with respect to division. For example, use
  `@divExact()`, `@divFloor()` or `div_ceil()`". In 0.17.1 the last is
  `std.math.divCeil(T, a, b)`, which returns an error union.
- **Slices into growable containers.** [Zig]: "the `std.ArrayList(T).items` slice has a
  lifetime that remains valid until the next time the list is resized, such as by appending
  new elements." With rule 3 (capacity fixed at init) this can't happen, which is one more
  reason to follow it.
- **Escaping pointers.** The compiler catches `return &local;` directly (verified), but not a
  pointer to a local that escapes through a struct field, a slice, or a callback context. Treat
  any `&local` that leaves the function as a bug.
- **Ownership is documentation.** [Zig]: "when a function returns a pointer, the documentation
  for the function should explain who "owns" the pointer." Under rule 3 the usual answer is a
  pool created at init, so say so in the doc comment.
- **C interop.** Code reached through `@cImport` or translate-c follows C's rules, so load
  [c.md](c.md) for it. The `[*c]T` pointers it produces can be null. Check them, then convert
  them to slices.

## 4. Verification commands

```sh
SKILL=<skill-dir>

zig version                                     # The facts above are for 0.17.1.
zig fmt --check src/
python3 $SKILL/scripts/check_rules.py src/      # 70-line functions, 100 columns, banned constructs.
zig build test                                  # debug: all safety checks, 0xaa fill.
zig build test --release                        # With preferred_optimize_mode = .safe.
# Without a preferred mode: zig build test -Doptimize=safe
```

For fuzzing:

- Use your Zig version's built-in fuzzer if it has one (look for a fuzz option in
  `zig build --help` inside the project).
- Otherwise, at minimum, write a seeded random-input test. Feed the parser bytes from
  `std.Random.DefaultPrng` seeded from a printed seed, so any failure can be replayed. This is
  the idea behind TigerBeetle's VOPR, scaled down.
- In both cases, test invalid input. TigerStyle: "tests must test exhaustively, not only with
  valid data but also with invalid data, and as valid data becomes invalid."
