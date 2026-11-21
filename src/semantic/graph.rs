//! The semantic graph data types and their JSON serialization: a node per supported source file,
//! each carrying the constructs it declares. The stable, versioned export the spatial map consumes.

use std::collections::{BTreeMap, HashSet};

use anyhow::{Context, Result};
use serde::Serialize;

use crate::lang::Language;
use crate::source::SourceFile;

use super::{extract, imports};

/// The schema version of the emitted graph JSON; bumped when the export shape changes.
/// v1 was the node layer; v2 adds the `edges` field.
const SCHEMA_VERSION: u32 = 2;

/// A single declared construct in a file: its name, kind, and 1-based line.
#[derive(Debug, Serialize)]
pub struct Definition {
    /// The construct's declared name.
    pub name: String,
    /// The construct kind: function, class, struct, enum, trait, or module.
    pub kind: String,
    /// The 1-based line where the construct is declared.
    pub line: usize,
}

/// A file node: a source file and the constructs it declares.
#[derive(Debug, Serialize)]
pub struct FileNode {
    /// The file's normalized path, used as the node id.
    pub path: String,
    /// The file's language name (python, rust, gdscript, ...).
    pub language: String,
    /// The constructs declared in the file.
    pub definitions: Vec<Definition>,
}

/// A directed import edge: `from` references `to`. `kind` names the reference form.
#[derive(Debug, Serialize)]
pub struct Edge {
    /// The importing file's normalized path.
    pub from: String,
    /// The referenced file's normalized path (always a file present in the scan).
    pub to: String,
    /// The reference form: import, mod, preload, or extends.
    pub kind: String,
}

/// The whole semantic graph: a versioned set of file nodes and the import edges between them.
#[derive(Debug, Serialize)]
pub struct SemanticGraph {
    /// The export schema version.
    pub schema_version: u32,
    /// One node per file whose language the index supports.
    pub files: Vec<FileNode>,
    /// Directed edges between files, resolved only to files present in the scan.
    pub edges: Vec<Edge>,
}

/// Build the graph: a node per supported file (with its definitions) and the import edges.
pub fn build(files: &[SourceFile]) -> SemanticGraph {
    // Index every scanned file so imports resolve only to files that actually exist.
    let index: HashSet<String> = files.iter().map(|file| normalize(&file.path.display().to_string())).collect();
    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    for file in files {
        let path = normalize(&file.path.display().to_string());
        // Supported files become nodes; unsupported ones (docs, config) are skipped.
        if let Some(definitions) = extract::definitions_in(file) {
            nodes.push(FileNode { path: path.clone(), language: language_name(file.language).to_string(), definitions });
        }
        edges.extend(imports::import_edges(file, &path, &index));
    }
    SemanticGraph { schema_version: SCHEMA_VERSION, files: nodes, edges }
}

impl SemanticGraph {
    /// Render the graph as pretty-printed JSON.
    pub fn to_json(&self) -> Result<String> {
        serde_json::to_string_pretty(self).context("serializing the semantic graph")
    }
}

/// The lowercase name of a language for the JSON `language` field.
fn language_name(language: Option<Language>) -> &'static str {
    match language {
        Some(Language::Python) => "python",
        Some(Language::Rust) => "rust",
        Some(Language::GdScript) => "gdscript",
        Some(Language::TypeScript) => "typescript",
        Some(Language::Go) => "go",
        _ => "unknown",
    }
}

/// Normalize a path for the export: strip a leading `./`.
fn normalize(path: &str) -> String {
    path.strip_prefix("./").unwrap_or(path).to_string()
}

/// A package node: a directory and the totals of the files it directly contains.
#[derive(Debug, Serialize)]
pub struct Package {
    /// The directory path (the package id).
    pub path: String,
    /// How many scanned files the directory directly contains.
    pub files: usize,
    /// The total constructs declared across those files.
    pub definitions: usize,
}

/// A weighted directed edge: the count of file edges crossing from one package to another.
#[derive(Debug, Serialize)]
pub struct PackageEdge {
    /// The importing package.
    pub from: String,
    /// The imported package.
    pub to: String,
    /// How many file-level edges this package edge aggregates.
    pub weight: usize,
}

/// The package-level view: directories as nodes, with aggregated cross-package edges.
#[derive(Debug, Serialize)]
pub struct PackageGraph {
    /// The export schema version (shared with the file-level graph).
    pub schema_version: u32,
    /// One node per directory that directly contains a scanned file.
    pub packages: Vec<Package>,
    /// Weighted edges between packages (intra-package edges are dropped).
    pub edges: Vec<PackageEdge>,
}

