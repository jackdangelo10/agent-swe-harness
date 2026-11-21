//! Definition extraction: walk a file's tree-sitter parse tree and collect its declared constructs
//! (functions, classes, structs, enums, traits, modules, types) with name, kind, line, and doc,
//! across Python, Rust, GDScript, TypeScript/JavaScript, and Go.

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
    // Attach each definition's doc comment, read from the lines just above its declaration.
    let lines: Vec<&str> = file.content.lines().collect();
    for definition in &mut definitions {
        definition.doc = doc_above(&lines, definition.line);
    }
    Some(definitions)
}

/// The module blurb at the top of a file: the leading `//!` module-doc lines (Rust), joined into
/// one string, or `None` when the file opens with none. Only `//!` counts - `///` and `##` are
/// member docs (see `doc_above`), so a member doc on the first item is never read as the blurb;
/// languages without a distinct module-doc syntax (GDScript, Python) therefore have no blurb here.
pub fn module_blurb(content: &str) -> Option<String> {
    let mut acc: Vec<&str> = Vec::new();
    for raw in content.lines() {
        let line = raw.trim_start();
        if let Some(rest) = line.strip_prefix("//!") {
            acc.push(rest.trim());
        } else if line.is_empty() || line.starts_with("//") {
            // Blank lines and ordinary comments (including `///` member docs) may precede the
            // blurb; once it has begun, the first such line ends it.
            if !acc.is_empty() {
                break;
            }
        } else {
            break;
        }
    }
    join_doc(acc)
}

/// Every identifier-like use in a file, paired with its 1-based line, for reference resolution.
///
/// Returns the text and line of each `identifier`, `type_identifier`, and `name` node. Comment and
/// string contents are not identifier nodes, so they never appear - unlike a raw text scan.
pub fn identifier_uses(file: &SourceFile) -> Vec<(String, usize)> {
    let language = match file.language {
        Some(language) => language,
        None => return Vec::new(),
    };
    let ts = match tree_sitter_language(language) {
        Some(ts) => ts,
        None => return Vec::new(),
    };
    let mut parser = Parser::new();
    if let Err(error) = parser.set_language(&ts) {
        eprintln!("swe-harness: could not load the {language:?} grammar: {error}");
        return Vec::new();
    }
    let tree = match parser.parse(&file.content, None) {
        Some(tree) => tree,
        None => return Vec::new(),
    };
    let mut uses = Vec::new();
    collect_uses(tree.root_node(), &file.content, &mut uses);
    uses
}

/// Walk the subtree, appending each identifier-like node's text and 1-based line to `out`.
fn collect_uses(node: Node, source: &str, out: &mut Vec<(String, usize)>) {
    if matches!(node.kind(), "identifier" | "type_identifier" | "name") {
        if let Ok(text) = node.utf8_text(source.as_bytes()) {
            out.push((text.to_string(), node.start_position().row + 1));
        }
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_uses(child, source, out);
    }
}

/// The contiguous doc-comment block (`///` or `##`) immediately above a 1-based line, or `None`.
/// Attribute lines (`#[...]`, `#!...`) between the doc and the item are skipped, not collected.
fn doc_above(lines: &[&str], line: usize) -> Option<String> {
    let mut acc: Vec<&str> = Vec::new();
    let mut index = line.checked_sub(2);
    while let Some(i) = index {
        let trimmed = lines.get(i)?.trim_start();
        if let Some(rest) = trimmed.strip_prefix("///") {
            acc.push(rest.trim());
        } else if let Some(rest) = trimmed.strip_prefix("##") {
            acc.push(rest.trim());
        } else if trimmed.starts_with("#[") || trimmed.starts_with("#!") {
            // An attribute between the doc comment and the item; keep scanning past it.
        } else {
            break;
        }
        index = i.checked_sub(1);
    }
    acc.reverse();
    join_doc(acc)
}

/// Join collected comment fragments into one blurb, or `None` when nothing was collected.
fn join_doc(parts: Vec<&str>) -> Option<String> {
    let joined = parts.join(" ").trim().to_string();
    if joined.is_empty() {
        None
    } else {
        Some(joined)
    }
}

/// Walk the subtree under `node`, appending every definition it declares to `out`.
fn collect(node: Node, source: &str, out: &mut Vec<Definition>) {
    if let Some((name, kind)) = definition_of(node, source) {
        out.push(Definition { name, kind: kind.to_string(), line: node.start_position().row + 1, doc: None });
    }
    // Recurse into children so nested definitions (methods, inner classes) are captured too.
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect(child, source, out);
    }
}

