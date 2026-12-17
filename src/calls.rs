use crate::Language;
use crate::analysis::{File, ancestors, in_test, name_node, unwrapped, walk};
use std::collections::{HashMap, HashSet};
use tree_sitter::{Node, Point};

// Only unique, file-local names participate. Mark cycle-closing calls with
// iterative DFS so long call chains cannot exhaust the process stack.
#[derive(Default)]
pub struct Graph<'a> {
    edges: HashMap<&'a str, Vec<(&'a str, Node<'a>)>>,
}

impl<'a> Graph<'a> {
    pub fn report_recursion(&self, f: &mut File) {
        let mut seen = HashSet::new();
        let mut active = HashSet::new();
        let mut roots: Vec<_> = self.edges.keys().copied().collect();
        roots.sort_unstable();
        for root in roots {
            if !seen.insert(root) {
                continue;
            }
            active.insert(root);
            let mut stack = vec![(root, self.edges[root].iter())];
            while let Some((caller, edges)) = stack.last_mut() {
                let Some(&(callee, site)) = edges.next() else {
                    active.remove(*caller);
                    stack.pop();
                    continue;
                };
                if active.contains(callee) {
                    let kind = if callee == *caller {
                        "direct"
                    } else {
                        "indirect"
                    };
                    f.flag(
                        site,
                        "P10-1",
                        format!("possible {kind} recursion: '{caller}' calls '{callee}'"),
                    );
                } else if seen.insert(callee)
                    && let Some(next) = self.edges.get(callee)
                {
                    active.insert(callee);
                    stack.push((callee, next.iter()));
                }
            }
        }
    }
}

pub fn memory(f: &mut File, p: Point, name: &str, free: bool) {
    let (action, phase) = if free {
        ("deallocate", "DEINIT")
    } else {
        ("allocate", "INIT")
    };
    f.report(
        p,
        "P10-3",
        format!("'{name}' may {action} memory, review for SAFETY-{phase}"),
        Some(phase),
    );
}

pub fn c_call(f: &mut File, p: Point, name: &str) {
    match name {
        "setjmp" | "longjmp" | "_setjmp" | "_longjmp" | "sigsetjmp" | "siglongjmp" => {
            f.report(p, "P10-1", format!("non-local jump via '{name}'"), None)
        }
        "alloca" | "__builtin_alloca" | "__builtin_alloca_with_align" => {
            f.report(p, "P10-3", "alloca makes stack size data-dependent", None)
        }
        "gets" | "strcpy" | "strcat" | "sprintf" | "vsprintf" | "wcscpy" | "wcscat" => f.report(
            p,
            "unsafe-string",
            format!("unbounded string function '{name}'"),
            None,
        ),
        "malloc" | "calloc" | "realloc" | "reallocarray" | "aligned_alloc" | "posix_memalign"
        | "strdup" | "strndup" | "asprintf" | "vasprintf" | "getline" | "getdelim" | "fopen"
        | "fdopen" | "freopen" | "tmpfile" => memory(f, p, name, false),
        "free" | "fclose" => memory(f, p, name, true),
        "make_unique"
        | "make_shared"
        | "allocate_shared"
        | "make_unique_for_overwrite"
        | "make_shared_for_overwrite"
        | "allocate_shared_for_overwrite"
        | "operator new"
        | "operator new[]"
            if f.lang == Language::Cpp =>
        {
            memory(f, p, name, false)
        }
        "operator delete" | "operator delete[]" if f.lang == Language::Cpp => {
            memory(f, p, name, true)
        }
        _ => {}
    }
}

fn is_assertion(name: &str, lang: Language) -> bool {
    let lower = name.to_ascii_lowercase();
    (name == "CHECK" && lang != Language::Zig)
        || (lower.contains("assert")
            && !["fail", "report", "handler", "impl"]
                .iter()
                .any(|part| lower.contains(part)))
}

pub fn assertion(f: &mut File, site: Node, arg: Option<Node>) {
    let Some(expr) = arg.map(unwrapped) else {
        return;
    };
    let constant = matches!(
        f.text(expr),
        "true" | "false" | "0" | "1" | "TRUE" | "FALSE"
    );
    let mut side_effect = false;
    walk(expr, |n| {
        if matches!(
            n.kind(),
            "assignment_expression" | "update_expression" | "new_expression" | "delete_expression"
        ) {
            side_effect = true;
        }
    });
    if constant {
        f.flag(
            site,
            "P10-5",
            "constant assertion cannot check an invariant",
        );
    } else if side_effect {
        f.flag(site, "P10-5", "assertion contains a visible side effect");
    } else if !f.test_file && !in_test(site) {
        f.stats.assertions += 1;
    }
}

