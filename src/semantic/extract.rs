//! Definition extraction: walk a file's tree-sitter parse tree and collect its declared
//! constructs (functions, classes, structs, enums, traits, modules) with name, kind, and line.

use tree_sitter::{Node, Parser};

use crate::source::SourceFile;

use super::graph::Definition;
use super::tree_sitter_language;

/// Extract the definitions declared in a file, or `None` when its language is unsupported.
pub fn definitions_in(file: &SourceFile) -> Option<Vec<Definition>> {
    let language = file.language?;
    let ts = tree_sitter_language(language)?;
    let mut parser = Parser::new();
    // A set_language failure is a grammar/ABI mismatch (a systemic bug), not malformed input;
    // surface it rather than silently extracting nothing.
    if let Err(error) = parser.set_language(&ts) {
        eprintln!("swe-harness: could not load the {language:?} grammar: {error}");
        return None;
    }
    let tree = parser.parse(&file.content, None)?;
    let mut definitions = Vec::new();
    collect(tree.root_node(), &file.content, &mut definitions);
    Some(definitions)
}

/// Walk the subtree under `node`, appending every definition it declares to `out`.
fn collect(node: Node, source: &str, out: &mut Vec<Definition>) {
    // A node that declares a construct contributes a definition. The name is its `name` field,
    // except the GDScript constructor, which has no name field and is implicitly `_init`.
    if let Some(kind) = definition_kind(node.kind()) {
        let name = if node.kind() == "constructor_definition" {
            Some("_init")
        } else {
            node.child_by_field_name("name").and_then(|name_node| name_node.utf8_text(source.as_bytes()).ok())
        };
        if let Some(name) = name {
            out.push(Definition { name: name.to_string(), kind: kind.to_string(), line: node.start_position().row + 1 });
        }
    }
    // Recurse into children so nested definitions (methods, inner classes) are captured too.
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect(child, source, out);
    }
}

/// The friendly construct kind for a tree-sitter node kind, or `None` when it is not a definition.
///
/// The node kinds span Python/GDScript (`function_definition`, `class_definition`) and Rust
/// (`function_item`, `struct_item`, `enum_item`, `trait_item`, `mod_item`).
fn definition_kind(node_kind: &str) -> Option<&'static str> {
    match node_kind {
        // function_signature_item is a bodiless trait method; constructor_definition is _init.
        "function_definition" | "function_item" | "function_signature_item" | "constructor_definition" => Some("function"),
        "class_definition" => Some("class"),
        "struct_item" => Some("struct"),
        "enum_item" => Some("enum"),
        "trait_item" => Some("trait"),
        "mod_item" => Some("module"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::Language;
    use std::path::PathBuf;

    /// Build a source file fixture for a given path and content.
    fn file(path: &str, content: &str) -> SourceFile {
        SourceFile { path: PathBuf::from(path), content: content.to_string(), language: Language::from_path(std::path::Path::new(path)) }
    }

    /// Python functions and classes (including methods) are extracted with their kinds.
    #[test]
    fn extracts_python_definitions() {
        let defs = definitions_in(&file("a.py", "def top():\n    pass\nclass C:\n    def method(self):\n        pass\n")).expect("supported");
        let names: Vec<_> = defs.iter().map(|d| (d.name.as_str(), d.kind.as_str())).collect();
        assert!(names.contains(&("top", "function")));
        assert!(names.contains(&("C", "class")));
        assert!(names.contains(&("method", "function")));
    }

    /// Rust items of several kinds are extracted.
    #[test]
    fn extracts_rust_definitions() {
        let defs = definitions_in(&file("a.rs", "fn f() {}\nstruct S;\nenum E { A }\ntrait T {}\nmod m {}\n")).expect("supported");
        let kinds: Vec<_> = defs.iter().map(|d| d.kind.as_str()).collect();
        assert!(kinds.contains(&"function") && kinds.contains(&"struct") && kinds.contains(&"enum"));
        assert!(kinds.contains(&"trait") && kinds.contains(&"module"));
    }

    /// GDScript functions and classes are extracted, with line numbers.
    #[test]
    fn extracts_gdscript_definitions() {
        let defs = definitions_in(&file("a.gd", "extends Node\nfunc ready():\n    pass\nclass Inner:\n    func helper():\n        pass\n")).expect("supported");
        let ready = defs.iter().find(|d| d.name == "ready").expect("found ready");
        assert_eq!(ready.kind, "function");
        assert_eq!(ready.line, 2);
        assert!(defs.iter().any(|d| d.name == "Inner" && d.kind == "class"));
    }

    /// A bodiless trait method (Rust) and a constructor (GDScript _init) are captured as functions.
    #[test]
    fn extracts_signatures_and_constructor() {
        let rs = definitions_in(&file("a.rs", "trait T {\n    fn required(&self);\n}\n")).expect("supported");
        assert!(rs.iter().any(|d| d.name == "required" && d.kind == "function"));
        let gd = definitions_in(&file("a.gd", "func _init():\n    pass\n")).expect("supported");
        assert!(gd.iter().any(|d| d.name == "_init" && d.kind == "function"));
    }

    /// An unsupported language yields no extraction.
    #[test]
    fn unsupported_language_is_none() {
        assert!(definitions_in(&file("a.go", "package main\nfunc main() {}\n")).is_none());
    }
}

