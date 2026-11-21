//! Check: every function and class carries a doc comment in the language's convention.
//!
//! A whole-repo check (so it can resolve inheritance). Doc presence is read per language: Rust
//! `///`, GDScript `##` or `#`, Go `//`, TypeScript `/** */` or `//` above the item (stepping over
//! attributes/annotations), and Python the first-statement docstring inside the body. Exemptions,
//! so a block rule never wrongly rejects: module declarations (their doc is the file blurb); tests
//! (a test file, a Rust `mod tests`/`#[test]`, or a `test_*`/`*_test` function); GDScript
//! `_`-prefixed functions (engine callbacks and private); and a GDScript method that overrides one
//! declared by a base script up its `extends` chain (the base's doc covers it).

use std::collections::{HashMap, HashSet};
use std::path::Path;

use tree_sitter::{Node, Parser};

use crate::check::{Located, RawFinding};
use crate::lang::Language;
use crate::semantic::tree_sitter_language;
use crate::source::SourceFile;

/// The rule id reported for a missing function or class doc.
const RULE_ID: &str = "function_docs";

/// Flag every function and class across `files` that lacks a doc comment.
pub fn check(files: &[SourceFile]) -> Vec<Located> {
    let overrides = gdscript_overrides(files);
    let no_ancestors = HashSet::new();
    let mut out = Vec::new();
    for file in files {
        let language = match file.language {
            Some(language) => language,
            None => continue,
        };
        let path = file.path.to_string_lossy();
        if is_test_file(&path, language) {
            continue;
        }
        let ts = match tree_sitter_language(language) {
            Some(ts) => ts,
            None => continue,
        };
        let mut parser = Parser::new();
        if let Err(error) = parser.set_language(&ts) {
            eprintln!("swe-harness: could not load the {language:?} grammar: {error}");
            continue;
        }
        let tree = match parser.parse(&file.content, None) {
            Some(tree) => tree,
            None => continue,
        };
        let lines: Vec<&str> = file.content.lines().collect();
        let ancestors = overrides.get(&normalize_separators(&path)).unwrap_or(&no_ancestors);
        walk(tree.root_node(), file.content.as_bytes(), &lines, language, false, ancestors, &file.path, &mut out);
    }
    out
}

/// Whether `path` names a test file for `language`, whose functions are exempt wholesale.
fn is_test_file(path: &str, language: Language) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match language {
        Language::Go => name.ends_with("_test.go"),
        Language::TypeScript => name.contains(".test.") || name.contains(".spec."),
        Language::Python => name.starts_with("test_") || name.ends_with("_test.py"),
        Language::GdScript => name.starts_with("test_") || name.ends_with("_test.gd"),
        Language::Rust => false, // Rust tests are inline (`mod tests`), handled during the walk.
    }
}

/// Walk the tree, flagging undocumented definitions; `in_test` suppresses a Rust `mod tests` subtree,
/// and `ancestors` are the function names inherited from a GDScript base, which need no doc.
fn walk(node: Node, source: &[u8], lines: &[&str], language: Language, in_test: bool, ancestors: &HashSet<String>, path: &Path, out: &mut Vec<Located>) {
    let in_test = in_test || is_rust_test_module(node, source, language);
    if let Some(label) = needs_doc_kind(node.kind()) {
        if !in_test && !is_exempt(node, source, language) && !is_override(node, source, ancestors) && !has_doc(node, lines, language) {
            if let Some(name) = def_name(node, source) {
                out.push(Located {
                    path: path.to_path_buf(),
                    finding: RawFinding { rule_id: RULE_ID, line: Some(node.start_position().row + 1), message: format!("{label} '{name}' has no doc comment") },
                });
            }
        }
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk(child, source, lines, language, in_test, ancestors, path, out);
    }
}

/// The documentable kind a node declares (function or type), or `None` for anything else - notably
/// a module declaration, whose doc is the file blurb.
fn needs_doc_kind(node_kind: &str) -> Option<&'static str> {
    match node_kind {
        "function_definition" | "function_item" | "function_signature_item" | "constructor_definition"
        | "function_declaration" | "generator_function_declaration" | "method_definition" | "method_declaration" => Some("function"),
        "class_definition" | "class_declaration" | "abstract_class_declaration" => Some("class"),
        "struct_item" | "type_spec" => Some("type"),
        "enum_item" | "enum_declaration" => Some("enum"),
        "trait_item" | "interface_declaration" => Some("trait"),
        _ => None,
    }
}

