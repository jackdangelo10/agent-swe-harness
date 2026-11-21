//! The explain command: validate an AI-authored walkthrough against the semantic graph, so every
//! claim it makes is pinned to a construct that really exists and has not moved. The harness keeps
//! the AI overlay honest; it does not write the prose - an agent does that.

use std::collections::HashMap;

use anyhow::{Context, Result};
use serde::Deserialize;

use crate::cli::ExplainArgs;
use crate::config::HarnessConfig;
use crate::source;

/// A walkthrough: AI-authored prose explaining a system, pinned to real constructs.
#[derive(Debug, Deserialize)]
struct Walkthrough {
    /// The walkthrough's title.
    title: String,
    /// A one-paragraph summary (optional).
    #[serde(default)]
    #[allow(dead_code)] // part of the authored format; not needed for validation
    summary: String,
    /// The ordered steps that make up the explanation.
    #[serde(default)]
    steps: Vec<Step>,
}

/// One step of a walkthrough: a heading, prose, and the constructs it cites.
#[derive(Debug, Deserialize)]
struct Step {
    /// The step's heading.
    heading: String,
    /// The explanatory prose (optional; not validated, it is inference).
    #[serde(default)]
    #[allow(dead_code)] // the prose is AI inference; the harness validates only the citations
    prose: String,
    /// The constructs this step cites.
    #[serde(default)]
    refs: Vec<Reference>,
}

/// A citation of a construct: a file, optionally a symbol in it, optionally that symbol's line.
#[derive(Debug, Deserialize)]
struct Reference {
    /// The cited file's path (as the graph reports it).
    file: String,
    /// The cited symbol defined in that file (optional).
    #[serde(default)]
    symbol: Option<String>,
    /// The line the symbol is expected at, used to catch a moved construct (optional).
    #[serde(default)]
    line: Option<usize>,
}

/// A lookup from file path to its definitions: symbol name -> the lines it is defined at.
type Index = HashMap<String, HashMap<String, Vec<usize>>>;

/// The `explain` command: validate a walkthrough's citations against the semantic graph.
///
/// Returns `Ok(true)` only when every citation resolves to a real, in-place construct.
pub fn run(args: &ExplainArgs) -> Result<bool> {
    let text = std::fs::read_to_string(&args.walkthrough)
        .with_context(|| format!("reading {}", args.walkthrough.display()))?;
    let walkthrough: Walkthrough =
        serde_json::from_str(&text).with_context(|| format!("parsing {}", args.walkthrough.display()))?;
    let config = HarnessConfig::load(&args.config)?;
    let walk = source::gather(&args.paths, &config);
    let index = build_index(&super::build_graph(&walk.files));
    let problems = validate(&walkthrough, &index);
    report(&walkthrough, &problems);
    Ok(problems.is_empty())
}

/// Build the file -> symbol -> lines index from the graph.
fn build_index(graph: &super::SemanticGraph) -> Index {
    let mut index: Index = HashMap::new();
    for file in &graph.files {
        let symbols = index.entry(file.path.clone()).or_default();
        for definition in &file.definitions {
            symbols.entry(definition.name.clone()).or_default().push(definition.line);
        }
    }
    index
}

/// Validate every reference, returning a human-readable problem per unresolved or stale citation.
fn validate(walkthrough: &Walkthrough, index: &Index) -> Vec<String> {
    let mut problems = Vec::new();
    for step in &walkthrough.steps {
        for reference in &step.refs {
            if let Some(problem) = check_reference(reference, index) {
                problems.push(format!("step {:?}: {problem}", step.heading));
            }
        }
    }
    problems
}

/// Check one reference against the index, returning a problem description when it does not resolve.
fn check_reference(reference: &Reference, index: &Index) -> Option<String> {
    // Match the graph's normalized paths, so a `./`-prefixed citation still resolves.
    let file = reference.file.strip_prefix("./").unwrap_or(&reference.file);
    let symbols = match index.get(file) {
        Some(symbols) => symbols,
        None => return Some(format!("file {file:?} is not in the scanned source")),
    };
    // A file-only citation resolves as soon as the file exists.
    let symbol = reference.symbol.as_ref()?;
    let lines = match symbols.get(symbol) {
        Some(lines) => lines,
        None => return Some(format!("symbol {symbol:?} is not defined in {file:?}")),
    };
    // A given line must match one of the symbol's definition lines (catches a moved construct).
    match reference.line {
        Some(line) if !lines.contains(&line) => {
            Some(format!("symbol {symbol:?} in {file:?} has moved (cited line {line}, defined at {lines:?})"))
        }
        _ => None,
    }
}

/// Print the validation outcome.
fn report(walkthrough: &Walkthrough, problems: &[String]) {
    println!("walkthrough: {}", walkthrough.title);
    let total: usize = walkthrough.steps.iter().map(|step| step.refs.len()).sum();
    if problems.is_empty() {
        println!("all {total} citation(s) across {} step(s) resolve to real constructs", walkthrough.steps.len());
    } else {
        for problem in problems {
            println!("UNRESOLVED  {problem}");
        }
        println!("{} of {total} citation(s) do not resolve", problems.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reference fixture.
    fn reference(file: &str, symbol: Option<&str>, line: Option<usize>) -> Reference {
        Reference { file: file.to_string(), symbol: symbol.map(str::to_string), line }
    }

    /// An index with `Gate` defined at line 42 in src/verify.rs.
    fn index() -> Index {
        let mut symbols = HashMap::new();
        symbols.insert("Gate".to_string(), vec![42]);
        let mut index = Index::new();
        index.insert("src/verify.rs".to_string(), symbols);
        index
    }

    /// A citation resolves when the file, symbol, and line all match; a file-only citation too.
    #[test]
    fn resolving_citations_pass() {
        assert!(check_reference(&reference("src/verify.rs", Some("Gate"), Some(42)), &index()).is_none());
        assert!(check_reference(&reference("src/verify.rs", None, None), &index()).is_none());
    }

    /// A missing file, a missing symbol, or a moved line each produces a problem.
    #[test]
    fn unresolved_citations_are_flagged() {
        assert!(check_reference(&reference("nope.rs", None, None), &index()).is_some());
        assert!(check_reference(&reference("src/verify.rs", Some("Ghost"), None), &index()).is_some());
        assert!(check_reference(&reference("src/verify.rs", Some("Gate"), Some(1)), &index()).is_some());
    }

    /// The index is built from the graph's file definitions.
    #[test]
    fn index_is_built_from_the_graph() {
        let files = vec![source::source_file("a.py", "def run():\n    pass\n")];
        let built = build_index(&super::super::build_graph(&files));
        assert_eq!(built.get("a.py").and_then(|symbols| symbols.get("run")), Some(&vec![1]));
    }
}