/// The name and kind a node declares, or `None` when it declares no construct.
///
/// Most kinds come from `definition_kind` paired with the node's `name` field. Three need special
/// handling: the GDScript constructor (`_init`, which has no name field); a Go `type_spec`, whose
/// kind is struct/trait/type depending on its underlying type; and a TypeScript/JavaScript
/// `const`/`let` bound to an arrow or function expression, which is a named function.
fn definition_of(node: Node, source: &str) -> Option<(String, &'static str)> {
    let name_text = |n: Node| n.child_by_field_name("name").and_then(|name| name.utf8_text(source.as_bytes()).ok()).map(str::to_string);
    match node.kind() {
        "constructor_definition" => Some(("_init".to_string(), "function")),
        "type_spec" => {
            let kind = match node.child_by_field_name("type").map(|underlying| underlying.kind()) {
                Some("struct_type") => "struct",
                Some("interface_type") => "trait",
                _ => "type",
            };
            Some((name_text(node)?, kind))
        }
        // A Go alias declaration `type A = B` is a distinct node from a `type_spec`.
        "type_alias" => Some((name_text(node)?, "type")),
        "variable_declarator" => {
            let value = node.child_by_field_name("value").map(|value| value.kind());
            if matches!(value, Some("arrow_function" | "function_expression" | "function")) {
                Some((name_text(node)?, "function"))
            } else {
                None
            }
        }
        other => Some((name_text(node)?, definition_kind(other)?)),
    }
}

/// The friendly construct kind for a tree-sitter node kind, or `None` when it is not a definition.
///
/// Spans Python/GDScript (`function_definition`, `class_definition`), Rust (`function_item`,
/// `struct_item`, `enum_item`, `trait_item`, `mod_item`), TypeScript/JavaScript
/// (`function_declaration`, `method_definition`, `class_declaration`, `interface_declaration`,
/// `enum_declaration`, `type_alias_declaration`), and Go (`function_declaration`,
/// `method_declaration`; a Go `type_spec` is handled in `definition_of`).
fn definition_kind(node_kind: &str) -> Option<&'static str> {
    match node_kind {
        // function_signature_item is a bodiless trait method; constructor_definition is _init.
        "function_definition" | "function_item" | "function_signature_item" | "constructor_definition" => Some("function"),
        "class_definition" => Some("class"),
        "struct_item" => Some("struct"),
        "enum_item" => Some("enum"),
        "trait_item" => Some("trait"),
        "mod_item" => Some("module"),
        // TypeScript/JavaScript and Go; `function_declaration` and `method_declaration` are shared.
        "function_declaration" | "generator_function_declaration" | "method_definition" | "method_declaration" => Some("function"),
        "class_declaration" | "abstract_class_declaration" => Some("class"),
        "interface_declaration" => Some("trait"),
        "enum_declaration" => Some("enum"),
        "type_alias_declaration" => Some("type"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::source_file as file;
    use crate::lang::Language;
    use std::path::PathBuf;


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

    /// An unsupported language (an extension the harness does not model) yields no extraction.
    #[test]
    fn unsupported_language_is_none() {
        assert!(definitions_in(&file("a.rb", "def main\nend\n")).is_none());
    }

    /// TypeScript functions, methods, classes, interfaces, enums, type aliases, and arrow-bound
    /// consts are extracted with their kinds.
    #[test]
    fn extracts_typescript_definitions() {
        let source = "export function top(): void {}\nclass C { method() {} }\ninterface I { m(): void }\nenum E { A }\ntype T = number;\nconst arrow = () => 1;\n";
        let defs = definitions_in(&file("a.ts", source)).expect("supported");
        let names: Vec<_> = defs.iter().map(|d| (d.name.as_str(), d.kind.as_str())).collect();
        assert!(names.contains(&("top", "function")));
        assert!(names.contains(&("method", "function")));
        assert!(names.contains(&("C", "class")));
        assert!(names.contains(&("I", "trait")));
        assert!(names.contains(&("E", "enum")));
        assert!(names.contains(&("T", "type")));
        assert!(names.contains(&("arrow", "function")));
    }

    /// Go functions, methods, structs, and interfaces are extracted; a struct is a struct and an
    /// interface maps to a trait.
    #[test]
    fn extracts_go_definitions() {
        let source = "package main\nfunc Top() int { return 1 }\ntype S struct { x int }\ntype I interface { M() }\ntype Celsius = int\nfunc (s S) Method() {}\n";
        let defs = definitions_in(&file("a.go", source)).expect("supported");
        let names: Vec<_> = defs.iter().map(|d| (d.name.as_str(), d.kind.as_str())).collect();
        assert!(names.contains(&("Top", "function")));
        assert!(names.contains(&("S", "struct")));
        assert!(names.contains(&("I", "trait")));
        assert!(names.contains(&("Celsius", "type")));
        assert!(names.contains(&("Method", "function")));
    }

    /// The module blurb is the Rust `//!` inner doc; a `///` or GDScript `##` member doc on the
    /// first item is a member doc, not the file blurb.
    #[test]
    fn module_blurb_is_rust_inner_doc_only() {
        assert_eq!(module_blurb("//! what the module does\nfn f() {}\n").as_deref(), Some("what the module does"));
        assert_eq!(module_blurb("/// a member doc\nfn f() {}\n"), None);
        assert_eq!(module_blurb("## a gdscript member doc\nfunc f():\n    pass\n"), None);
    }
}