/// Whether `node` is a Rust `mod tests { .. }` whose contents are test code.
fn is_rust_test_module(node: Node, source: &[u8], language: Language) -> bool {
    language == Language::Rust && node.kind() == "mod_item" && def_name(node, source).as_deref() == Some("tests")
}

/// Whether `node` is a function whose name a base class declares (so the base's doc covers it).
fn is_override(node: Node, source: &[u8], ancestors: &HashSet<String>) -> bool {
    needs_doc_kind(node.kind()) == Some("function") && def_name(node, source).is_some_and(|name| ancestors.contains(&name))
}

/// Whether a definition is exempt: a GDScript `_`-prefixed function (callback/private), a
/// `test_*`/`*_test` function (Python/GDScript), or a Rust `#[test]` function.
fn is_exempt(node: Node, source: &[u8], language: Language) -> bool {
    let name = match def_name(node, source) {
        Some(name) => name,
        None => return true, // an anonymous item has no contract to document
    };
    match language {
        Language::GdScript => name.starts_with('_') || is_test_name(&name),
        Language::Python => is_test_name(&name),
        Language::Rust => is_rust_test_fn(node, source),
        _ => false,
    }
}

/// Whether a name follows the `test_*`/`*_test` test convention.
fn is_test_name(name: &str) -> bool {
    name.starts_with("test_") || name.ends_with("_test")
}

/// Whether a Rust function carries a test attribute (`#[test]`, `#[cfg(test)]`, `#[tokio::test]`).
fn is_rust_test_fn(node: Node, source: &[u8]) -> bool {
    if node.kind() != "function_item" {
        return false;
    }
    let mut sibling = node.prev_sibling();
    while let Some(previous) = sibling {
        match previous.kind() {
            "attribute_item" if previous.utf8_text(source).is_ok_and(|text| text.contains("test")) => return true,
            "attribute_item" | "line_comment" | "block_comment" => {}
            _ => break,
        }
        sibling = previous.prev_sibling();
    }
    false
}

/// The declared name of a definition node (the GDScript constructor is the implicit `_init`).
fn def_name(node: Node, source: &[u8]) -> Option<String> {
    if node.kind() == "constructor_definition" {
        return Some("_init".to_string());
    }
    node.child_by_field_name("name").and_then(|name| name.utf8_text(source).ok()).map(str::to_string)
}

/// Whether `node` carries a doc in its language's convention.
fn has_doc(node: Node, lines: &[&str], language: Language) -> bool {
    match language {
        Language::Python => has_python_docstring(node),
        _ => has_doc_above(lines, node.start_position().row, language),
    }
}

/// Whether a Python definition's body opens with a string literal (its docstring).
fn has_python_docstring(node: Node) -> bool {
    let body = match node.child_by_field_name("body") {
        Some(body) => body,
        None => return false,
    };
    match body.named_child(0) {
        Some(first) => first.kind() == "expression_statement" && first.named_child(0).is_some_and(|inner| inner.kind() == "string"),
        None => false,
    }
}

/// Whether a doc comment sits above the 0-based `start_row`, stepping over blank lines and the
/// language's attribute/annotation lines (`#[...]`, GDScript `@...`). GDScript accepts both `##` doc
/// comments and ordinary `#` comments as the function's doc.
fn has_doc_above(lines: &[&str], start_row: usize, language: Language) -> bool {
    let doc_prefixes: &[&str] = match language {
        Language::Rust => &["///"],
        Language::GdScript => &["##", "#"],
        Language::Go => &["//"],
        Language::TypeScript => &["///", "/**", "/*", "//", "*"],
        Language::Python => return false,
    };
    let mut index = start_row.checked_sub(1);
    while let Some(i) = index {
        let line = match lines.get(i) {
            Some(line) => line.trim_start(),
            None => return false,
        };
        if line.is_empty() || line.starts_with("#[") || line.starts_with("#!") || line.starts_with('@') {
            index = i.checked_sub(1);
            continue;
        }
        return doc_prefixes.iter().any(|prefix| line.starts_with(prefix));
    }
    false
}

