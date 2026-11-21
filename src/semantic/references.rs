//! Symbol-to-symbol reference resolution: for each definition, the other definitions it uses -
//! the Cmd+click go-to-definition graph. Each identifier use is attributed to the definition it
//! sits in and resolved to a defining symbol: same file first, then an imported file, then a
//! globally unique match. Name- and import-scoped, not scope-aware (see ADR 0008), so a local name
//! that collides with a symbol can still mis-resolve; comments and strings never count, because
//! only tree-sitter identifier nodes are considered.

use std::collections::{BTreeSet, HashMap, HashSet};

use serde::Serialize;

use crate::source::SourceFile;

use super::extract;
use super::graph::{normalize_path, Edge, FileNode};

/// Keywords, primitives, and common std names that are almost never the reference a reader means;
/// skipping them keeps the graph about the codebase's own symbols rather than the language's.
const STOP: &[&str] = &[
    "self", "super", "crate", "mut", "let", "fn", "pub", "use", "mod", "match", "if", "else",
    "for", "while", "loop", "return", "move", "ref", "as", "in", "impl", "struct", "enum", "trait",
    "type", "const", "static", "where", "dyn", "async", "await", "box", "Some", "None", "Ok", "Err",
    "Vec", "String", "str", "bool", "u8", "u16", "u32", "u64", "usize", "i8", "i16", "i32", "i64",
    "isize", "f32", "f64", "true", "false", "Self", "Option", "Result", "HashMap", "HashSet",
];

/// A resolved symbol-to-symbol reference: `from_symbol` in `from_file` uses `to_symbol` in
/// `to_file`. The edge the spatial map draws and lets the reader click to jump along.
#[derive(Debug, Serialize)]
pub struct Reference {
    /// The path of the file the use appears in.
    pub from_file: String,
    /// The name of the definition the use sits inside.
    pub from_symbol: String,
    /// The path of the file the used symbol is defined in.
    pub to_file: String,
    /// The name of the used symbol.
    pub to_symbol: String,
}

/// Build the symbol-to-symbol reference edges for a scan, scoped by the already-resolved imports.
///
/// `files` are the parsed sources, `nodes` their definitions, and `edges` the import edges used to
/// scope resolution. Returns the references sorted deterministically, with self-references dropped.
pub fn reference_edges(files: &[SourceFile], nodes: &[FileNode], edges: &[Edge]) -> Vec<Reference> {
    // name -> the files that define it, so a use can resolve to a defining file.
    let mut by_name: HashMap<&str, Vec<&str>> = HashMap::new();
    for node in nodes {
        for definition in &node.definitions {
            by_name.entry(definition.name.as_str()).or_default().push(node.path.as_str());
        }
    }
    // from-file -> the files it imports, so resolution can prefer an imported file.
    let mut imports: HashMap<&str, HashSet<&str>> = HashMap::new();
    for edge in edges {
        imports.entry(edge.from.as_str()).or_default().insert(edge.to.as_str());
    }
    // path -> its definitions sorted by line, so a use's owning definition is a lookup.
    let mut sorted: HashMap<&str, Vec<(&str, usize)>> = HashMap::new();
    for node in nodes {
        let mut defs: Vec<(&str, usize)> = node.definitions.iter().map(|d| (d.name.as_str(), d.line)).collect();
        defs.sort_by_key(|&(_, line)| line);
        sorted.insert(node.path.as_str(), defs);
    }

    let mut found: BTreeSet<(String, String, String, String)> = BTreeSet::new();
    for file in files {
        let path = normalize_path(&file.path.display().to_string());
        let defs = match sorted.get(path.as_str()) {
            Some(defs) if !defs.is_empty() => defs,
            _ => continue,
        };
        for (name, line) in extract::identifier_uses(file) {
            if name.len() < 3 || STOP.contains(&name.as_str()) {
                continue;
            }
            let owner = match owner_of(line, defs) {
                Some(owner) => owner,
                None => continue,
            };
            // A symbol referencing itself (including recursion) is not a navigable edge.
            if name == owner {
                continue;
            }
            if let Some(target) = resolve(&name, &path, &imports, &by_name) {
                found.insert((path.clone(), owner.to_string(), target.to_string(), name));
            }
        }
    }
    found
        .into_iter()
        .map(|(from_file, from_symbol, to_file, to_symbol)| Reference { from_file, from_symbol, to_file, to_symbol })
        .collect()
}

/// The definition a use on `line` belongs to: the one with the greatest declaration line at or
/// above it. `None` when the use precedes the first definition (a file-level use).
fn owner_of<'a>(line: usize, sorted_defs: &[(&'a str, usize)]) -> Option<&'a str> {
    sorted_defs.iter().rev().find(|&&(_, def_line)| def_line <= line).map(|&(name, _)| name)
}

/// Resolve a used name to the file that defines it: same file, then an imported file (the lowest
/// path when several match), then a globally unique definition; `None` when it cannot be pinned.
fn resolve<'a>(name: &str, from: &str, imports: &HashMap<&str, HashSet<&str>>, by_name: &HashMap<&str, Vec<&'a str>>) -> Option<&'a str> {
    let candidates = by_name.get(name)?;
    if let Some(same) = candidates.iter().find(|&&file| file == from) {
        return Some(same);
    }
    if let Some(imported) = imports.get(from) {
        let mut matches: Vec<&str> = candidates.iter().copied().filter(|file| imported.contains(file)).collect();
        if !matches.is_empty() {
            matches.sort();
            return Some(matches[0]);
        }
    }
    if candidates.len() == 1 {
        return Some(candidates[0]);
    }
    None
}

#[cfg(test)]
mod tests {
    use crate::semantic::graph::build;
    use crate::source::source_file as file;

    /// A call to a function defined in the same file becomes a same-file reference edge.
    #[test]
    fn resolves_a_same_file_call() {
        let graph = build(&[file("src/a.rs", "/// h\nfn helper() {}\n/// c\nfn caller() { helper(); }\n")]);
        assert!(graph.references.iter().any(|r| r.from_symbol == "caller" && r.to_symbol == "helper" && r.from_file == "src/a.rs" && r.to_file == "src/a.rs"));
    }

    /// A use of a type defined in an imported module resolves across files via the import edge.
    #[test]
    fn resolves_an_imported_symbol() {
        let files = vec![
            file("src/lib.rs", "mod thing;\n/// u\nfn use_it() { let _x = Thing; }\n"),
            file("src/thing.rs", "/// t\npub struct Thing;\n"),
        ];
        let graph = build(&files);
        assert!(graph.references.iter().any(|r| r.from_symbol == "use_it" && r.to_symbol == "Thing" && r.to_file == "src/thing.rs"));
    }

    /// A recursive call (a symbol using its own name) is never emitted as a reference.
    #[test]
    fn drops_self_reference() {
        let graph = build(&[file("src/r.rs", "/// rec\nfn countdown(n: i32) { countdown(n); }\n")]);
        assert!(!graph.references.iter().any(|r| r.from_symbol == "countdown" && r.to_symbol == "countdown"));
    }

    /// The doc comment above a definition is captured, and the file's module blurb is captured.
    #[test]
    fn captures_doc_and_blurb() {
        let graph = build(&[file("src/d.rs", "//! the module\n/// does a thing\nfn worker() {}\n")]);
        assert_eq!(graph.files[0].blurb.as_deref(), Some("the module"));
        let worker = graph.files[0].definitions.iter().find(|d| d.name == "worker").expect("worker");
        assert_eq!(worker.doc.as_deref(), Some("does a thing"));
    }
}
