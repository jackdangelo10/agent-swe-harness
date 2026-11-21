//! Check: a GDScript file does not reach into another object's private (`_`-prefixed) members.
//!
//! GDScript marks privates with a leading underscore. Reaching `other._foo()`, `other._field`, or
//! invoking a private by string (`other.call("_foo")`) through a receiver that is not `self`/`super`
//! breaks that encapsulation; own-object access (bare `_foo()`, `self._foo()`, `super._foo()`) is
//! fine. Parsed with tree-sitter, so a `_name` inside a comment or string is never matched. Flag
//! tier: a tightly coupled reach can be justified, but the default is to keep privates in.

use tree_sitter::{Node, Parser};

use crate::check::RawFinding;
use crate::lang::Language;
use crate::semantic::tree_sitter_language;

/// The rule id reported for a cross-object private access.
const RULE_ID: &str = "private_access";

/// Flag every GDScript access to another object's `_`-prefixed member in `content`.
///
/// A non-GDScript or unparsable file yields nothing.
pub fn check(content: &str, language: Option<Language>) -> Vec<RawFinding> {
    if language != Some(Language::GdScript) {
        return Vec::new();
    }
    let ts = match tree_sitter_language(Language::GdScript) {
        Some(ts) => ts,
        None => return Vec::new(),
    };
    let mut parser = Parser::new();
    if let Err(error) = parser.set_language(&ts) {
        eprintln!("swe-harness: could not load the GdScript grammar: {error}");
        return Vec::new();
    }
    let tree = match parser.parse(content, None) {
        Some(tree) => tree,
        None => return Vec::new(),
    };
    let mut findings = Vec::new();
    walk(tree.root_node(), content.as_bytes(), &mut findings);
    findings
}

/// Walk the tree, flagging every `attribute` access that reaches a non-self receiver's private.
fn walk(node: Node, source: &[u8], findings: &mut Vec<RawFinding>) {
    if node.kind() == "attribute" {
        if let Some(message) = private_on_other(node, source) {
            findings.push(RawFinding { rule_id: RULE_ID, line: Some(node.start_position().row + 1), message });
        }
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk(child, source, findings);
    }
}

/// A message when `node` (a GDScript `attribute`) reaches a private member of a non-self receiver,
/// or `None` when it is own-object access or a public member.
fn private_on_other(node: Node, source: &[u8]) -> Option<String> {
    let receiver = node.named_child(0)?;
    // Own-object access (self/super) is allowed; everything else is another object.
    if matches!(text(receiver, source), "self" | "super") {
        return None;
    }
    let member = node.named_child(1)?;
    match member.kind() {
        "attribute_call" => {
            let name = text(member.named_child(0)?, source);
            if name.starts_with('_') {
                return Some(format!("reaches private method '{name}' on another object"));
            }
            // other.call("_foo") / other.callv("_foo") invokes a private by string.
            if matches!(name, "call" | "callv") {
                let invoked = first_string_arg(member, source)?;
                if invoked.starts_with('_') {
                    return Some(format!("invokes private '{invoked}' by string on another object"));
                }
            }
            None
        }
        "identifier" | "name" => {
            let name = text(member, source);
            name.starts_with('_').then(|| format!("reaches private member '{name}' on another object"))
        }
        _ => None,
    }
}

/// The unquoted text of the first string argument of a GDScript call node, if any.
fn first_string_arg(call: Node, source: &[u8]) -> Option<String> {
    let arguments = call.child_by_field_name("arguments")?;
    for index in 0..arguments.named_child_count() as u32 {
        if let Some(child) = arguments.named_child(index) {
            if child.kind() == "string" {
                return Some(text(child, source).trim_matches(|character| character == '"' || character == '\'').to_string());
            }
        }
    }
    None
}

/// The text of a node, or an empty string when it is not valid UTF-8.
fn text<'a>(node: Node, source: &'a [u8]) -> &'a str {
    node.utf8_text(source).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Flag reaching another object's private method, field, and string-invoke; allow own access.
    #[test]
    fn flags_cross_object_private_access() {
        let gd = "func f():\n    other._foo()\n    var h = node._health\n    sprite.call(\"_edit\")\n    self._bar()\n    _baz()\n    super._init()\n";
        let findings = check(gd, Some(Language::GdScript));
        // other._foo(), node._health, sprite.call("_edit") -> three; self/super/bare are exempt.
        assert_eq!(findings.len(), 3);
    }

    /// A public member access and a non-GDScript file produce nothing.
    #[test]
    fn allows_public_and_other_languages() {
        assert!(check("func f():\n    other.take_damage(1)\n    var x = node.health\n", Some(Language::GdScript)).is_empty());
        assert!(check("obj._foo();\n", Some(Language::Rust)).is_empty());
    }
}
