use crate::Language;
use crate::analysis::{File, ancestors, name_node, unwrapped, walk};
use crate::calls;
use tree_sitter::Node;

fn has_child(n: Node, kind: &str) -> bool {
    n.children(&mut n.walk()).any(|c| c.kind() == kind)
}

pub fn declaration<'a>(f: &mut File<'a>, n: Node<'a>) {
    let global = !ancestors(n).any(|a| {
        matches!(
            a.kind(),
            "block"
                | "compound_statement"
                | "field_declaration_list"
                | "struct_declaration"
                | "parameter_list"
        )
    });
    if n.kind() == "enumerator" {
        if let Some(id) = n.child_by_field_name("name") {
            f.record_constant(n, f.text(id));
        }
        return;
    }
    if f.lang == Language::Zig {
        if has_child(n, "const")
            && let Some(id) = n.named_child(0)
            && n.named_children(&mut n.walk())
                .filter(|c| !c.is_extra())
                .last()
                .is_some_and(|value| {
                    matches!(
                        value.kind(),
                        "integer" | "identifier" | "binary_expression" | "parenthesized_expression"
                    ) && value != id
                        && fixed(f, value)
                })
        {
            f.record_constant(n, f.text(id));
        } else if global && has_child(n, "var") && !has_child(n, "extern") {
            f.flag(n, "P10-6", "review scope of mutable global variable");
        }
        return;
    }
    let constant = n.named_children(&mut n.walk()).any(|c| {
        c.kind() == "type_qualifier" && matches!(f.text(c), "const" | "constexpr" | "consteval")
    });
    let external = n
        .named_children(&mut n.walk())
        .any(|c| c.kind() == "storage_class_specifier" && f.text(c) == "extern");
    for d in n.children_by_field_name("declarator", &mut n.walk()) {
        let decl = d
            .child_by_field_name("declarator")
            .filter(|_| d.kind() == "init_declarator")
            .unwrap_or(d);
        if decl.kind() == "function_declarator"
            || (decl.kind() == "pointer_declarator"
                && decl
                    .child_by_field_name("declarator")
                    .is_some_and(|p| p.kind() == "function_declarator"))
        {
            calls::signature(f, n, decl);
            continue;
        }
        if constant {
            if d.child_by_field_name("value")
                .is_some_and(|value| fixed(f, value))
            {
                f.record_constant(n, f.text(name_node(decl)));
            }
        } else if global && !external {
            f.flag(decl, "P10-6", "review scope of mutable global variable");
        }
    }
}

// Syntactic evidence of a limit, not a proof that an induction variable progresses.
fn fixed(f: &File, n: Node) -> bool {
    if unwrapped(n).kind() == "sizeof_expression" {
        return true;
    }
    let mut valid = true;
    walk(n, |item| match item.kind() {
        "identifier" | "field_identifier" => {
            let s = f.text(item);
            valid &= ancestors(item).any(|p| f.constants.contains(&(p.id(), s)))
                || s.chars().all(|c| !c.is_lowercase())
                || s.ends_with("_max")
                || s.ends_with("_limit")
                || s.starts_with("max_");
        }
        "null"
        | "call_expression"
        | "builtin_function"
        | "update_expression"
        | "assignment_expression" => valid = false,
        _ => {}
    });
    valid
}

fn counter_and_limit(f: &File, counter: Node, limit: Node) -> bool {
    matches!(
        unwrapped(counter).kind(),
        "identifier" | "field_expression" | "update_expression"
    ) && !fixed(f, counter)
        && fixed(f, limit)
        && !matches!(
            f.text(unwrapped(limit)),
            "EOF" | "NULL" | "nullptr" | "null"
        )
}

