#!/usr/bin/env python3
"""Mechanical checks for the safe-the-unsafe rules that compilers and clang-tidy miss.

Usage: check_rules.py [--function-lines N] [--columns N] PATH...

Scans C (.c, .h), C++ (.cc, .cpp, .cxx, .hh, .hpp, .hxx) and Zig (.zig) files and reports:

  [TS]     lines longer than 100 columns ("Hard limit all line lengths ... to at most 100").
  [P10-4]  functions longer than 70 lines (TigerStyle's hard limit; P10 says "about 60").
  [P10-1]  goto, setjmp/longjmp, and possible direct recursion (C and Zig; for C++ use
           clang-tidy's misc-no-recursion, which understands overloads).
  [P10-3]  allocation sites (malloc/free/new/delete/make_unique, Zig allocator calls outside
           test blocks), alloca.
  [P10-5]  @setRuntimeSafety(false) in Zig.
  [P10-7]  `catch {}` in Zig.
  [P10-8]  macros with token pasting (##) or variable arguments.
  [P10-9]  function pointer types in Zig.
  [unsafe-string]  gets, strcpy, strcat, sprintf, vsprintf.

A finding is accepted when the same line or the line above carries a tag comment:
  SAFETY-DEVIATION(<rule>): <reason>     any rule
  SAFETY-INIT: <reason>                  allocation sites that run during initialization
  SAFETY-DEINIT: <reason>                deallocation sites that run during shutdown

It also prints an approximate assertion density (P10 rule 5 asks for an average of two per
function), counting any call whose name contains "assert" (plus CHECK in C/C++) and leaving
out test files and Zig test blocks. That figure is information, not a pass/fail check.

Function detection is a brace-matching heuristic, not a parser. Treat its findings as leads.
For C and C++, clang-tidy's readability-function-size is the authoritative length check.

Exit status: 0 when nothing was found, 1 when something was, 2 on usage errors.
"""

import argparse
import os
import re
import sys

LANG_BY_EXT = {
    ".c": "c", ".h": "c",
    ".cc": "cpp", ".cpp": "cpp", ".cxx": "cpp", ".hh": "cpp", ".hpp": "cpp", ".hxx": "cpp",
    ".zig": "zig",
}
SKIP_DIRS = {".git", ".zig-cache", "zig-cache", "zig-out", "node_modules", "build", "out"}

TAG_DEVIATION = "SAFETY-DEVIATION("
TAGS_ALLOCATION = ("SAFETY-INIT", "SAFETY-DEINIT", TAG_DEVIATION)

C_BANNED = [
    (re.compile(r"\bgoto\b"), "P10-1", "goto"),
    (re.compile(r"\b(?:sig)?(?:setjmp|longjmp)\s*\("), "P10-1", "setjmp/longjmp"),
    (re.compile(r"\b(?:__builtin_)?alloca\s*\("), "P10-3",
     "alloca: stack size depends on data"),
    (re.compile(r"\b(?:gets|strcpy|strcat|sprintf|vsprintf)\s*\("), "unsafe-string",
     "unbounded string function"),
    (re.compile(r"^\s*#\s*define\b.*(?:##|\.\.\.|__VA_ARGS__)"), "P10-8",
     "macro uses token pasting or variable arguments"),
]
C_ALLOCATION = re.compile(
    r"\b(?:malloc|calloc|realloc|aligned_alloc|posix_memalign|free|strdup|strndup|"
    r"asprintf|vasprintf|getline|getdelim)\s*\(")
CPP_ALLOCATION = re.compile(r"\b(?:make_unique|make_shared|allocate_shared)\b")
CPP_NEW_DELETE = re.compile(r"\b(new|delete)\b")
ZIG_BANNED = [
    (re.compile(r"@setRuntimeSafety\s*\(\s*false\s*\)"), "P10-5",
     "runtime safety checks disabled"),
    (re.compile(r"\bcatch\s*\{\s*\}"), "P10-7", "`catch {}` swallows the error"),
    (re.compile(r"\*\s*(?:const\s+)?fn\s*\("), "P10-9", "function pointer type"),
]
ZIG_ALLOCATION = re.compile(
    r"\.\s*(?:alloc|allocSentinel|alignedAlloc|create|dupe|dupeZ|realloc|remap)\s*\(")
# Any call whose name contains "assert" counts (assert, ASSERT, assert_always, static_assert,
# std.debug.assert), plus CHECK in C/C++, except the failure handlers themselves.
ASSERT_CALL = re.compile(r"\b(\w*(?:assert|ASSERT)\w*|CHECK)\s*\(")
ASSERT_HANDLER = re.compile(r"(?i)fail|report|handler|impl")
TEST_FILE = re.compile(r"(?:^test_|_test\.|\.test\.)")
C_KEYWORDS = {"if", "for", "while", "switch", "catch", "return", "sizeof", "do", "else"}