/// For each GDScript file, the set of function names declared by its ancestors up the `extends`
/// chain. A method whose name is in this set overrides a base method and needs no doc of its own.
fn gdscript_overrides(files: &[SourceFile]) -> HashMap<String, HashSet<String>> {
    // Per-file: its `extends` target (raw) and the names it declares.
    let mut info: HashMap<String, (Option<String>, HashSet<String>)> = HashMap::new();
    // class_name -> path, so `extends SomeClass` resolves.
    let mut class_to_path: HashMap<String, String> = HashMap::new();
    for file in files.iter().filter(|file| file.language == Some(Language::GdScript)) {
        // Normalize to forward slashes so a Windows path matches a `res://` target's slashes.
        let path = normalize_separators(&file.path.to_string_lossy());
        let (class_name, extends, funcs) = parse_gdscript(&file.content);
        if let Some(name) = class_name {
            class_to_path.insert(name, path.clone());
        }
        info.insert(path, (extends, funcs));
    }
    // Resolve each file's ancestor function names by walking its `extends` chain.
    let mut result = HashMap::new();
    for path in info.keys() {
        let mut ancestors = HashSet::new();
        let mut current = path.clone();
        let mut visited = HashSet::new();
        while let Some((extends, _)) = info.get(&current) {
            let base = match extends.as_ref().and_then(|raw| resolve_extends(raw, &current, &class_to_path, &info)) {
                Some(base) if visited.insert(base.clone()) => base,
                _ => break, // no base, unresolved, or a cycle
            };
            if let Some((_, funcs)) = info.get(&base) {
                ancestors.extend(funcs.iter().cloned());
            }
            current = base;
        }
        result.insert(path.clone(), ancestors);
    }
    result
}

/// Extract a GDScript file's `class_name`, raw `extends` target, and declared function names.
fn parse_gdscript(content: &str) -> (Option<String>, Option<String>, HashSet<String>) {
    let mut class_name = None;
    let mut extends = None;
    let mut funcs = HashSet::new();
    for raw in content.lines() {
        let line = raw.trim_start();
        if let Some(rest) = line.strip_prefix("class_name ") {
            // `class_name X`, `class_name X, "icon"`, or the one-line `class_name X extends Y`.
            let mut parts = rest.splitn(2, " extends ");
            class_name = parts.next().and_then(|head| head.split([' ', '\t', ',']).next()).map(|token| token.trim().to_string());
            if extends.is_none() {
                if let Some(base) = parts.next() {
                    extends = Some(base.trim().to_string());
                }
            }
        } else if let Some(rest) = line.strip_prefix("extends ") {
            if extends.is_none() {
                extends = Some(rest.trim().to_string());
            }
        } else if let Some(rest) = line.strip_prefix("func ") {
            if let Some(name) = rest.split(['(', ' ', '\t']).next() {
                funcs.insert(name.trim().to_string());
            }
        }
    }
    (class_name, extends, funcs)
}

/// Resolve a raw GDScript `extends` target to a scanned file path: a `"res://"`/relative script
/// path, or a bare `class_name`.
fn resolve_extends(raw: &str, from: &str, class_to_path: &HashMap<String, String>, info: &HashMap<String, (Option<String>, HashSet<String>)>) -> Option<String> {
    let raw = raw.trim();
    if raw.starts_with('"') || raw.starts_with('\'') {
        let stripped = raw.trim_matches(|character| character == '"' || character == '\'');
        let rel = stripped.strip_prefix("res://").unwrap_or(stripped);
        // Exact, then shortest suffix match, then relative to the importer's directory.
        if info.contains_key(rel) {
            return Some(rel.to_string());
        }
        if let Some(hit) = info.keys().filter(|path| path.ends_with(&format!("/{rel}"))).min() {
            return Some(hit.clone());
        }
        let joined = join_relative(parent_dir(from), rel);
        return info.contains_key(&joined).then_some(joined);
    }
    class_to_path.get(raw.split_whitespace().next()?).cloned()
}

/// A path with backslashes rewritten to forward slashes, so a Windows path and a `res://` target
/// (which always uses slashes) compare equal.
fn normalize_separators(path: &str) -> String {
    path.replace('\\', "/")
}

/// The parent directory of a path ("" when there is none).
fn parent_dir(path: &str) -> &str {
    match path.rfind(['/', '\\']) {
        Some(index) => &path[..index],
        None => "",
    }
}