fn bounded(f: &File, condition: Node) -> bool {
    let mut pending = vec![condition];
    while let Some(expr) = pending.pop() {
        let n = unwrapped(expr);
        if matches!(f.text(n), "0" | "false") {
            return true;
        }
        if n.kind() != "binary_expression" {
            continue;
        }
        let (Some(left), Some(right)) = (
            n.child_by_field_name("left"),
            n.child_by_field_name("right"),
        ) else {
            continue;
        };
        let op = n
            .child_by_field_name("operator")
            .or_else(|| left.next_sibling());
        match op.map(|op| f.text(op)) {
            Some("&&" | "and") => pending.extend([left, right]),
            Some("<" | "<=" | ">" | ">=" | "!=")
                if counter_and_limit(f, left, right) || counter_and_limit(f, right, left) =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

fn check_loop(f: &mut File, n: Node) {
    if f.lang == Language::Zig && matches!(n.kind(), "for_statement" | "for_expression") {
        // A slice or a second iterable can bound an open 0.. index range.
        let inputs = n
            .named_children(&mut n.walk())
            .take_while(|c| c.kind() != "payload")
            .filter(|c| !c.is_extra())
            .collect::<Vec<_>>();
        let [range] = inputs.as_slice() else {
            return;
        };
        if range.kind() != "range_expression"
            || range
                .child_by_field_name("right")
                .is_some_and(|r| fixed(f, r))
        {
            return;
        }
    } else if n
        .child_by_field_name("condition")
        .is_some_and(|c| bounded(f, c))
    {
        return;
    }
    f.flag(
        n,
        "P10-2",
        "loop has no obvious fixed bound, add a cap or justify it",
    );
}

fn pointer(f: &mut File, n: Node) {
    let nested = n.named_children(&mut n.walk()).any(|child| {
        matches!(
            child.kind(),
            "pointer_type" | "pointer_declarator" | "abstract_pointer_declarator"
        )
    });
    if nested {
        f.flag(n, "P10-9", "multiple levels of pointer indirection");
    } else if has_child(n, "function_signature")
        || n.parent().is_some_and(|p| {
            matches!(
                p.kind(),
                "parenthesized_declarator" | "abstract_parenthesized_declarator"
            ) && p.parent().is_some_and(|outer| {
                matches!(
                    outer.kind(),
                    "function_declarator" | "abstract_function_declarator"
                )
            })
        })
    {
        f.flag(n, "P10-9", "function pointer type");
    } else if n.parent().is_some_and(|p| {
        p.kind() == "type_definition"
            || (p.kind() == "type_descriptor"
                && p.parent().is_some_and(|a| a.kind() == "alias_declaration"))
    }) {
        f.flag(n, "P10-9", "type alias hides a pointer");
    } else if f.lang == Language::Zig && f.text(n).starts_with("[*") {
        f.flag(
            n,
            "P10-9",
            "many-item or C pointer has no length, prefer a slice",
        );
    }
}

pub fn check(f: &mut File, n: Node) {
    match n.kind() {
        "goto_statement" => f.flag(n, "P10-1", "goto"),
        "throw_statement" | "throw_expression" => f.flag(
            n,
            "P10-1",
            "throw transfers control non-locally and may allocate",
        ),
        "for_statement" | "while_statement" | "do_statement" | "for_expression"
        | "while_expression" => check_loop(f, n),
        "new_expression" => calls::memory(f, n.start_position(), "new", false),
        "delete_expression" => calls::memory(f, n.start_position(), "delete", true),
        "qualified_identifier"
            if f.lang == Language::Cpp
                && n.child_by_field_name("scope")
                    .is_some_and(|s| f.text(s) == "std")
                && n.child_by_field_name("name").is_some_and(|s| {
                    s.kind() == "template_type"
                        && s.child_by_field_name("name")
                            .is_some_and(|id| f.text(id) == "function")
                }) =>
        {
            calls::memory(f, n.start_position(), "std::function", false)
        }
        "array_declarator"
            if n.child_by_field_name("size")
                .is_some_and(|size| !fixed(f, size))
                && ancestors(n).any(|a| a.kind() == "compound_statement") =>
        {
            f.flag(n, "P10-3", "possible variable-length array on the stack")
        }
        "static_assert_declaration" => calls::assertion(f, n, n.child_by_field_name("condition")),
        "builtin_function"
            if n.named_child(0)
                .is_some_and(|b| f.text(b) == "@setRuntimeSafety") =>
        {
            if n.named_children(&mut n.walk())
                .find(|c| c.kind() == "arguments")
                .is_some_and(|args| {
                    args.named_children(&mut args.walk())
                        .any(|arg| f.text(unwrapped(arg)) == "false")
                })
            {
                f.flag(n, "P10-5", "runtime safety checks disabled");
            }
        }
        "binary_expression" | "catch_expression"
            if f.lang == Language::Zig
                && has_child(n, "unreachable")
                && (n.kind() == "catch_expression" || has_child(n, "orelse")) =>
        {
            if !f.test_file && !crate::analysis::in_test(n) {
                f.stats.assertions += 1;
            }
        }
        "catch_expression" => {
            if n.named_children(&mut n.walk()).any(|b| {
                b.kind() == "block" && b.named_children(&mut b.walk()).all(|c| c.is_extra())
            }) {
                f.flag(n, "P10-7", "empty catch block swallows the error");
            }
        }
        "pointer_declarator" | "abstract_pointer_declarator" | "pointer_type" => pointer(f, n),
        "pointer_expression"
            if f.text(n).starts_with('*')
                && n.child_by_field_name("argument")
                    .map(unwrapped)
                    .is_some_and(|a| {
                        a.kind() == "pointer_expression" && f.text(a).starts_with('*')
                    }) =>
        {
            f.flag(n, "P10-9", "multiple levels of dereferencing")
        }
        "field_expression"
            if has_child(n, "->")
                && n.child_by_field_name("argument")
                    .is_some_and(|a| has_child(a, "->")) =>
        {
            f.flag(n, "P10-9", "chained pointer dereferences")
        }
        _ => {}
    }
}
