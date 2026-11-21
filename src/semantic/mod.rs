//! The semantic index: parse the active languages with tree-sitter and extract their constructs,
//! doc comments, import edges, and symbol-to-symbol reference edges. The deterministic,
//! generated-from-source layer that the spatial map and queries consume. Reference resolution is
//! name- and import-scoped, not scope-aware (see ADR 0008).

use anyhow::Result;
use tree_sitter::Language as TsLanguage;

use crate::cli::GraphArgs;
use crate::config::HarnessConfig;
use crate::lang::Language;
use crate::source::{self, SourceFile};

pub mod explain;
mod extract;
mod graph;
mod imports;
mod references;

pub use graph::SemanticGraph;

/// The tree-sitter language for a source language the index supports, or `None` when unsupported.
pub fn tree_sitter_language(language: Language) -> Option<TsLanguage> {
    match language {
        Language::Python => Some(tree_sitter_python::LANGUAGE.into()),
        Language::Rust => Some(tree_sitter_rust::LANGUAGE.into()),
        Language::GdScript => Some(tree_sitter_gdscript::LANGUAGE.into()),
        _ => None,
    }
}

/// Build the semantic graph (a node per supported file, with its definitions) over `files`.
pub fn build_graph(files: &[SourceFile]) -> SemanticGraph {
    graph::build(files)
}

/// The `graph` command: parse the scanned source and print its semantic graph as JSON.
///
/// `--symbols` emits the symbol index and `--packages` the package rollup; otherwise the
/// file-level graph. `--symbols` wins when both are set.
pub fn run(args: &GraphArgs) -> Result<bool> {
    let config = HarnessConfig::load(&args.config)?;
    let walk = source::gather(&args.paths, &config);
    let graph = build_graph(&walk.files);
    let json = if args.symbols {
        graph::symbol_index(&graph).to_json()?
    } else if args.packages {
        graph::aggregate(&graph).to_json()?
    } else {
        graph.to_json()?
    };
    println!("{json}");
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tree_sitter::Parser;

    /// Parse `source` as `language` and report whether it parsed without a syntax error.
    fn parses_clean(language: Language, source: &str) -> bool {
        let mut parser = Parser::new();
        let ts = tree_sitter_language(language).expect("a supported language");
        parser.set_language(&ts).expect("set the tree-sitter language");
        parser.parse(source, None).map(|tree| !tree.root_node().has_error()).unwrap_or(false)
    }

    /// Every priority language parses with the pinned core, confirming ABI compatibility.
    #[test]
    fn priority_languages_parse() {
        assert!(parses_clean(Language::Python, "def f():\n    return 1\n"));
        assert!(parses_clean(Language::Rust, "fn f() -> i32 { 1 }\n"));
        assert!(parses_clean(Language::GdScript, "func f():\n    return 1\n"));
    }

    /// An unsupported language has no tree-sitter grammar here.
    #[test]
    fn unsupported_language_has_no_grammar() {
        assert!(tree_sitter_language(Language::Go).is_none());
    }
}
