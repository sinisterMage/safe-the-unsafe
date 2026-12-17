use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "check-rules-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn write(&self, name: &str, code: impl AsRef<[u8]>) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, code).unwrap();
    }
    fn run(&self, args: &[&str], status: i32) -> Value {
        let out = Command::new(env!("CARGO_BIN_EXE_check-rules"))
            .current_dir(&self.0)
            .args(["--format", "json"])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(status), "{out:?}");
        let json: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(
            json["summary"]["findings"],
            json["findings"].as_array().unwrap().len()
        );
        json
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn rules(json: &Value) -> Vec<(u64, &str)> {
    json["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| (f["line"].as_u64().unwrap(), f["rule"].as_str().unwrap()))
        .collect()
}

#[test]
fn audio_review() {
    let p = Project::new();
    p.write(
        "audio.cpp",
        include_str!("../evals/cpp-audio-callback-review/files/audio_engine.cpp"),
    );
    let r = p.run(&["."], 1);
    assert_eq!(
        rules(&r),
        [
            (13, "P10-3"),
            (18, "P10-3"),
            (22, "P10-1"),
            (26, "P10-2"),
            (42, "P10-1"),
            (48, "P10-3")
        ]
    );
    assert!(
        r["findings"][4]["message"]
            .as_str()
            .unwrap()
            .contains("envelope")
    );
}

#[test]
fn declarations_literals_and_comments_are_not_calls() {
    let p = Project::new();
    p.write(
        "safe.cpp",
        r#"struct Owner { Owner() = delete; void *operator new(size_t); };
void *malloc(size_t);
void f(int x) {
    const char *s = R"delim( " goto label;
        new int; strcpy(a,b); /* } */ assert(true); )delim";
    // malloc(3); free(x);
    /* goto done; */
    assert(x >= 0);
    CHECK(x < 3);
    assert_fail(x);
}
"#,
    );
    let r = p.run(&["safe.cpp"], 0);
    assert_eq!(r["summary"]["functions"], 1);
    assert_eq!(r["summary"]["assertions"], 2);
}

#[test]
fn exact_suppressions_require_comments_and_reasons() {
    let p = Project::new();
    p.write(
        "tags.c",
        r#"void f(void) {
    // SAFETY-INIT: pool
    malloc(2);
    free(p); // SAFETY-DEINIT: shutdown
    free(p);
    malloc(4); // SAFETY-DEINIT: wrong phase
    free(p); // SAFETY-INIT: wrong phase
    malloc(5); // SAFETY-INIT:
    puts("SAFETY-INIT: fake"); malloc(6);
    // SAFETY-DEVIATION(P10-1): cleanup
    goto end; strcpy(dst, src);
    end: free(p); /* SAFETY-DEVIATION(P10-3): special */
    /* SAFETY-DEVIATION(unsafe-string): legacy */
    strcpy(dst, src);
    alloca(n); // SAFETY-INIT: cannot justify stack use
}
"#,
    );
    let r = p.run(&["."], 1);
    assert_eq!(
        rules(&r),
        [
            (5, "P10-3"),
            (6, "P10-3"),
            (7, "P10-3"),
            (8, "P10-3"),
            (9, "P10-3"),
            (11, "unsafe-string"),
            (15, "P10-3")
        ]
    );
}

#[test]
fn c_flow_pointers_assertions_and_ignored_returns() {
    let p = Project::new();
    p.write(
        "main.c",
        r#"static int g;
typedef char *Ptr;
typedef void (*Callback)(int);
int get(void) { return g; }
void f(int **out, int n) {
    char buf[n];
    while (next()) {}
    for (;;) { break; }
    for (int i=0; i<16; ++i) { CHECK(i >= 0); }
    assert(n++);
    assert(true);
    get();
    (void)get();
    setjmp
        (env);
    sprintf(buf, "%d", n);
    **out = n;
}
"#,
    );
    let r = p.run(&["."], 1);
    assert_eq!(
        rules(&r),
        [
            (1, "P10-6"),
            (2, "P10-9"),
            (3, "P10-9"),
            (5, "P10-9"),
            (6, "P10-3"),
            (7, "P10-2"),
            (8, "P10-2"),
            (10, "P10-5"),
            (11, "P10-5"),
            (12, "P10-7"),
            (14, "P10-1"),
            (16, "unsafe-string"),
            (17, "P10-9")
        ]
    );
    assert_eq!(r["summary"]["assertions"], 1);
}