fn member_call(f: &mut File, n: Node, name: &str) {
    let p = n.start_position();
    match f.lang {
        Language::Zig if !in_test(n) => match name {
            "alloc"
            | "allocSentinel"
            | "allocWithOptions"
            | "alignedAlloc"
            | "create"
            | "dupe"
            | "dupeZ"
            | "realloc"
            | "remap"
            | "resize"
            | "initCapacity"
            | "ensureTotalCapacity"
            | "ensureUnusedCapacity"
            | "append"
            | "appendSlice"
            | "toOwnedSlice"
            | "allocPrint" => memory(f, p, name, false),
            "free" | "destroy" => memory(f, p, name, true),
            _ => {}
        },
        Language::Cpp => match name {
            "push_back" | "push_front" | "emplace_back" | "emplace_front" | "reserve"
            | "resize" | "shrink_to_fit" | "allocate" => memory(f, p, name, false),
            "deallocate" => memory(f, p, name, true),
            _ => {}
        },
        _ => {}
    }
}

// Declarations provide return types even for functions defined elsewhere.
// Do not infer a result when an overload could return void.
pub fn signature<'a>(f: &mut File<'a>, n: Node, decl: Node) {
    let name = f.text(name_node(decl));
    let returns_value = n.child_by_field_name("type").is_some_and(|t| {
        !matches!(f.text(t), "void" | "auto") || decl.kind() == "pointer_declarator"
    });
    f.returns_value
        .entry(name)
        .and_modify(|v| *v &= returns_value)
        .or_insert(returns_value);
}

fn ignored_result(f: &File, name: &str) -> bool {
    if f.lang == Language::Zig {
        return false;
    }
    if let Some(known) = f.returns_value.get(name) {
        return *known;
    }
    matches!(
        name,
        "fopen"
            | "fclose"
            | "fflush"
            | "fread"
            | "fwrite"
            | "fgets"
            | "fseek"
            | "scanf"
            | "sscanf"
            | "fscanf"
            | "snprintf"
            | "vsnprintf"
            | "read"
            | "write"
            | "open"
            | "close"
            | "remove"
            | "rename"
            | "system"
            | "pthread_create"
            | "pthread_join"
    )
}

pub fn check<'a>(f: &mut File<'a>, n: Node<'a>, graph: &mut Graph<'a>) {
    let Some(callee) = n.child_by_field_name("function").map(unwrapped) else {
        return;
    };
    let id = name_node(callee);
    if !matches!(
        id.kind(),
        "identifier" | "field_identifier" | "operator_name"
    ) {
        return;
    }
    let name = f.text(id);
    let args = n.child_by_field_name("arguments").unwrap_or(n);
    let mut cursor = args.walk();
    let mut arguments = args
        .named_children(&mut cursor)
        .filter(|c| !c.is_extra() && *c != callee);
    if is_assertion(name, f.lang) {
        assertion(f, n, arguments.next());
        return;
    }
    let member = callee.kind() == "field_expression";
    if member {
        member_call(f, id, name);
        let receiver = callee
            .child_by_field_name("object")
            .or_else(|| callee.child_by_field_name("argument"));
        if !receiver.is_some_and(|r| matches!(f.text(r), "self" | "Self" | "this")) {
            return;
        }
    } else if f.lang != Language::Zig {
        c_call(f, id.start_position(), name);
        if name == "realpath"
            && arguments
                .nth(1)
                .is_some_and(|arg| matches!(f.text(arg), "NULL" | "nullptr" | "0"))
        {
            memory(f, id.start_position(), name, false);
        }
    }
    let target = f.functions.get(name).copied().flatten();
    if ancestors(n)
        .find(|p| p.kind() != "parenthesized_expression")
        .is_some_and(|p| p.kind() == "expression_statement")
        && ignored_result(f, name)
    {
        f.flag(id, "P10-7", format!("unchecked result of '{name}'"));
    }
    if target.is_none() {
        return;
    }
    let Some(caller) = ancestors(n).find(|p| {
        matches!(
            p.kind(),
            "function_definition" | "function_declaration" | "lambda_expression"
        )
    }) else {
        return;
    };
    if caller.kind() == "lambda_expression" {
        return;
    }
    let from = f.text(name_node(caller));
    if f.functions.get(from) == Some(&Some(caller)) {
        graph.edges.entry(from).or_default().push((name, id));
    }
}