def strip_code(lines, lang):
    """Returns the lines with comments and string/char literal contents removed."""
    out = []
    in_block_comment = False
    for line in lines:
        if lang == "zig" and line.lstrip().startswith("\\\\"):
            out.append("")
            continue
        result = []
        index = 0
        count = len(line)
        while index < count:
            char = line[index]
            pair = line[index:index + 2]
            if in_block_comment:
                if pair == "*/":
                    in_block_comment = False
                    index += 2
                else:
                    index += 1
                continue
            if pair == "//":
                break
            if pair == "/*" and lang != "zig":
                in_block_comment = True
                index += 2
                continue
            if char in "\"'":
                end = index + 1
                while end < count and line[end] != char:
                    end += 2 if line[end] == "\\" else 1
                result.append(char + char)
                index = end + 1
                continue
            result.append(char)
            index += 1
        out.append("".join(result))
    return out


def tagged(raw_lines, line_index, tags):
    """True when the line or the line above carries one of the tags."""
    for candidate in (line_index, line_index - 1):
        if 0 <= candidate < len(raw_lines):
            if any(tag in raw_lines[candidate] for tag in tags):
                return True
    return False


def classify_block(header, lang):
    """Returns (kind, name) for the block a `{` opens, given the code before it."""
    text = " ".join(header.split())
    if lang == "zig":
        match = re.search(r"\bfn\s+(@\"[^\"]+\"|[A-Za-z_]\w*)\s*\(", text)
        if match and re.search(r"\)\s*type\s*$", text):
            return "type", None  # A generic type constructor: its body is a struct.
        if match:
            return "function", match.group(1)
        if re.match(r"test\b", text):
            return "test", None
        if re.search(r"\b(?:struct|enum|union|opaque)\b\s*(?:\([^)]*\))?\s*$", text):
            return "type", None
        return "other", None
    if re.search(r"(?:\bnamespace\b[\w:\s]*|\bextern\s*\"\"\s*)$", text):
        return "scope", None
    if re.search(r"\b(?:class|struct|union|enum)\b", text) and "(" not in text:
        return "type", None
    if "=" in re.sub(r"[=!<>]=", "", text) and not text.rstrip().endswith(")"):
        return "other", None
    trimmed = re.sub(r"\s*->\s*[^()]*$", "", text)
    trimmed = re.sub(r"(?:\s*\b(?:const|noexcept|override|final|volatile)\b|\s*&&?)+\s*$",
                     "", trimmed)
    if not trimmed.endswith(")"):
        return "other", None
    depth = 0
    for position in range(len(trimmed) - 1, -1, -1):
        depth += {")": 1, "(": -1}.get(trimmed[position], 0)
        if depth == 0:
            break
    match = re.search(r"([A-Za-z_~][\w:~]*)\s*$", trimmed[:position])
    if not match:
        return "other", None
    name = match.group(1).split("::")[-1]
    if name in C_KEYWORDS:
        return "other", None
    return "function", name


def find_blocks(code_lines, lang):
    """Returns the functions and test blocks found by brace matching."""
    blocks = []
    stack = []
    header = []
    header_line = None
    in_macro = False
    for line_index, line in enumerate(code_lines):
        if lang != "zig" and (in_macro or line.lstrip().startswith("#")):
            in_macro = line.rstrip().endswith("\\")
            continue
        for char in line:
            if char == "{":
                kind, name = classify_block("".join(header), lang)
                start = header_line if header_line is not None else line_index
                stack.append({"kind": kind, "name": name, "start": start,
                              "body": line_index})
                header, header_line = [], None
            elif char == "}":
                if stack:
                    block = stack.pop()
                    block["end"] = line_index
                    block["nested_in_function"] = any(
                        outer["kind"] in ("function", "other", "test") for outer in stack)
                    blocks.append(block)
                header, header_line = [], None
            elif char == ";":
                header, header_line = [], None
            else:
                if header_line is None and not char.isspace():
                    header_line = line_index
                header.append(char)
        header.append(" ")
    return blocks


def in_test_block(blocks, line_index):
    return any(block["kind"] == "test" and block["start"] <= line_index <= block["end"]
               for block in blocks)