#[test]
fn cpp_allocations_include_assigned_new_and_templates() {
    let p = Project::new();
    p.write(
        "example.h",
        r#"void f() {
    auto p = new int[4];
    delete[] p;
    auto q = std::make_unique<int>();
    // SAFETY-INIT: setup
    auto r = std::make_shared<int>();
}
"#,
    );
    let r = p.run(&["--language", "cpp", "example.h"], 1);
    assert_eq!(rules(&r), [(2, "P10-3"), (3, "P10-3"), (4, "P10-3")]);
}

#[test]
fn cpp_overloads_are_ambiguous_but_unique_cycles_are_reported() {
    let p = Project::new();
    p.write(
        "calls.cc",
        r#"void b();
void a() { b(); }
void b() { a(); }
void test(int x) { (void)x; }
void test() { test(1); }
struct S { void f() { this->f(); } };
"#,
    );
    let r = p.run(&["."], 1);
    assert_eq!(rules(&r), [(3, "P10-1"), (6, "P10-1")]);
    assert!(
        r["findings"][0]["message"]
            .as_str()
            .unwrap()
            .contains("indirect")
    );
}

#[test]
fn zig_syntax_and_test_exclusions() {
    let p = Project::new();
    p.write(
        "main.zig",
        r#"const CB = ?*const fn(u32) void;
fn f(x: u32) void {
    @setRuntimeSafety(
        false);
    const b = a.alloc(u8, 8);
    defer a.free(b);
    work() catch |err| { // ignored
    };
    work() catch { recover(); };
    std.debug.assert(x > 0);
    while (true) { break; }
    for (0..items_max) |i| { work(i); }
    f(x);
}
test "allocation is allowed" {
    const b = try a.alloc(u8, 8);
    defer a.free(b);
    std.debug.assert(b.len > 0);
    work() catch {};
}
"#,
    );
    let r = p.run(&["."], 1);
    assert_eq!(
        rules(&r),
        [
            (1, "P10-9"),
            (3, "P10-5"),
            (5, "P10-3"),
            (6, "P10-3"),
            (7, "P10-7"),
            (11, "P10-2"),
            (13, "P10-1"),
            (19, "P10-7")
        ]
    );
    assert_eq!(r["summary"]["assertions"], 1);
    assert_eq!(r["summary"]["functions"], 1);
}

#[test]
fn preprocessor_and_diagnostic_suppression() {
    let p = Project::new();
    p.write(
        "macros.h",
        r###"#define STRING "## malloc(x) ..."
#define CONCAT(x,y) x \
    ## y
#define LOG(...) print(__VA_ARGS__)
#define NEXT(p) ((p)->next)
#define ALLOC(n) malloc(n) // SAFETY-INIT: boot pool
#define RECUR(x) RECUR(x)
#define NDEBUG
#if FEATURE
#pragma GCC diagnostic ignored "-Wunused"
#endif
void f(void) {} // NOLINT
"###,
    );
    let r = p.run(&["."], 1);
    assert_eq!(
        rules(&r),
        [
            (2, "P10-8"),
            (4, "P10-8"),
            (5, "P10-9"),
            (7, "P10-8"),
            (8, "P10-5"),
            (9, "P10-8"),
            (10, "P10-10"),
            (12, "P10-10")
        ]
    );
}

#[test]
fn inclusive_limits_and_tabs() {
    let p = Project::new();
    p.write("f.c", "void f() {\r\n\t//é123\r\n}\r\n");
    p.run(&["--columns", "10", "--function-lines", "3", "."], 0);
    let r = p.run(&["--columns", "9", "--function-lines", "2", "."], 1);
    assert_eq!(rules(&r), [(1, "P10-4"), (1, "TS"), (2, "TS")]);
    assert_eq!(r["findings"][2]["column"], 8);
}

