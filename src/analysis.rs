use crate::{Language, Options, Report, calls, preprocessor, rules};
use regex::Regex;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;
use tree_sitter::{Node, Point};

#[derive(Default, Serialize)]
pub struct Stats {
    pub files: usize,
    pub functions: usize,
    pub assertions: usize,
    pub assertions_per_function: f64,
    pub findings: usize,
}

#[derive(Serialize)]
pub struct Finding {
    pub path: String,
    pub line: usize,
    pub column: usize,
    pub rule: &'static str,
    pub message: String,
    #[serde(skip)]
    phase: Option<&'static str>,
}

pub struct File<'a> {
    pub lang: Language,
    pub src: &'a str,
    pub stats: &'a mut Stats,
    pub test_file: bool,
    pub functions: HashMap<&'a str, Option<Node<'a>>>,
    pub returns_value: HashMap<&'a str, bool>,
    pub constants: HashSet<(usize, &'a str)>,
    path: String,
    tags: HashMap<usize, HashSet<String>>,
    findings: Vec<Finding>,
}

impl<'a> File<'a> {
    pub fn text(&self, n: Node) -> &'a str {
        &self.src[n.byte_range()]
    }

    pub fn record_constant(&mut self, n: Node, name: &'a str) {
        if let Some(scope) = ancestors(n).find(|p| {
            matches!(
                p.kind(),
                "translation_unit"
                    | "source_file"
                    | "compound_statement"
                    | "block"
                    | "declaration_list"
                    | "struct_declaration"
            )
        }) {
            self.constants.insert((scope.id(), name));
        }
    }

    pub fn flag(&mut self, n: Node, rule: &'static str, message: impl Into<String>) {
        self.report(n.start_position(), rule, message, None);
    }

    pub fn report(
        &mut self,
        p: Point,
        rule: &'static str,
        message: impl Into<String>,
        phase: Option<&'static str>,
    ) {
        self.findings.push(Finding {
            path: self.path.clone(),
            line: p.row + 1,
            column: p.column + 1,
            rule,
            message: message.into(),
            phase,
        });
    }

    pub fn comment(&mut self, p: Point, byte: usize, comment: &str) {
        static TAG: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
                r"^SAFETY-(?:DEVIATION\((P10-(?:10|[1-9])|TS|unsafe-string)\)|(INIT|DEINIT)):\s*\S",
            )
            .unwrap()
        });
        static NOLINT: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\bNOLINT(?:NEXTLINE|BEGIN)?\b").unwrap());
        let body = comment.trim_start_matches('/').trim_end_matches("*/");
        if self.lang != Language::Zig && NOLINT.is_match(body) {
            self.report(p, "P10-10", "NOLINT suppresses static analysis", None);
        }
        for (offset, line) in body.lines().enumerate() {
            let line = line.trim().trim_start_matches('*').trim();
            if let Some(captures) = TAG.captures(line) {
                let tag = captures
                    .get(1)
                    .or_else(|| captures.get(2))
                    .unwrap()
                    .as_str();
                self.tags
                    .entry(p.row + offset + 1)
                    .or_default()
                    .insert(tag.to_owned());
                // A trailing comment belongs to that line alone. Only a
                // standalone comment can authorize the next line too.
                let before = &self.src[byte - p.column..byte];
                let after = self.src[byte + comment.len()..]
                    .split('\n')
                    .next()
                    .unwrap_or("");
                if before.trim().is_empty() && after.trim().is_empty() {
                    let next = p.row + comment.matches('\n').count() + 2;
                    self.tags.entry(next).or_default().insert(tag.to_owned());
                }
            }
        }
    }
}

pub fn ancestors(n: Node) -> impl Iterator<Item = Node> {
    std::iter::successors(n.parent(), |n| n.parent())
}

// Walk with a cursor so deeply nested input does not consume the Rust stack.
pub fn walk<'a>(root: Node<'a>, mut visit: impl FnMut(Node<'a>)) {
    let mut cursor = root.walk();
    loop {
        let n = cursor.node();
        if n.is_named() || n.is_missing() {
            visit(n);
        }
        if cursor.goto_first_child() {
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return;
            }
        }
    }
}

pub fn unwrapped(mut n: Node) -> Node {
    while matches!(n.kind(), "parenthesized_expression" | "condition_clause") {
        let Some(inner) = n.named_children(&mut n.walk()).find(|c| !c.is_extra()) else {
            break;
        };
        n = inner;
    }
    n
}