def check_file(path, lang, function_lines_max, columns_max):
    with open(path, encoding="utf-8", errors="replace") as handle:
        raw_lines = handle.read().split("\n")
    code_lines = strip_code(raw_lines, lang)
    blocks = find_blocks(code_lines, lang)
    findings = []

    def report(line_index, rule, message, tags=(TAG_DEVIATION,)):
        if not tagged(raw_lines, line_index, tags):
            findings.append((path, line_index + 1, rule, message))

    for line_index, raw in enumerate(raw_lines):
        columns = len(raw.expandtabs(4))
        if columns > columns_max:
            report(line_index, "TS", "line is %d columns (limit %d)" % (columns, columns_max))
    for line_index, code in enumerate(code_lines):
        if lang in ("c", "cpp"):
            for pattern, rule, message in C_BANNED:
                if pattern.search(code):
                    report(line_index, rule, message)
            if C_ALLOCATION.search(code):
                report(line_index, "P10-3", "allocation site: tag SAFETY-INIT if init-only",
                       TAGS_ALLOCATION)
        if lang == "cpp":
            for match in CPP_NEW_DELETE.finditer(code):
                before = code[:match.start()].rstrip()
                if before.endswith("operator") or before.endswith("="):
                    continue
                report(line_index, "P10-3", "`%s`: tag SAFETY-INIT if init-only" %
                       match.group(1), TAGS_ALLOCATION)
            if CPP_ALLOCATION.search(code):
                report(line_index, "P10-3", "allocation site: tag SAFETY-INIT if init-only",
                       TAGS_ALLOCATION)
        if lang == "zig":
            for pattern, rule, message in ZIG_BANNED:
                if pattern.search(code):
                    report(line_index, rule, message)
            if ZIG_ALLOCATION.search(code) and not in_test_block(blocks, line_index):
                report(line_index, "P10-3", "allocation site: tag SAFETY-INIT if init-only",
                       TAGS_ALLOCATION)

    functions = [block for block in blocks if block["kind"] == "function"
                 and (lang == "zig" or not block["nested_in_function"])]
    for function in functions:
        length = function["end"] - function["start"] + 1
        if length > function_lines_max:
            report(function["start"], "P10-4", "function '%s' is %d lines (limit %d)" %
                   (function["name"], length, function_lines_max))
        if lang in ("c", "zig") and function["name"]:
            name = re.escape(function["name"])
            call = re.compile(r"(?:(?<![\w.>:])|\b(?:self|Self)\.)" + name + r"\s*\(")
            for line_index in range(function["body"], function["end"] + 1):
                text = code_lines[line_index]
                if line_index == function["body"]:
                    text = text[text.find("{") + 1:]
                if call.search(text):
                    report(line_index, "P10-1", "possible direct recursion in '%s'" %
                           function["name"])
                    break

    findings.sort(key=lambda finding: finding[1])
    if is_test_file(path):
        return findings, 0, 0  # Tests are not part of the assertion-density figure.
    asserts = 0
    for index, code in enumerate(code_lines):
        if in_test_block(blocks, index) or code.lstrip().startswith("#"):
            continue
        for name in ASSERT_CALL.findall(code):
            if name == "CHECK" and lang == "zig":
                continue
            if not ASSERT_HANDLER.search(name):
                asserts += 1
    return findings, len(functions), asserts


def is_test_file(path):
    parts = os.path.normpath(path).split(os.sep)
    return bool(TEST_FILE.search(parts[-1])) or any(part in ("test", "tests") for part in parts[:-1])


def collect(paths):
    for path in paths:
        if os.path.isfile(path):
            yield path
            continue
        for root, dirs, files in os.walk(path):
            dirs[:] = sorted(d for d in dirs if d not in SKIP_DIRS and not d.startswith("."))
            for name in sorted(files):
                if os.path.splitext(name)[1] in LANG_BY_EXT:
                    yield os.path.join(root, name)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("paths", nargs="+", help="files or directories to scan")
    parser.add_argument("--function-lines", type=int, default=70)
    parser.add_argument("--columns", type=int, default=100)
    options = parser.parse_args()

    findings_all, functions_total, asserts_total, files_total = [], 0, 0, 0
    for path in collect(options.paths):
        lang = LANG_BY_EXT.get(os.path.splitext(path)[1])
        if lang is None:
            continue
        findings, functions, asserts = check_file(path, lang, options.function_lines,
                                                  options.columns)
        findings_all.extend(findings)
        functions_total += functions
        asserts_total += asserts
        files_total += 1
    if files_total == 0:
        print("check_rules: no C, C++ or Zig files found", file=sys.stderr)
        return 2
    for path, line, rule, message in findings_all:
        print("%s:%d: [%s] %s" % (path, line, rule, message))
    density = (asserts_total / functions_total) if functions_total else 0.0
    print("summary: %d finding(s) in %d file(s); %d function(s), %d assertion(s), "
          "%.1f per function (approximate; P10 asks for an average of 2)" %
          (len(findings_all), files_total, functions_total, asserts_total, density))
    return 1 if findings_all else 0


if __name__ == "__main__":
    sys.exit(main())