/// Join a relative path against a directory, collapsing `.`/`..` segments.
fn join_relative(dir: &str, rel: &str) -> String {
    let mut parts: Vec<&str> = if dir.is_empty() { Vec::new() } else { dir.split(['/', '\\']).collect() };
    for segment in rel.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Build a source file fixture and run the whole-repo check over just it (plus any bases).
    fn run(files: &[(&str, &str, Language)]) -> Vec<Located> {
        let sources: Vec<SourceFile> = files
            .iter()
            .map(|(path, content, language)| SourceFile { path: PathBuf::from(path), content: content.to_string(), language: Some(*language) })
            .collect();
        check(&sources)
    }

    /// An undocumented Rust function is flagged; a documented one (and an attribute-stepped one) is not.
    #[test]
    fn rust_requires_a_doc() {
        assert_eq!(run(&[("src/a.rs", "fn worker() {}\n", Language::Rust)]).len(), 1);
        assert!(run(&[("src/a.rs", "/// does the work\nfn worker() {}\n", Language::Rust)]).is_empty());
        assert!(run(&[("src/a.rs", "/// cached\n#[inline]\nfn worker() {}\n", Language::Rust)]).is_empty());
    }

    /// Rust `#[cfg(test)] mod tests` functions are exempt.
    #[test]
    fn rust_test_module_is_exempt() {
        assert!(run(&[("src/a.rs", "/// m\nmod thing {}\n#[cfg(test)]\nmod tests {\n    fn it_works() {}\n}\n", Language::Rust)]).is_empty());
    }

    /// GDScript `_`-prefixed functions are exempt; a public one needs a doc, and `#` counts.
    #[test]
    fn gdscript_underscore_and_hash() {
        assert!(run(&[("enemy.gd", "func _ready():\n    pass\n", Language::GdScript)]).is_empty());
        assert_eq!(run(&[("enemy.gd", "func take_damage(n):\n    pass\n", Language::GdScript)]).len(), 1);
        assert!(run(&[("enemy.gd", "# hurt the enemy\n@rpc\nfunc take_damage(n):\n    pass\n", Language::GdScript)]).is_empty());
    }

    /// A GDScript method overriding a base script's method (via extends) needs no doc.
    #[test]
    fn gdscript_override_is_exempt() {
        let base = ("ai/base.gd", "## base\nclass_name AIBase\nextends Node\n## runs the step\nfunc run():\n    pass\n", Language::GdScript);
        // Resolve by class_name.
        let by_name = ("ai/goblin.gd", "extends AIBase\nfunc run():\n    pass\nfunc unique_thing():\n    pass\n", Language::GdScript);
        let out = run(&[base, by_name]);
        // run() overrides AIBase.run (exempt); unique_thing() is new and undocumented (flagged).
        assert_eq!(out.len(), 1);
        assert!(out[0].finding.message.contains("unique_thing"));
        // Resolve by res:// path.
        let by_path = ("ai/orc.gd", "extends \"res://ai/base.gd\"\nfunc run():\n    pass\n", Language::GdScript);
        assert!(run(&[base, by_path]).is_empty());
    }

    /// A multi-level extends chain and a one-line `class_name X extends Y` resolve; a cycle is safe.
    #[test]
    fn gdscript_chain_and_cycle() {
        // a extends b (one-line class_name...extends) extends c; a.deep overrides c.deep up the chain.
        let c = ("c.gd", "class_name C\n## c\nfunc deep():\n    pass\n", Language::GdScript);
        let b = ("b.gd", "class_name B extends C\n", Language::GdScript);
        let a = ("a.gd", "extends B\nfunc deep():\n    pass\n", Language::GdScript);
        assert!(run(&[c, b, a]).is_empty());
        // A mutual-extends cycle must not panic or hang.
        let x = ("x.gd", "class_name X extends Y\nfunc f():\n    pass\n", Language::GdScript);
        let y = ("y.gd", "class_name Y extends X\n", Language::GdScript);
        let _ = run(&[x, y]);
    }

    /// A Python docstring counts; a test file is skipped wholesale; Go `//` and TS `/** */` count.
    #[test]
    fn python_go_typescript() {
        assert!(run(&[("m.py", "def f():\n    \"\"\"does f\"\"\"\n    return 1\n", Language::Python)]).is_empty());
        assert_eq!(run(&[("m.py", "def f():\n    return 1\n", Language::Python)]).len(), 1);
        assert!(run(&[("test_m.py", "def test_f():\n    assert True\n", Language::Python)]).is_empty());
        assert!(run(&[("m.go", "// Area returns the area.\nfunc Area() int { return 0 }\n", Language::Go)]).is_empty());
        assert_eq!(run(&[("m.go", "func Area() int { return 0 }\n", Language::Go)]).len(), 1);
        assert!(run(&[("m.ts", "/** builds it */\nfunction build() {}\n", Language::TypeScript)]).is_empty());
    }
}
