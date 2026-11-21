//! Import-edge extraction: resolve each file's imports to the repo files they reference, giving the
//! semantic graph its edges. Handles Rust `mod`, Python `import`/`from`, GDScript
//! `preload`/`load`/`extends`, TypeScript/JavaScript `import`/`export`/`require` of relative paths,
//! and Go `import` (to every file of the imported package, since Go imports are package-scoped). An
//! edge is emitted only when its target is a file present in the scan, so the graph never invents a
//! dependency.

use std::collections::{HashMap, HashSet};

use tree_sitter::{Node, Parser};

use crate::lang::Language;
use crate::source::SourceFile;

use super::graph::Edge;
use super::tree_sitter_language;

mod resolve;
use resolve::{go_package_files, go_up, join, parent_dir, resolve_py_abs, resolve_py_exact, resolve_res, resolve_rust_mod, resolve_ts, unquote};

/// The set of normalized repo file paths an import may resolve to.
pub type FileIndex = HashSet<String>;

/// Resolve `file`'s imports to edges toward the repo files they reference, annotating each edge
/// with which of the target's symbols the source uses. `names` maps each file to its definitions.
pub fn import_edges(file: &SourceFile, from: &str, index: &FileIndex, names: &SymbolNames) -> Vec<Edge> {
    let language = match file.language {
        Some(language) => language,
        None => return Vec::new(),
    };
    let ts = match tree_sitter_language(language) {
        Some(ts) => ts,
        None => return Vec::new(),
    };
    let mut parser = Parser::new();
    // A set_language failure is a grammar/ABI mismatch (a systemic bug), not malformed input, so
    // surface it rather than silently dropping every edge for the language.
    if let Err(error) = parser.set_language(&ts) {
        eprintln!("swe-harness: could not load the {language:?} grammar: {error}");
        return Vec::new();
    }
    let tree = match parser.parse(&file.content, None) {
        Some(tree) => tree,
        None => return Vec::new(),
    };
    let source = file.content.as_bytes();
    let mut out = Vec::new();
    match language {
        Language::Rust => rust_edges(tree.root_node(), source, from, index, &mut out),
        Language::Python => python_edges(tree.root_node(), source, from, index, &mut out),
        Language::GdScript => gdscript_edges(tree.root_node(), source, from, index, &mut out),
        Language::TypeScript => ts_edges(tree.root_node(), source, from, index, &mut out),
        Language::Go => go_edges(tree.root_node(), source, from, index, &mut out),
    }
    annotate_symbols(&mut out, tree.root_node(), source, from, names);
    out
}

/// Map from a file's path to the set of symbol names it defines.
pub type SymbolNames = HashMap<String, HashSet<String>>;

/// Fill each edge's `symbols` with the target's definitions the source references.
///
/// Import-scoped and heuristic: a name counts only when it is a definition of the target, appears
/// as an identifier in the source, and is not itself defined by the source (so a local symbol with
/// the same name does not masquerade as a use of the imported one).
fn annotate_symbols(out: &mut [Edge], root: Node, source: &[u8], from: &str, names: &SymbolNames) {
    if out.is_empty() {
        return;
    }
    let identifiers = collect_identifiers(root, source);
    let own = names.get(from);
    for edge in out.iter_mut() {
        if let Some(target) = names.get(&edge.to) {
            let mut used: Vec<String> = target
                .iter()
                .filter(|name| identifiers.contains(name.as_str()))
                .filter(|name| own.is_none_or(|owned| !owned.contains(name.as_str())))
                .cloned()
                .collect();
            used.sort();
            edge.symbols = used;
        }
    }
}

/// Every identifier-like name that appears anywhere in the source.
fn collect_identifiers(root: Node, source: &[u8]) -> HashSet<String> {
    let mut identifiers = HashSet::new();
    for_each(root, &mut |node| {
        if matches!(node.kind(), "identifier" | "type_identifier" | "name") {
            if let Ok(text) = node.utf8_text(source) {
                identifiers.insert(text.to_string());
            }
        }
    });
    identifiers
}

/// Rust: a bodiless `mod foo;` references the file that holds that module.
fn rust_edges(node: Node, source: &[u8], from: &str, index: &FileIndex, out: &mut Vec<Edge>) {
    for_each(node, &mut |current| {
        // Only a declaration (no inline body) points at a separate file.
        if current.kind() == "mod_item" && current.child_by_field_name("body").is_none() {
            if let Some(name) = field_text(current, "name", source) {
                if let Some(target) = resolve_rust_mod(from, name, index) {
                    push(out, from, &target, "mod");
                }
            }
        }
    });
}

