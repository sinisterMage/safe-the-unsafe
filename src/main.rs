mod analysis;
mod calls;
mod preprocessor;
mod rules;

use analysis::{Finding, Stats};
use clap::{Parser, ValueEnum};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Parser)]
#[command(version, about)]
struct Options {
    /// Source files or directories to scan
    #[arg(required = true)]
    paths: Vec<PathBuf>,
    /// Maximum physical lines per function
    #[arg(long, default_value = "70")]
    function_lines: NonZeroUsize,
    /// Maximum columns per line (tabs advance to the next multiple of four)
    #[arg(long, default_value = "100")]
    columns: NonZeroUsize,
    /// Override language detection, e.g. for C++ .h files
    #[arg(long, value_enum)]
    language: Option<Language>,
    /// Select diagnostic output
    #[arg(long, value_enum, default_value = "text")]
    format: Format,
}

#[derive(Clone, Copy, ValueEnum)]
enum Format {
    Text,
    Json,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, ValueEnum)]
enum Language {
    C,
    Cpp,
    Zig,
}

impl Language {
    fn detect(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()? {
            "c" | "h" => Some(Self::C),
            "C" | "H" | "cc" | "cpp" | "cxx" | "hh" | "hpp" | "hxx" | "ipp" | "tpp" => {
                Some(Self::Cpp)
            }
            "zig" => Some(Self::Zig),
            _ => None,
        }
    }

    fn parser(self) -> tree_sitter::Parser {
        let grammar = match self {
            Self::C => tree_sitter_c::LANGUAGE,
            Self::Cpp => tree_sitter_cpp::LANGUAGE,
            Self::Zig => tree_sitter_zig::LANGUAGE,
        };
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&grammar.into())
            .expect("incompatible bundled grammar");
        parser
    }
}

#[derive(Default, Serialize)]
struct Report {
    findings: Vec<Finding>,
    summary: Stats,
    errors: Vec<String>,
}

impl Report {
    fn print(&self, format: Format) {
        if matches!(format, Format::Json) {
            println!(
                "{}",
                serde_json::to_string(self).expect("serializable report")
            );
            return;
        }
        for error in &self.errors {
            eprintln!("check-rules: {error}");
        }
        for f in &self.findings {
            println!(
                "{}:{}:{}: [{}] {}",
                f.path, f.line, f.column, f.rule, f.message
            );
        }
        let s = &self.summary;
        println!(
            "summary: {} finding(s) in {} file(s); {} function(s), {} assertion(s), {:.1} per function (approximate; P10 asks for an average of 2)",
            self.findings.len(),
            s.files,
            s.functions,
            s.assertions,
            s.assertions_per_function
        );
    }
}

fn skip_directory(name: &str) -> bool {
    name.starts_with('.')
        || matches!(
            name,
            "zig-cache" | "zig-out" | "node_modules" | "build" | "out" | "target"
        )
}

// Key by canonical path to avoid scanning overlapping inputs twice. Preserve the
// spelling of the first path for diagnostics. Do not follow directory symlinks.
fn collect(options: &Options, errors: &mut Vec<String>) -> BTreeMap<PathBuf, (PathBuf, Language)> {
    let mut files = BTreeMap::new();
    let mut pending: Vec<_> = options
        .paths
        .iter()
        .rev()
        .map(|p| (p.clone(), true))
        .collect();
    while let Some((path, explicit)) = pending.pop() {
        let result = (|| -> std::io::Result<()> {
            let meta = if explicit {
                path.metadata()?
            } else {
                path.symlink_metadata()?
            };
            if meta.is_dir() {
                if explicit
                    || !skip_directory(&path.file_name().unwrap_or_default().to_string_lossy())
                {
                    for entry in fs::read_dir(&path)? {
                        match entry {
                            Ok(entry) => pending.push((entry.path(), false)),
                            Err(e) => errors.push(format!("{}: {e}", path.display())),
                        }
                    }
                }
            } else if meta.is_file() {
                if let Some(language) =
                    Language::detect(&path).or(options.language.filter(|_| explicit))
                {
                    files
                        .entry(path.canonicalize()?)
                        .or_insert_with(|| (path.clone(), options.language.unwrap_or(language)));
                } else if explicit {
                    errors.push(format!(
                        "{}: unsupported extension, use --language",
                        path.display()
                    ));
                }
            } else if explicit {
                errors.push(format!(
                    "{}: expected a regular file or directory",
                    path.display()
                ));
            }
            Ok(())
        })();
        if let Err(e) = result {
            errors.push(format!("{}: {e}", path.display()));
        }
    }
    files
}

fn main() -> ExitCode {
    let options = Options::parse();
    let mut report = Report::default();
    let files = collect(&options, &mut report.errors);
    if files.is_empty() && report.errors.is_empty() {
        report.errors.push("no C, C++ or Zig files found".into());
    }
    let mut parsers = HashMap::new();
    for (path, lang) in files.into_values() {
        let source = match fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => {
                report.errors.push(format!("{}: {e}", path.display()));
                continue;
            }
        };
        let parser = parsers.entry(lang).or_insert_with(|| lang.parser());
        let Some(tree) = parser.parse(&source, None) else {
            report
                .errors
                .push(format!("{}: parsing failed", path.display()));
            continue;
        };
        analysis::scan(
            &path,
            lang,
            &source,
            tree.root_node(),
            &options,
            &mut report,
        );
    }
    report.findings.sort_by(|a, b| {
        (&a.path, a.line, a.column, a.rule).cmp(&(&b.path, b.line, b.column, b.rule))
    });
    report.errors.sort();
    let s = &mut report.summary;
    s.findings = report.findings.len();
    if s.functions > 0 {
        s.assertions_per_function = s.assertions as f64 / s.functions as f64;
    }
    report.print(options.format);
    if !report.errors.is_empty() {
        ExitCode::from(2)
    } else if report.findings.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
