//! Check: every function and class carries a doc comment in the language's convention.
//!
//! Deterministic counterpart to the swarm's docs judgement, built on tree-sitter. Doc presence is
//! read per language: Rust `///`, GDScript `##`, Go `//`, TypeScript `/** */` or `//` above the
//! item (stepping over attributes/annotations), and Python the first-statement docstring inside the
//! body. Module declarations are exempt (their doc is the file blurb, checked by `module_blurb`).
//! Tests are exempt - a test file, a Rust `mod tests`, or a `test_*`/`*_test` function - since a
//! test is named, not documented. GDScript `_`-prefixed functions (engine callbacks and private
//! helpers) are exempt. A blocking rule, so the exemptions keep it high-precision; legacy code is
//! handled by the baseline.

use tree_sitter::{Node, Parser};

use crate::check::RawFinding;
use crate::lang::Language;
use crate::semantic::tree_sitter_language;

/// The rule id reported for a missing function or class doc.
const RULE_ID: &str = "function_docs";

/// Flag every function and class in `content` (at `path`) that lacks a doc comment.
///
/// `path` is used only to exempt whole test files. An unsupported language, an unparsable file, or
/// a test file yields nothing.
pub fn check(content: &str, language: Option<Language>, path: &str) -> Vec<RawFinding> {
    let language = match language {
        Some(language) => language,
        None => return Vec::new(),
    };
    if is_test_file(path, language) {
        return Vec::new();
    }
    let ts = match tree_sitter_language(language) {
        Some(ts) => ts,
        None => return Vec::new(),
    };
    let mut parser = Parser::new();
    if let Err(error) = parser.set_language(&ts) {
        eprintln!("swe-harness: could not load the {language:?} grammar: {error}");
        return Vec::new();
    }
    let tree = match parser.parse(content, None) {
        Some(tree) => tree,
        None => return Vec::new(),
    };
    let lines: Vec<&str> = content.lines().collect();
    let mut findings = Vec::new();
    walk(tree.root_node(), content.as_bytes(), &lines, language, false, &mut findings);
    findings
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

/// Walk the tree, flagging undocumented definitions; `in_test` suppresses a Rust `mod tests` subtree.
fn walk(node: Node, source: &[u8], lines: &[&str], language: Language, in_test: bool, findings: &mut Vec<RawFinding>) {
    let in_test = in_test || is_rust_test_module(node, source, language);
    if let Some(label) = needs_doc_kind(node.kind()) {
        if !in_test && !is_exempt(node, source, language) && !has_doc(node, lines, language) {
            if let Some(name) = def_name(node, source) {
                findings.push(RawFinding {
                    rule_id: RULE_ID,
                    line: Some(node.start_position().row + 1),
                    message: format!("{label} '{name}' has no doc comment"),
                });
            }
        }
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk(child, source, lines, language, in_test, findings);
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

/// Whether a definition is exempt from the doc requirement: a GDScript `_`-prefixed function (engine
/// callback or private), a `test_*`/`*_test` function (Python/GDScript), or a Rust `#[test]` function.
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

/// Whether a Rust function carries a test attribute (`#[test]`, `#[cfg(test)]`, `#[tokio::test]`),
/// including a top-level `#[test]` in a `tests/` integration file.
fn is_rust_test_fn(node: Node, source: &[u8]) -> bool {
    if node.kind() != "function_item" {
        return false;
    }
    let mut sibling = node.prev_sibling();
    while let Some(previous) = sibling {
        match previous.kind() {
            // An attribute whose text mentions `test` marks the function as a test.
            "attribute_item" if previous.utf8_text(source).is_ok_and(|text| text.contains("test")) => return true,
            // A doc comment or another attribute may sit between the test attribute and the fn.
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
    // Indexed access avoids borrowing a cursor whose lifetime would not outlive the match.
    match body.named_child(0) {
        Some(first) => first.kind() == "expression_statement" && first.named_child(0).is_some_and(|inner| inner.kind() == "string"),
        None => false,
    }
}

/// Whether a doc comment sits above the 0-based `start_row`, stepping over blank lines and the
/// language's attribute/annotation lines (`#[...]`, GDScript `@...`).
fn has_doc_above(lines: &[&str], start_row: usize, language: Language) -> bool {
    let doc_prefixes: &[&str] = match language {
        Language::Rust => &["///"],
        Language::GdScript => &["##"],
        Language::Go => &["//"],
        // A TypeScript doc is a `/** */` block (its lines begin with `/`, `*`) or a `//` run.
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Build findings for a snippet of the given language at a non-test path.
    fn docs(path: &str, content: &str, language: Language) -> Vec<RawFinding> {
        check(content, Some(language), path)
    }

    /// An undocumented Rust function is flagged; a documented one is not.
    #[test]
    fn rust_requires_a_doc() {
        assert_eq!(docs("src/a.rs", "fn worker() {}\n", Language::Rust).len(), 1);
        assert!(docs("src/a.rs", "/// does the work\nfn worker() {}\n", Language::Rust).is_empty());
        // An attribute between the doc and the item is stepped over.
        assert!(docs("src/a.rs", "/// cached\n#[inline]\nfn worker() {}\n", Language::Rust).is_empty());
    }

    /// Rust `#[cfg(test)] mod tests` functions are exempt.
    #[test]
    fn rust_test_module_is_exempt() {
        let content = "/// m\nmod thing {}\n#[cfg(test)]\nmod tests {\n    fn it_works() {}\n}\n";
        assert!(docs("src/a.rs", content, Language::Rust).is_empty());
    }

    /// GDScript engine callbacks / private (`_`-prefixed) functions are exempt; a public one needs a doc.
    #[test]
    fn gdscript_underscore_is_exempt() {
        assert!(docs("enemy.gd", "func _ready():\n    pass\n", Language::GdScript).is_empty());
        assert_eq!(docs("enemy.gd", "func take_damage(n):\n    pass\n", Language::GdScript).len(), 1);
        // A `##` doc, even with an annotation between it and the func, satisfies the rule.
        assert!(docs("enemy.gd", "## hurt the enemy\n@rpc\nfunc take_damage(n):\n    pass\n", Language::GdScript).is_empty());
    }

    /// A Python docstring (inside the body) counts; a test file is skipped wholesale.
    #[test]
    fn python_docstring_and_test_file() {
        assert!(docs("m.py", "def f():\n    \"\"\"does f\"\"\"\n    return 1\n", Language::Python).is_empty());
        assert_eq!(docs("m.py", "def f():\n    return 1\n", Language::Python).len(), 1);
        assert!(docs("test_m.py", "def test_f():\n    assert True\n", Language::Python).is_empty());
    }

    /// Go `//` and TypeScript `/** */` docs above a function are recognized; a `_test.go` file is skipped.
    #[test]
    fn go_and_typescript_docs() {
        assert!(docs("m.go", "// Area returns the area.\nfunc Area() int { return 0 }\n", Language::Go).is_empty());
        assert_eq!(docs("m.go", "func Area() int { return 0 }\n", Language::Go).len(), 1);
        assert!(docs("m_test.go", "func TestArea(t *testing.T) {}\n", Language::Go).is_empty());
        assert!(docs("m.ts", "/** builds it */\nfunction build() {}\n", Language::TypeScript).is_empty());
        assert_eq!(docs("m.ts", "function build() {}\n", Language::TypeScript).len(), 1);
    }
}