/// Python: `import a.b` and `from a.b import x`, absolute or relative to the importer's package.
fn python_edges(node: Node, source: &[u8], from: &str, index: &FileIndex, out: &mut Vec<Edge>) {
    match node.kind() {
        // Process import nodes whole; do not recurse into their dotted names.
        "import_statement" => {
            let mut cursor = node.walk();
            for child in node.named_children(&mut cursor) {
                let dotted = if child.kind() == "aliased_import" { child.child_by_field_name("name") } else { Some(child) };
                if let Some(dotted) = dotted.filter(|node| node.kind() == "dotted_name") {
                    if let Some(target) = resolve_py_abs(index, &dotted_to_path(dotted, source)) {
                        push(out, from, &target, "import");
                    }
                }
            }
        }
        "import_from_statement" => python_from_edge(node, source, from, index, out),
        _ => {
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                python_edges(child, source, from, index, out);
            }
        }
    }
}

/// Resolve a single `from ... import ...` statement, absolute or relative.
fn python_from_edge(node: Node, source: &[u8], from: &str, index: &FileIndex, out: &mut Vec<Edge>) {
    let module = match node.child_by_field_name("module_name") {
        Some(module) => module,
        None => return,
    };
    if module.kind() == "dotted_name" {
        // from a.b import x -> resolve the module a.b anywhere in the tree.
        if let Some(target) = resolve_py_abs(index, &dotted_to_path(module, source)) {
            push(out, from, &target, "import");
        }
        return;
    }
    if module.kind() != "relative_import" {
        return;
    }
    // Relative: the dot count sets how far up from the importer's package to start.
    let level = relative_level(module, source);
    let base = go_up(parent_dir(from), level);
    if let Some(dotted) = named_child_of_kind(module, "dotted_name") {
        // from .pkg import x -> the module is base/pkg.
        if let Some(target) = resolve_py_exact(index, &join(&base, &dotted_to_path(dotted, source))) {
            push(out, from, &target, "import");
        }
        return;
    }
    // Bare `from . import name` -> each imported name is a sibling module.
    let mut cursor = node.walk();
    for name in node.children_by_field_name("name", &mut cursor) {
        if let Some(first) = first_of_kind(name, "identifier", source) {
            if let Some(target) = resolve_py_exact(index, &join(&base, first)) {
                push(out, from, &target, "import");
            }
        }
    }
}

/// GDScript: `preload`/`load` calls and `extends "res://..."` reference a script file.
fn gdscript_edges(node: Node, source: &[u8], from: &str, index: &FileIndex, out: &mut Vec<Edge>) {
    for_each(node, &mut |current| match current.kind() {
        "call" => {
            let callee = current.named_child(0);
            let is_loader = callee.is_some_and(|node| node.kind() == "identifier" && matches!(text(node, source), "preload" | "load"));
            if is_loader {
                if let Some(args) = current.child_by_field_name("arguments") {
                    if let Some(string) = named_child_of_kind(args, "string") {
                        if let Some(target) = resolve_res(text(string, source), index) {
                            push(out, from, &target, "preload");
                        }
                    }
                }
            }
        }
        "extends_statement" => {
            if let Some(string) = named_child_of_kind(current, "string") {
                if let Some(target) = resolve_res(text(string, source), index) {
                    push(out, from, &target, "extends");
                }
            }
        }
        _ => {}
    });
}

/// TypeScript/JavaScript: `import`/`export ... from "./x"` and `require("./x")` of a relative path
/// reference a script file; a bare (package) specifier is external and yields no edge.
fn ts_edges(node: Node, source: &[u8], from: &str, index: &FileIndex, out: &mut Vec<Edge>) {
    for_each(node, &mut |current| match current.kind() {
        "import_statement" | "export_statement" => {
            if let Some(spec) = field_text(current, "source", source) {
                if let Some(target) = resolve_ts(from, unquote(spec), index) {
                    push(out, from, &target, "import");
                }
            }
        }
        "call_expression" => {
            let is_require = current.child_by_field_name("function").is_some_and(|callee| callee.kind() == "identifier" && text(callee, source) == "require");
            if is_require {
                if let Some(args) = current.child_by_field_name("arguments") {
                    if let Some(string) = named_child_of_kind(args, "string") {
                        if let Some(target) = resolve_ts(from, unquote(text(string, source)), index) {
                            push(out, from, &target, "import");
                        }
                    }
                }
            }
        }
        _ => {}
    });
}