#[test]
fn walk_deduplicates_sorts_and_excludes_tests_from_density() {
    let p = Project::new();
    for path in [
        ".cache/foo.c",
        "out/foo.c",
        "build/foo.cpp",
        "target/foo.c",
        "node_modules/foo.cc",
        "zig-out/foo.zig",
    ] {
        p.write(path, "invalid!");
    }
    p.write("z.c", "void f(int x){ assert(x); }");
    p.write("a_test.cpp", "void test(int x) { CHECK(x); free(p); }");
    p.write("tests/z.c", "void g(int x) { free(p); assert(x); }");
    let r = p.run(&[".", "z.c", "tests"], 1);
    assert_eq!(r["summary"]["files"], 3);
    assert_eq!(r["summary"]["functions"], 1);
    assert_eq!(r["summary"]["assertions"], 1);
    assert_eq!(r["summary"]["assertions_per_function"], 1.0);
    assert_eq!(rules(&r), [(1, "P10-3"), (1, "P10-3")]);
    assert!(
        r["findings"][0]["path"]
            .as_str()
            .unwrap()
            .ends_with("a_test.cpp")
    );
}

#[test]
fn errors_never_look_clean() {
    let p = Project::new();
    p.run(&["."], 2);
    p.write("a.c", "void broken( {");
    let r = p.run(&["a.c"], 1);
    assert!(rules(&r).iter().any(|(_, rule)| *rule == "parse"));
    p.write("b.c", [0xff]);
    let r = p.run(&[".", "missing.c"], 2);
    assert_eq!(r["errors"].as_array().unwrap().len(), 2);
    assert_eq!(r["summary"]["files"], 1);
    let out = Command::new(env!("CARGO_BIN_EXE_check-rules"))
        .args(["--columns", "0", "."])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn loop_sentinels_and_runtime_constants_are_not_limits() {
    let p = Project::new();
    p.write(
        "loops.c",
        r#"#define LIMIT 8
void walk(int *p) {
    const int count = 16;
    for (int i=0; i<count; ++i) {}
    while (p != NULL) {}
    while (read(fd, buf, 8) > 0) {}
    while (getchar() != EOF) {}
    for (int i=0; i<LIMIT && ready(); ++i) {}
}
void next(int count) {
    for (int j=0; j<count; ++j) {}
    const int size = read_size();
    for (int k=0; k<size; ++k) {}
}
"#,
    );
    let r = p.run(&["."], 1);
    assert_eq!(
        rules(&r),
        [
            (5, "P10-2"),
            (6, "P10-2"),
            (7, "P10-2"),
            (11, "P10-2"),
            (13, "P10-2")
        ]
    );
}

#[test]
fn zig_assertions_and_type_constructors() {
    let p = Project::new();
    p.write(
        "a.zig",
        r#"fn List(comptime T: type) type {
    return struct {
        fn f() void {
            const n = 8;
            for (0..n) |i| { use(i); }
            const x = work() catch unreachable;
            _ = x orelse unreachable;
        }
    };
}
"#,
    );
    let r = p.run(&["."], 0);
    assert_eq!(r["summary"]["assertions"], 2);
    assert_eq!(r["summary"]["functions"], 1);
}

#[test]
fn opaque_preprocessor_text_still_distinguishes_comments_and_literals() {
    let p = Project::new();
    p.write(
        "boot.hpp",
        r#"#pragma GCC diagnostic ignored "-Wformat" // SAFETY-DEVIATION(P10-10): upstream bug
#pragma clang diagnostic ignored "SAFETY-DEVIATION(P10-10): fake"
#define CREATE(T) new T
#define DESTROY(p) delete p // SAFETY-DEINIT: at shutdown
#define MAKE(T) new T // SAFETY-INIT: at startup
#define LABEL "new T; delete p"
"#,
    );
    let r = p.run(&["."], 1);
    assert_eq!(rules(&r), [(2, "P10-10"), (3, "P10-3")]);
}

#[test]
fn return_values_from_prototypes_and_explicit_discards() {
    let p = Project::new();
    p.write(
        "results.c",
        r#"int read_status(void);
void *fetch(void);
void notify(void);
void f(void) {
    (read_status());
    fetch();
    notify();
    (void)read_status();
    if (read_status()) { notify(); }
}
"#,
    );
    let r = p.run(&["."], 1);
    assert_eq!(rules(&r), [(5, "P10-7"), (6, "P10-7")]);
    assert_eq!(r["summary"]["functions"], 1);
}