pub fn name_node(mut n: Node) -> Node {
    loop {
        let next = match n.kind() {
            "qualified_identifier"
            | "template_function"
            | "template_method"
            | "function_declaration" => n.child_by_field_name("name"),
            "field_expression" => n
                .child_by_field_name("field")
                .or_else(|| n.child_by_field_name("member")),
            "parenthesized_declarator" | "reference_declarator" | "parenthesized_expression" => {
                n.named_child(0)
            }
            _ => n.child_by_field_name("declarator"),
        };
        match next {
            Some(inner) => n = inner,
            None => return n,
        }
    }
}

pub fn in_test(n: Node) -> bool {
    ancestors(n).any(|p| p.kind() == "test_declaration")
}

fn is_test_path(path: &Path) -> bool {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    stem == "test"
        || stem == "tests"
        || stem.starts_with("test_")
        || stem.ends_with("_test")
        || stem.ends_with("_tests")
        || stem.ends_with(".test")
        || path
            .parent()
            .is_some_and(|p| p.iter().any(|s| s == "test" || s == "tests"))
}

fn columns(f: &mut File, limit: usize) {
    for (row, line) in f.src.lines().enumerate() {
        let mut width = 0;
        let mut first = None;
        for (i, c) in line.char_indices() {
            width += if c == '\t' { 4 - width % 4 } else { 1 };
            if width > limit {
                first.get_or_insert(i);
            }
        }
        if let Some(column) = first {
            f.report(
                Point::new(row, column),
                "TS",
                format!("line is {width} columns (limit {limit})"),
                None,
            );
        }
    }
}

fn function<'a>(f: &mut File<'a>, n: Node<'a>, limit: usize) {
    if n.child_by_field_name("body").is_none() {
        return;
    }
    let name = if n.kind() == "lambda_expression" {
        "<lambda>"
    } else {
        f.text(name_node(n))
    };
    if n.kind() != "lambda_expression" {
        if f.lang != Language::Zig
            && let Some(decl) = n.child_by_field_name("declarator")
        {
            calls::signature(f, n, decl);
        }
        // An ambiguous name cannot reliably identify a call target.
        f.functions
            .entry(name)
            .and_modify(|slot| *slot = None)
            .or_insert(Some(n));
    }
    if f.lang == Language::Zig
        && n.child_by_field_name("type")
            .is_some_and(|t| f.text(t) == "type")
    {
        return;
    }
    if !f.test_file && !in_test(n) {
        f.stats.functions += 1;
    }
    let length = n.end_position().row - n.start_position().row + 1;
    if length > limit {
        f.flag(
            n,
            "P10-4",
            format!("function '{name}' is {length} lines (limit {limit})"),
        );
    }
}

pub fn scan<'a>(
    path: &Path,
    lang: Language,
    src: &'a str,
    root: Node<'a>,
    options: &Options,
    report: &'a mut Report,
) {
    report.summary.files += 1;
    let mut f = File {
        lang,
        src,
        stats: &mut report.summary,
        test_file: is_test_path(path),
        functions: HashMap::new(),
        returns_value: HashMap::new(),
        constants: HashSet::new(),
        path: path.display().to_string(),
        tags: HashMap::new(),
        findings: Vec::new(),
    };
    columns(&mut f, options.columns.get());
    walk(root, |n| {
        if n.is_error() || n.is_missing() {
            f.flag(
                n,
                "parse",
                "unrecognized or incomplete syntax, analysis may be incomplete",
            );
        }
        match n.kind() {
            "function_definition" | "function_declaration" | "lambda_expression" => {
                function(&mut f, n, options.function_lines.get())
            }
            "comment" => f.comment(n.start_position(), n.start_byte(), f.text(n)),
            "preproc_def"
            | "preproc_function_def"
            | "preproc_call"
            | "preproc_if"
            | "preproc_ifdef"
            | "preproc_elif"
            | "preproc_elifdef" => preprocessor::check(&mut f, n),
            "declaration" | "variable_declaration" | "enumerator" => rules::declaration(&mut f, n),
            _ => {}
        }
    });
    let mut graph = calls::Graph::default();
    walk(root, |n| {
        if n.kind() == "call_expression" {
            calls::check(&mut f, n, &mut graph);
        } else {
            rules::check(&mut f, n);
        }
    });
    graph.report_recursion(&mut f);
    report
        .findings
        .extend(f.findings.into_iter().filter(|finding| {
            let Some(tags) = f.tags.get(&finding.line) else {
                return true;
            };
            !tags.contains(finding.rule) && !finding.phase.is_some_and(|phase| tags.contains(phase))
        }));
}