/// Go: an `import "path"` resolves to a package directory; link to every scanned `.go` file in it.
/// Go imports are package- (directory-) scoped, not file-scoped, so the whole package is the target.
fn go_edges(node: Node, source: &[u8], from: &str, index: &FileIndex, out: &mut Vec<Edge>) {
    for_each(node, &mut |current| {
        if current.kind() == "import_spec" {
            if let Some(path) = current.child_by_field_name("path") {
                for target in go_package_files(unquote(text(path, source)), index) {
                    // A file never imports its own package.
                    if target != from {
                        push(out, from, &target, "import");
                    }
                }
            }
        }
    });
}

/// Push a resolved edge; its `symbols` are filled afterward by `annotate_symbols`.
fn push(out: &mut Vec<Edge>, from: &str, to: &str, kind: &str) {
    out.push(Edge { from: from.to_string(), to: to.to_string(), kind: kind.to_string(), symbols: Vec::new() });
}

/// Visit `node` and every descendant.
fn for_each(node: Node, visit: &mut impl FnMut(Node)) {
    visit(node);
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        for_each(child, visit);
    }
}

/// The number of leading dots in a Python `relative_import` (1 for `.`, 2 for `..`).
fn relative_level(relative_import: Node, source: &[u8]) -> usize {
    named_child_of_kind(relative_import, "import_prefix")
        .map(|prefix| text(prefix, source).chars().filter(|character| *character == '.').count())
        .unwrap_or(1)
}

/// Join a dotted name's identifier parts into a slash path ("a.b.c" -> "a/b/c").
fn dotted_to_path(dotted: Node, source: &[u8]) -> String {
    let mut cursor = dotted.walk();
    dotted
        .children(&mut cursor)
        .filter(|child| child.kind() == "identifier")
        .map(|child| text(child, source))
        .collect::<Vec<_>>()
        .join("/")
}

/// The first named child of `node` with the given kind.
///
/// Uses indexed access rather than the cursor iterator, whose yielded nodes borrow the cursor and
/// so cannot be returned.
fn named_child_of_kind<'a>(node: Node<'a>, kind: &str) -> Option<Node<'a>> {
    (0..node.named_child_count() as u32).filter_map(|position| node.named_child(position)).find(|child| child.kind() == kind)
}

/// The text of the first descendant of `node` with the given kind.
fn first_of_kind<'a>(node: Node, kind: &str, source: &'a [u8]) -> Option<&'a str> {
    let mut found = None;
    for_each(node, &mut |current| {
        if found.is_none() && current.kind() == kind {
            found = current.utf8_text(source).ok();
        }
    });
    found
}

/// The text of a node, or an empty string when it is not valid UTF-8.
fn text<'a>(node: Node, source: &'a [u8]) -> &'a str {
    node.utf8_text(source).unwrap_or("")
}

