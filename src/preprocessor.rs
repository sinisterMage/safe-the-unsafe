use crate::analysis::File;
use crate::{Language, calls};
use regex::Regex;
use std::sync::LazyLock;
use tree_sitter::Node;

pub fn check<'a>(f: &mut File<'a>, n: Node<'a>) {
    match n.kind() {
        "preproc_call" => {
            let Some(directive) = n.child_by_field_name("directive") else {
                return;
            };
            if !f.text(directive).ends_with("pragma") {
                return;
            }
            let Some(argument) = n.child_by_field_name("argument") else {
                return;
            };
            scan_argument(f, None, argument);
            let words: Vec<_> = f.text(argument).split_whitespace().collect();
            if matches!(
                words.as_slice(),
                ["GCC" | "clang", "diagnostic", "ignored", ..]
            ) || (words.first().is_some_and(|s| s.starts_with("warning"))
                && f.text(argument).contains("disable"))
            {
                f.flag(n, "P10-10", "pragma disables a diagnostic");
            }
        }
        "preproc_def" | "preproc_function_def" => {
            let Some(id) = n.child_by_field_name("name") else {
                return;
            };
            let name = f.text(id);
            if name == "NDEBUG" {
                f.flag(n, "P10-5", "NDEBUG disables standard assertions");
            }
            if n.kind() == "preproc_def" {
                f.record_constant(n, name);
            }
            let variadic = n
                .child_by_field_name("parameters")
                .is_some_and(|p| f.text(p).contains("..."));
            let mut paste = false;
            if let Some(value) = n.child_by_field_name("value") {
                paste = scan_argument(f, Some(name), value);
            }
            if variadic || paste {
                f.flag(n, "P10-8", "macro uses token pasting or variable arguments");
            }
        }
        _ => f.flag(n, "P10-8", "conditional compilation needs justification"),
    }
}

// Tree-sitter exposes macro and pragma text as one opaque preproc_arg, even
// across continuations. Tokenize only that region, skipping literal contents.
fn scan_argument(f: &mut File, macro_name: Option<&str>, value: Node) -> bool {
    static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r#"(?s)//[^\n]*|/\*.*?\*/|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|##|->|[A-Za-z_]\w*|\\\r?\n|\S"#
    ).unwrap()
    });
    let text = f.text(value);
    let mut paste = false;
    let mut prior = "";
    let mut previous = value.start_position();
    let mut pos = previous;
    let mut offset = 0;
    for token in TOKEN.find_iter(text) {
        for b in text[offset..token.start()].bytes() {
            if b == b'\n' {
                pos.row += 1;
                pos.column = 0;
            } else {
                pos.column += 1;
            }
        }
        offset = token.start();
        let s = token.as_str();
        if s.starts_with("//") || s.starts_with("/*") {
            f.comment(pos, value.start_byte() + offset, s);
            continue;
        }
        if s.starts_with('\\') {
            continue;
        }
        let Some(name) = macro_name else {
            continue;
        };
        match s {
            "new" | "delete"
                if f.lang == Language::Cpp
                    && prior != "operator"
                    && !(s == "delete" && prior == "=") =>
            {
                calls::memory(f, pos, s, s == "delete")
            }
            "##" | "__VA_ARGS__" | "__VA_OPT__" => paste = true,
            "goto" => f.report(pos, "P10-1", "goto in macro", None),
            "->" => f.report(pos, "P10-9", "macro hides a pointer dereference", None),
            "*" if matches!(prior, "" | "(" | "=" | "return") => {
                f.report(pos, "P10-9", "macro hides a pointer dereference", None)
            }
            "(" => {
                if prior == name {
                    f.report(previous, "P10-8", "recursive macro", None);
                }
                calls::c_call(f, previous, prior);
            }
            _ => {}
        }
        prior = s;
        previous = pos;
    }
    paste
}
