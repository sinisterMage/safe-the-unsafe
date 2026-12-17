# C++: quirks and settings

How the ten rules in [SKILL.md](../SKILL.md) apply to C++, and the settings that enforce them.
C++ includes nearly all of C's traps, so read [c.md](c.md) for those. This file covers what C++
adds: hidden allocation, hidden control flow, and lifetime bugs that look correct. Flags marked
[OSSF] come from the OpenSSF hardening guide. Everything else was compiled and run on GCC
16.2.1 (libstdc++) and Clang/clang-tidy 23.1.5.

## Contents

1. [Toolchain setup](#1-toolchain-setup)
2. [The rules in C++](#2-the-rules-in-c)
3. [Lifetime traps](#3-lifetime-traps)
4. [Verification commands](#4-verification-commands)

## 1. Toolchain setup

Choose the standard explicitly. Prefer `-std=c++23` or newer. Section 3 shows a dangling
reference that C++23 fixes.

### Warnings

```sh
CXXWARN="-Wall -Wextra -Wpedantic -Wformat -Wformat=2 -Wconversion -Wsign-conversion \
  -Wimplicit-fallthrough -Werror=format-security -Wshadow -Wundef -Wcast-qual \
  -Wold-style-cast -Wnon-virtual-dtor -Woverloaded-virtual -Wzero-as-null-pointer-constant \
  -Wextra-semi -Wnull-dereference -Wdouble-promotion -Wswitch-enum -Wvla -Walloca \
  -Wframe-larger-than=8192"
CXXWARN_GCC="-Wuseless-cast -Wdangling-reference -Wduplicated-cond -Wlogical-op \
  -Wtrampolines -Wbidi-chars=any -Wstack-usage=8192"           # g++ only
```

Both compilers accept every flag in `CXXWARN`. Add `-Werror` in development and CI.

### Hardening

Use the same `HARDEN` and `LDHARDEN` as [c.md](c.md#hardening-for-production-builds-ossf-tldr),
plus a checked standard library. [OSSF] recommends these "for most C++ applications in their
production configuration":

| Standard library | Production | Test builds |
|---|---|---|
| libstdc++ (GCC's) | `-D_GLIBCXX_ASSERTIONS` | `-D_GLIBCXX_DEBUG` (changes the ABI: build *everything* with it) |
| libc++ (LLVM's) | `-D_LIBCPP_HARDENING_MODE=_LIBCPP_HARDENING_MODE_FAST` | `..._MODE_DEBUG` |

Verified with libstdc++: `_GLIBCXX_ASSERTIONS` turns an out-of-range `std::vector::operator[]`
and an out-of-range `std::span::operator[]` into an assertion failure that aborts. Without it,
both are silent undefined behaviour.

### Instrumented tests and analysis

- Use the sanitizer build from [c.md](c.md#instrumented-test-build) (`$TEST`). ASan with
  `detect_stack_use_after_return=1` is what catches the lifetime bugs in section 3.
- Run `clang-tidy --config-file=<skill-dir>/assets/clang-tidy-cpp.yaml`. Verified to fire on:
  recursion, `goto`, `setjmp`, C-style varargs, `malloc`/`free`, pointer arithmetic,
  `reinterpret_cast`, function-like macros, mutable globals, use after move, a `string_view`
  outliving its string, an unchecked `optional` access, and missing `[[nodiscard]]`.
- Also run `check-rules <paths>`. It flags `new`/`delete` and the C
  allocation calls that clang-tidy doesn't.

## 2. The rules in C++

### Rule 1: control flow (exceptions, hidden calls)

P10 bans `setjmp`/`longjmp` because they jump past code the reader can see. Exceptions do the
same thing with better manners, but every call becomes a possible exit. Choose a policy per
project:

- **Preferred for new code: no exceptions for control flow.** Return errors as values
  (`std::expected<T, E>` in C++23, or an enum) and mark them `[[nodiscard]]`. Many embedded and
  safety-critical codebases build with `-fno-exceptions`. Note that the prebuilt standard library still throws
  inside itself. Verified: with `-fno-exceptions`, `vector::at(10)` on a 3-element vector still
  ends in `std::terminate`. So avoid the throwing APIs (`at`, `stoi`, `std::function` called
  while empty) as well as your own `throw`.
- **Existing codebase that uses exceptions:** keep them for truly exceptional failures. Never
  use them for normal outcomes such as a missing key or invalid input. Mark destructors and
  move operations `noexcept`.

Hidden control flow also lives in overloaded operators, implicit conversions (mark one-argument
constructors `explicit`) and destructors. Keep destructors trivial in behaviour: release
resources, never block, never throw.

### Rule 3: no allocation after init (the big one in C++)

The standard library allocates freely, so keeping to rule 3 takes deliberate design.
Verified on this toolchain:

- **`throw` allocates.** `throw std::runtime_error("x")` called `malloc` twice. The Itanium
  C++ ABI used by GCC and Clang on Linux allocates every exception object at run time. That's
  one more reason to keep exceptions out of post-init paths.
- **`std::function` allocates** when the callable is bigger than its small internal buffer.
  A lambda that captured 256 bytes called `malloc` once at `-O0`. The optimizer *may* remove
  the allocation, but don't rely on it.
- Other things that allocate:
  - growth in `std::vector`, `std::string`, `std::map` and `std::unordered_map`;
  - `std::make_shared`, `std::make_unique`, `std::any`, `std::regex` and iostreams;
  - coroutine frames (heap-allocated unless the compiler elides them).

What to use instead:

- `std::array` and C++26 `std::inplace_vector<T, N>`: fixed capacity, never allocates. GCC
  16's libstdc++ ships `<inplace_vector>`. Check your library.
- `reserve()` once at init, then assert `capacity()` never changes. This is cheap and catches
  any growth.
- **Polymorphic allocators that cannot grow**, the closest C++ match for TigerBeetle's static
  allocator:

  ```cpp
  alignas(std::max_align_t) static std::array<std::byte, arena_size_max> arena_storage;
  std::pmr::monotonic_buffer_resource arena(
      arena_storage.data(), arena_storage.size(), std::pmr::null_memory_resource());
  std::pmr::vector<Item> items(&arena);
  ```

  Verified: once the 64-byte arena ran out, the next `push_back` threw `std::bad_alloc`
  instead of calling the heap. The upstream `null_memory_resource()` is what makes overflow
  fail loudly.
- Mark each allowed `new`/`make_unique` at init with `// SAFETY-INIT: <why>`. `check-rules`
  also checks deletes. Mark shutdown releases with `// SAFETY-DEINIT: <why>`.

### Rule 5: assertions

- `<cassert>` `assert` disappears under `NDEBUG`, exactly as in C. Use the always-on
  `ASSERT`/`CHECK` macros from [c.md](c.md#rule-5-assertions-that-survive-release-builds), or a
  `[[noreturn]]` function plus a macro for the location (C++20 `std::source_location` can
  replace `__FILE__`/`__LINE__`).
- Use `static_assert` for every layout and every limit relationship, as TigerStyle says:
  "Compile-time assertions are extremely powerful because they are able to check a program's
  design integrity _before_ the program even executes." Example: `static_assert(sizeof(Header)
  == 64); static_assert(std::is_trivially_copyable_v<Header>);`.

### Rule 7: return values and parameters

- `[[nodiscard]]` on fallible functions, and on error *types*. A `[[nodiscard]]` class makes
  every function returning it nodiscard. A `(void)` cast silences it, which is P10's
  explicit-ignore form.
- `std::optional` and `std::expected`: check `has_value()` before `*`/`->`.
  `bugprone-unchecked-optional-access` catches unchecked access.
- Every container `operator[]` and every iterator dereference has a precondition. Assert it,
  or let the hardened library check it.

### Rule 8: preprocessor and templates

- Replace macros with `constexpr` variables, `consteval`/`constexpr` functions and `enum
  class`. `cppcoreguidelines-macro-usage` flags function-like macros.
- Templates are rule 8's problem in a new form: metaprogramming that is hard for people and
  tools to read. Keep templates shallow. Prefer concepts to SFINAE tricks, and never write
  recursive template instantiation where a `constexpr` loop would do. Every `if constexpr`
  branch is a build variant to test, just as P10 counts `#if`.

### Rule 9: pointers and dispatch

- **Virtual functions are function pointers.** The vtable is exactly what P10 #9 warns about:
  tools can no longer prove which function runs, or that there's no recursion. Prefer
  `std::variant` with `std::visit`, a `switch` over an `enum class`, or templates when the set
  of types is known. Keep virtual dispatch for real plugin boundaries, and record it as a
  deviation.
- No raw owning pointers. Ownership is either a fixed slot in a pool (indexes, see c.md) or a
  smart pointer created at init.
- Pass views, not pointer-and-length: `std::span<const T>` for arrays and `std::string_view`
  for text. Both are bounds-checked under the hardened library. Both are also lifetime traps
  (section 3).
- No `reinterpret_cast`. Use `std::bit_cast` (C++20) for type punning.

## 3. Lifetime traps

Section 2 covered bugs the rules point at. These look correct, compile without a warning, and
read freed or out-of-scope memory:

- **Range-for over a member of a temporary.** `for (int v : make().get())`, where `get()`
  returns a reference into the temporary. Verified: built as C++20 under ASan it is a
  `stack-use-after-scope`. Built as C++23 on GCC 16 or Clang 23 it is correct, because C++23
  extends the temporary's lifetime. That is one reason to choose `-std=c++23`.
- **Views that outlive their owner.** A `std::string_view` or `std::span` made from a
  temporary, or kept after the owning container grows. `bugprone-dangling-handle` catches the
  simple cases.
- **Iterator and reference invalidation.** `push_back`, `insert` and `erase` invalidate
  iterators and references into vectors. Under rule 3 (capacity reserved at init and asserted)
  most of these go away.
- **Use after move.** A moved-from object is valid but unspecified. Don't read it.
  `bugprone-use-after-move` catches this.
- **Lambda captures.** `[&]` or `[this]` captured into something that outlives the scope, such
  as a stored callback or a posted task. Capture by value, or prove the lifetime.
- **Returning references** to locals or parameters. `-Wdangling-reference` (GCC) and
  `bugprone-return-const-ref-from-parameter` help.

## 4. Verification commands

```sh
SKILL=<skill-dir>

g++     -std=c++23 $CXXWARN $CXXWARN_GCC $HARDEN -D_GLIBCXX_ASSERTIONS -c src/*.cpp
clang++ -std=c++23 $CXXWARN $HARDEN -D_GLIBCXX_ASSERTIONS -c src/*.cpp   # Clang with libstdc++.
clang-tidy --config-file=$SKILL/assets/clang-tidy-cpp.yaml src/*.cpp -- -std=c++23 $CXXWARN
check-rules src/
clang++ -std=c++23 $CXXWARN $TEST -D_GLIBCXX_DEBUG src/*.cpp tests/*.cpp -o build/tests \
  && ASAN_OPTIONS=detect_stack_use_after_return=1 ./build/tests
```

Fuzz parsers with libFuzzer exactly as in [c.md](c.md#4-verification-commands). Declare the
entry point `extern "C"`.