/// The text of a node's named field, if present and valid UTF-8.
fn field_text<'a>(node: Node, field: &str, source: &'a [u8]) -> Option<&'a str> {
    node.child_by_field_name(field).and_then(|child| child.utf8_text(source).ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::source_file as file;
    use crate::lang::Language;
    use std::path::PathBuf;


    /// An index over a set of paths.
    fn index(paths: &[&str]) -> FileIndex {
        paths.iter().map(|path| path.to_string()).collect()
    }

    /// A non-owner file holds its submodules under a directory named after it, not as siblings.
    #[test]
    fn rust_mod_edges_resolve_by_ownership() {
        let importer = file("src/check.rs", "mod baseline;\nmod project;\nmod absent;\n");
        // A decoy sibling src/baseline.rs must NOT be chosen for `mod baseline;` in check.rs.
        let idx = index(&["src/check.rs", "src/check/baseline.rs", "src/check/project/mod.rs", "src/baseline.rs"]);
        let edges = import_edges(&importer, "src/check.rs", &idx, &SymbolNames::new());
        let targets: Vec<_> = edges.iter().map(|edge| (edge.to.as_str(), edge.kind.as_str())).collect();
        assert!(targets.contains(&("src/check/baseline.rs", "mod")));
        assert!(targets.contains(&("src/check/project/mod.rs", "mod")));
        assert!(!targets.contains(&("src/baseline.rs", "mod")));
        // `mod absent;` has no file, so no edge is invented.
        assert_eq!(edges.len(), 2);
    }

    /// A module owner (lib.rs/main.rs/mod.rs) holds its submodules as siblings.
    #[test]
    fn rust_owner_mod_resolves_to_siblings() {
        let importer = file("src/lib.rs", "mod util;\n");
        let edges = import_edges(&importer, "src/lib.rs", &index(&["src/lib.rs", "src/util.rs"]), &SymbolNames::new());
        assert_eq!(edges.len(), 1);
        assert_eq!(edges[0].to, "src/util.rs");
    }

    /// An inline `mod foo { .. }` references no file.
    #[test]
    fn rust_inline_mod_has_no_edge() {
        let importer = file("src/a.rs", "mod inner { fn f() {} }\n");
        let idx = index(&["src/a.rs", "src/inner.rs"]);
        assert!(import_edges(&importer, "src/a.rs", &idx, &SymbolNames::new()).is_empty());
    }

    /// Python absolute and relative imports resolve to module files.
    #[test]
    fn python_import_edges_resolve() {
        let importer = file("pkg/app.py", "import pkg.util\nfrom pkg.models import User\nfrom . import helper\n");
        let idx = index(&["pkg/app.py", "pkg/util.py", "pkg/models.py", "pkg/helper.py"]);
        let edges = import_edges(&importer, "pkg/app.py", &idx, &SymbolNames::new());
        let targets: Vec<_> = edges.iter().map(|edge| edge.to.as_str()).collect();
        assert!(targets.contains(&"pkg/util.py"));
        assert!(targets.contains(&"pkg/models.py"));
        assert!(targets.contains(&"pkg/helper.py"));
    }

    /// Python relative imports with a module (`from .pkg import x`) and level-2 (`..`) resolve.
    #[test]
    fn python_relative_with_module_and_level_two() {
        let importer = file("pkg/sub/app.py", "from .widgets import W\nfrom ..util import helper\n");
        let idx = index(&["pkg/sub/app.py", "pkg/sub/widgets.py", "pkg/util.py"]);
        let edges = import_edges(&importer, "pkg/sub/app.py", &idx, &SymbolNames::new());
        let targets: Vec<_> = edges.iter().map(|edge| edge.to.as_str()).collect();
        // `.widgets` stays in the current package; `..util` goes one package up.
        assert!(targets.contains(&"pkg/sub/widgets.py"));
        assert!(targets.contains(&"pkg/util.py"));
    }

    /// GDScript preload, load, and extends-by-path resolve to script files.
    #[test]
    fn gdscript_preload_and_extends_edges() {
        let importer = file(
            "actors/player.gd",
            "extends \"res://actors/base.gd\"\nconst Bullet = preload(\"res://weapons/bullet.gd\")\nvar fx = load(\"res://fx/spark.gd\")\n",
        );
        let idx = index(&["actors/player.gd", "actors/base.gd", "weapons/bullet.gd", "fx/spark.gd"]);
        let edges = import_edges(&importer, "actors/player.gd", &idx, &SymbolNames::new());
        let kinds: Vec<_> = edges.iter().map(|edge| (edge.to.as_str(), edge.kind.as_str())).collect();
        assert!(kinds.contains(&("actors/base.gd", "extends")));
        assert!(kinds.contains(&("weapons/bullet.gd", "preload")));
        assert!(kinds.contains(&("fx/spark.gd", "preload")));
    }

    /// A relative TypeScript import/export-from/require resolves to a file; a bare specifier does not.
    #[test]
    fn ts_relative_imports_resolve() {
        let importer = file("src/app.ts", "import { helper } from \"./util\";\nexport { Thing } from \"./thing\";\nconst fs = require(\"./fs\");\nimport { lib } from \"./lib.js\";\nimport React from \"react\";\n");
        let idx = index(&["src/app.ts", "src/util.ts", "src/thing.tsx", "src/fs.js", "src/lib.ts"]);
        let edges = import_edges(&importer, "src/app.ts", &idx, &SymbolNames::new());
        let targets: Vec<_> = edges.iter().map(|edge| edge.to.as_str()).collect();
        assert!(targets.contains(&"src/util.ts"));
        assert!(targets.contains(&"src/thing.tsx"));
        assert!(targets.contains(&"src/fs.js"));
        // A `.js` ESM specifier resolves to the `.ts` source.
        assert!(targets.contains(&"src/lib.ts"));
        // The bare "react" specifier is external, so no edge is invented.
        assert_eq!(edges.len(), 4);
    }

    /// A Go import links to every scanned `.go` file of the imported package (Option A).
    #[test]
    fn go_import_links_whole_package() {
        let importer = file("app/main.go", "package main\nimport \"example.com/app/store\"\n");
        let idx = index(&["app/main.go", "store/a.go", "store/b.go", "other/c.go"]);
        let edges = import_edges(&importer, "app/main.go", &idx, &SymbolNames::new());
        let targets: Vec<_> = edges.iter().map(|edge| edge.to.as_str()).collect();
        assert!(targets.contains(&"store/a.go"));
        assert!(targets.contains(&"store/b.go"));
        // A different package is not linked.
        assert!(!targets.contains(&"other/c.go"));
        assert_eq!(edges.len(), 2);
    }

    /// `extends Node` (a class name, not a path) produces no edge.
    #[test]
    fn gdscript_extends_class_has_no_edge() {
        let importer = file("a.gd", "extends Node\nfunc f():\n    pass\n");
        assert!(import_edges(&importer, "a.gd", &index(&["a.gd"]), &SymbolNames::new()).is_empty());
    }

    /// A names map keyed by file.
    fn names(entries: &[(&str, &[&str])]) -> SymbolNames {
        entries.iter().map(|(file, syms)| (file.to_string(), syms.iter().map(|s| s.to_string()).collect())).collect()
    }

    /// An edge is annotated with the target's symbols the source references, and only those.
    #[test]
    fn edges_carry_used_symbols() {
        let importer = file("pkg/app.py", "from pkg.util import helper\nhelper()\ndef run():\n    pass\n");
        let idx = index(&["pkg/app.py", "pkg/util.py"]);
        let map = names(&[("pkg/util.py", &["helper", "other"]), ("pkg/app.py", &["run"])]);
        let edges = import_edges(&importer, "pkg/app.py", &idx, &map);
        let edge = edges.iter().find(|edge| edge.to == "pkg/util.py").expect("edge to util");
        // `helper` is referenced; `other` is not; so only `helper` is attributed.
        assert_eq!(edge.symbols, vec!["helper".to_string()]);
    }

    /// A symbol the source defines itself is not attributed as a use of the import.
    #[test]
    fn self_defined_symbol_is_not_a_use() {
        let importer = file("a.py", "from b import run\nrun()\ndef run():\n    pass\n");
        let idx = index(&["a.py", "b.py"]);
        // Both a and b define `run`; a's own definition must not count as a use of b's.
        let map = names(&[("b.py", &["run"]), ("a.py", &["run"])]);
        let edges = import_edges(&importer, "a.py", &idx, &map);
        let edge = edges.iter().find(|edge| edge.to == "b.py").expect("edge to b");
        assert!(edge.symbols.is_empty());
    }

    /// A Rust `mod` edge carries the submodule symbols the parent references.
    #[test]
    fn rust_mod_edge_carries_used_symbols() {
        let importer = file("src/check.rs", "mod baseline;\nfn run() { baseline::apply(); }\n");
        let idx = index(&["src/check.rs", "src/check/baseline.rs"]);
        let map = names(&[("src/check/baseline.rs", &["apply", "parse"]), ("src/check.rs", &["run"])]);
        let edges = import_edges(&importer, "src/check.rs", &idx, &map);
        let edge = edges.iter().find(|edge| edge.to == "src/check/baseline.rs").expect("mod edge");
        // `apply` is referenced via `baseline::apply`; `parse` is not.
        assert_eq!(edge.symbols, vec!["apply".to_string()]);
    }

    /// An edge whose target has no names entry gets empty symbols, without panicking.
    #[test]
    fn edge_without_target_names_has_empty_symbols() {
        let importer = file("a.py", "import b\nb.thing()\n");
        let idx = index(&["a.py", "b.py"]);
        let edges = import_edges(&importer, "a.py", &idx, &SymbolNames::new());
        let edge = edges.iter().find(|edge| edge.to == "b.py").expect("edge to b");
        assert!(edge.symbols.is_empty());
    }
}
