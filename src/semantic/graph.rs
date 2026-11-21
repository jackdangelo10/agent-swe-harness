//! The semantic graph data types and their JSON serialization: a node per supported source file,
//! each carrying the constructs it declares. The stable, versioned export the spatial map consumes.

use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::{Context, Result};
use serde::Serialize;

use crate::lang::Language;
use crate::source::SourceFile;

use super::references::Reference;
use super::{extract, imports, references};

/// The schema version of the emitted graph JSON; bumped when the export shape changes.
/// v1 was the node layer; v2 added `edges`; v3 adds each edge's `symbols` (used names); v4 adds
/// per-definition `doc`, per-file `blurb`, and symbol-to-symbol `references`.
const SCHEMA_VERSION: u32 = 4;

/// A single declared construct in a file: its name, kind, 1-based line, and doc comment.
#[derive(Debug, Serialize)]
pub struct Definition {
    /// The construct's declared name.
    pub name: String,
    /// The construct kind: function, class, struct, enum, trait, or module.
    pub kind: String,
    /// The 1-based line where the construct is declared.
    pub line: usize,
    /// The construct's doc comment (`///` or `##` lines above it), when present.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doc: Option<String>,
}

/// A file node: a source file, its module blurb, and the constructs it declares.
#[derive(Debug, Serialize)]
pub struct FileNode {
    /// The file's normalized path, used as the node id.
    pub path: String,
    /// The file's language name (python, rust, gdscript, ...).
    pub language: String,
    /// The file-level module blurb (Rust `//!` module-doc lines), when present.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blurb: Option<String>,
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
    /// Which of the target's symbols the source references (import-scoped heuristic; may be empty).
    pub symbols: Vec<String>,
}

/// The whole semantic graph: file nodes, the import edges, and symbol-to-symbol references.
#[derive(Debug, Serialize)]
pub struct SemanticGraph {
    /// The export schema version.
    pub schema_version: u32,
    /// One node per file whose language the index supports.
    pub files: Vec<FileNode>,
    /// Directed edges between files, resolved only to files present in the scan.
    pub edges: Vec<Edge>,
    /// Symbol-to-symbol reference edges (name- and import-scoped; see `references`).
    pub references: Vec<Reference>,
}

/// Build the graph: a node per supported file (with its definitions and blurb), the import edges,
/// and the symbol-to-symbol reference edges.
pub fn build(files: &[SourceFile]) -> SemanticGraph {
    // Index every scanned file so imports resolve only to files that actually exist.
    let index: HashSet<String> = files.iter().map(|file| normalize(&file.path.display().to_string())).collect();
    let mut nodes = Vec::new();
    let mut names: HashMap<String, HashSet<String>> = HashMap::new();
    // First pass: definitions become nodes, and the names per file feed usage resolution.
    for file in files {
        if let Some(definitions) = extract::definitions_in(file) {
            let path = normalize(&file.path.display().to_string());
            names.insert(path.clone(), definitions.iter().map(|definition| definition.name.clone()).collect());
            let blurb = extract::module_blurb(&file.content);
            nodes.push(FileNode { path, language: language_name(file.language).to_string(), blurb, definitions });
        }
    }
    // Second pass: import edges, each annotated with the target symbols the source uses.
    let mut edges = Vec::new();
    for file in files {
        let path = normalize(&file.path.display().to_string());
        edges.extend(imports::import_edges(file, &path, &index, &names));
    }
    // Third pass: symbol-to-symbol reference edges, scoped by the import edges just built.
    let references = references::reference_edges(files, &nodes, &edges);
    SemanticGraph { schema_version: SCHEMA_VERSION, files: nodes, edges, references }
}

/// Normalize a path for the export: strip a leading `./`. Shared with the reference resolver.
pub(super) fn normalize_path(path: &str) -> String {
    normalize(path)
}

impl SemanticGraph {
    /// Render the graph as pretty-printed JSON.
    pub fn to_json(&self) -> Result<String> {
        serde_json::to_string_pretty(self).context("serializing the semantic graph")
    }
}