/// Aggregate a file-level graph into a package-level one by rolling files up to their directory.
pub fn aggregate(graph: &SemanticGraph) -> PackageGraph {
    // BTreeMap keeps the output deterministically ordered.
    let mut totals: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for file in &graph.files {
        let entry = totals.entry(package_of(&file.path)).or_insert((0, 0));
        entry.0 += 1;
        entry.1 += file.definitions.len();
    }
    let mut weights: BTreeMap<(String, String), usize> = BTreeMap::new();
    for edge in &graph.edges {
        let (from, to) = (package_of(&edge.from), package_of(&edge.to));
        // Only cross-package edges form the package dependency graph.
        if from != to {
            *weights.entry((from, to)).or_insert(0) += 1;
        }
    }
    PackageGraph {
        schema_version: SCHEMA_VERSION,
        packages: totals.into_iter().map(|(path, (files, definitions))| Package { path, files, definitions }).collect(),
        edges: weights.into_iter().map(|((from, to), weight)| PackageEdge { from, to, weight }).collect(),
    }
}

impl PackageGraph {
    /// Render the package graph as pretty-printed JSON.
    pub fn to_json(&self) -> Result<String> {
        serde_json::to_string_pretty(self).context("serializing the package graph")
    }
}

/// The package (directory) a file path belongs to; the empty string for a root-level file.
fn package_of(path: &str) -> String {
    match path.rfind('/') {
        Some(index) => path[..index].to_string(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Build a source file fixture.
    fn file(path: &str, content: &str) -> SourceFile {
        SourceFile { path: PathBuf::from(path), content: content.to_string(), language: Language::from_path(std::path::Path::new(path)) }
    }

    /// The graph keeps supported files with their definitions, skips unsupported ones, and
    /// serializes to versioned JSON.
    #[test]
    fn builds_and_serializes() {
        let files = vec![file("src/a.py", "def f():\n    pass\n"), file("README.md", "# docs\n")];
        let graph = build(&files);
        assert_eq!(graph.schema_version, 2);
        assert_eq!(graph.files.len(), 1);
        assert_eq!(graph.files[0].language, "python");
        let json = graph.to_json().expect("json");
        assert!(json.contains("\"schema_version\": 2"));
        assert!(json.contains("\"name\": \"f\""));
    }

    /// A supported file with no definitions still becomes a node (an empty module).
    #[test]
    fn supported_empty_file_is_a_node() {
        let graph = build(&[file("src/empty.py", "# just a comment\n")]);
        assert_eq!(graph.files.len(), 1);
        assert!(graph.files[0].definitions.is_empty());
    }

    /// Files roll up to package nodes, and a cross-package import becomes a weighted package edge.
    #[test]
    fn aggregates_files_into_package_graph() {
        let files = vec![
            file("src/a.py", "def f():\n    pass\n"),
            file("src/sub/b.py", "import src.a\ndef g():\n    pass\n"),
        ];
        let packages = aggregate(&build(&files));
        assert_eq!(packages.schema_version, 2);
        assert!(packages.packages.iter().any(|package| package.path == "src" && package.files == 1));
        assert!(packages.packages.iter().any(|package| package.path == "src/sub" && package.definitions == 1));
        // The cross-package import (src/sub -> src) is one weighted edge; intra-package edges drop.
        assert_eq!(packages.edges.len(), 1);
        assert_eq!((packages.edges[0].from.as_str(), packages.edges[0].to.as_str(), packages.edges[0].weight), ("src/sub", "src", 1));
    }

    /// An intra-package import yields no package edge, and parallel cross-package edges sum.
    #[test]
    fn package_edges_drop_intra_and_sum_weight() {
        let files = vec![
            file("src/a.py", "import src.b\ndef fa():\n    pass\n"), // intra: src -> src, dropped
            file("src/b.py", "def fb():\n    pass\n"),
            file("pkg/x.py", "import src.a\nimport src.b\ndef fx():\n    pass\n"), // pkg -> src twice
        ];
        let packages = aggregate(&build(&files));
        // The only package edge is pkg -> src, weighted 2 (two file imports), no self-edge.
        assert_eq!(packages.edges.len(), 1);
        let edge = &packages.edges[0];
        assert_eq!((edge.from.as_str(), edge.to.as_str(), edge.weight), ("pkg", "src", 2));
    }
}