/// The lowercase name of a language for the JSON `language` field (`unknown` when unset).
fn language_name(language: Option<Language>) -> &'static str {
    language.map(Language::name).unwrap_or("unknown")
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

/// One place a symbol is defined: its file, kind, and line.
#[derive(Debug, Serialize)]
pub struct SymbolOccurrence {
    /// The file the symbol is defined in.
    pub file: String,
    /// The construct kind (function, class, struct, ...).
    pub kind: String,
    /// The 1-based line of the definition.
    pub line: usize,
}

/// A symbol name and every place it is defined (more than one means the name is ambiguous).
#[derive(Debug, Serialize)]
pub struct Symbol {
    /// The symbol name.
    pub name: String,
    /// Every definition of that name across the scan.
    pub definitions: Vec<SymbolOccurrence>,
}

/// The symbol index: every definition keyed by name, for "where is X defined" navigation.
#[derive(Debug, Serialize)]
pub struct SymbolIndex {
    /// The export schema version (shared with the graph).
    pub schema_version: u32,
    /// Symbols sorted by name; each lists its definition sites.
    pub symbols: Vec<Symbol>,
}

/// Build the symbol index from a file graph: a fully accurate name -> definition-sites map.
pub fn symbol_index(graph: &SemanticGraph) -> SymbolIndex {
    let mut by_name: BTreeMap<String, Vec<SymbolOccurrence>> = BTreeMap::new();
    for file in &graph.files {
        for definition in &file.definitions {
            by_name.entry(definition.name.clone()).or_default().push(SymbolOccurrence {
                file: file.path.clone(),
                kind: definition.kind.clone(),
                line: definition.line,
            });
        }
    }
    let symbols = by_name
        .into_iter()
        .map(|(name, mut definitions)| {
            // Sort the sites so the output is deterministic regardless of walk order.
            definitions.sort_by(|a, b| (a.file.as_str(), a.line).cmp(&(b.file.as_str(), b.line)));
            Symbol { name, definitions }
        })
        .collect();
    SymbolIndex { schema_version: SCHEMA_VERSION, symbols }
}

impl SymbolIndex {
    /// Render the symbol index as pretty-printed JSON.
    pub fn to_json(&self) -> Result<String> {
        serde_json::to_string_pretty(self).context("serializing the symbol index")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::source_file as file;
    use std::path::PathBuf;


    /// The graph keeps supported files with their definitions, skips unsupported ones, and
    /// serializes to versioned JSON.
    #[test]
    fn builds_and_serializes() {
        let files = vec![file("src/a.py", "def f():\n    pass\n"), file("README.md", "# docs\n")];
        let graph = build(&files);
        assert_eq!(graph.schema_version, 4);
        assert_eq!(graph.files.len(), 1);
        assert_eq!(graph.files[0].language, "python");
        let json = graph.to_json().expect("json");
        assert!(json.contains("\"schema_version\": 4"));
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
        assert_eq!(packages.schema_version, 4);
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

    /// The symbol index keys definitions by name, listing every site; an ambiguous name lists all.
    #[test]
    fn symbol_index_groups_definitions_by_name() {
        // b.py is listed first so the (file, line) sort must reorder the sites to a.py, b.py.
        let files = vec![
            file("b.py", "def run():\n    pass\n"),
            file("a.py", "def run():\n    pass\nclass Thing:\n    pass\n"),
        ];
        let index = symbol_index(&build(&files));
        assert_eq!(index.schema_version, 4);
        // `run` is defined in both files; the sites come back sorted by (file, line).
        let run = index.symbols.iter().find(|symbol| symbol.name == "run").expect("run symbol");
        assert_eq!(run.definitions.len(), 2);
        assert_eq!((run.definitions[0].file.as_str(), run.definitions[0].line), ("a.py", 1));
        assert_eq!(run.definitions[1].file, "b.py");
        // `Thing` is defined once, as a class.
        let thing = index.symbols.iter().find(|symbol| symbol.name == "Thing").expect("Thing symbol");
        assert_eq!((thing.definitions.len(), thing.definitions[0].kind.as_str()), (1, "class"));
    }
}
