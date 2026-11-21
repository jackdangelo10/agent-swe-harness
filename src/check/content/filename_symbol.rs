//! Check: a GDScript file that declares a `class_name` is named after it, in snake_case.
//!
//! Only GDScript is enforced deterministically. Godot's convention is a snake_case file per
//! `class_name` (`enemy.gd` for `class_name Enemy`), with no `class_name` meaning a feature-named
//! script that is exempt. Rust and TypeScript are left to the reviewer: the harness's own Rust files
//! are idiomatically feature-named even with a single dominant type (`lang.rs` declares `Language`,
//! `source.rs` declares `SourceFile`), so a deterministic rule there would reject correct code, and
//! TypeScript has no single filename-casing convention.

use crate::check::RawFinding;
use crate::lang::Language;

/// The rule id reported for a GDScript file whose name does not match its `class_name`.
const RULE_ID: &str = "filename_symbol";

/// Flag a GDScript file whose `class_name` does not match its snake_cased filename.
///
/// `path` supplies the filename. A non-GDScript file, or a GDScript file with no `class_name`, is
/// exempt and produces nothing.
pub fn check(content: &str, language: Option<Language>, path: &str) -> Vec<RawFinding> {
    if language != Some(Language::GdScript) {
        return Vec::new();
    }
    let class_name = match class_name_of(content) {
        Some(name) => name,
        None => return Vec::new(),
    };
    let stem = file_stem(path);
    let expected = to_snake_case(&class_name);
    if stem == expected {
        return Vec::new();
    }
    vec![RawFinding {
        rule_id: RULE_ID,
        line: Some(1),
        message: format!("GDScript class_name '{class_name}' belongs in a file named '{expected}.gd', not '{stem}.gd'"),
    }]
}

/// The `class_name` declared in a GDScript file (its first top-level `class_name` line), if any.
fn class_name_of(content: &str) -> Option<String> {
    for line in content.lines() {
        if let Some(rest) = line.trim_start().strip_prefix("class_name ") {
            // The name is the first token; an optional icon path or `extends` may follow it.
            let name = rest.split([' ', '\t', ',']).next()?.trim();
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
    }
    None
}

/// The basename of a path without its extension, handling both path separators.
fn file_stem(path: &str) -> &str {
    let base = path.rsplit(['/', '\\']).next().unwrap_or(path);
    base.rsplit_once('.').map(|(stem, _)| stem).unwrap_or(base)
}

/// Convert a PascalCase/camelCase identifier to snake_case (`EnemyController` -> `enemy_controller`,
/// `HTTPServer` -> `http_server`).
fn to_snake_case(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::new();
    for (index, &character) in chars.iter().enumerate() {
        if character.is_uppercase() {
            // A boundary is after a lowercase, or at the end of an acronym run (the last capital
            // before a lowercase, e.g. the `S` in `HTTPServer`); a capital after a digit attaches.
            let after_lower = index > 0 && chars[index - 1].is_lowercase();
            let acronym_end = index > 0 && chars[index - 1].is_uppercase() && chars.get(index + 1).is_some_and(|next| next.is_lowercase());
            if after_lower || acronym_end {
                out.push('_');
            }
            out.extend(character.to_lowercase());
        } else if character.is_numeric() {
            // A digit group splits from the letters before it (`Body2D` -> `body_2d`).
            if index > 0 && chars[index - 1].is_alphabetic() {
                out.push('_');
            }
            out.push(character);
        } else {
            out.push(character);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A GDScript class_name must match its snake_cased filename; a mismatch is flagged.
    #[test]
    fn gdscript_class_name_matches_filename() {
        assert!(check("class_name Enemy\nextends Node\n", Some(Language::GdScript), "actors/enemy.gd").is_empty());
        assert_eq!(check("class_name Enemy\nextends Node\n", Some(Language::GdScript), "actors/foe.gd").len(), 1);
        // PascalCase converts to snake_case.
        assert!(check("class_name PlayerController\n", Some(Language::GdScript), "player_controller.gd").is_empty());
        assert_eq!(check("class_name PlayerController\n", Some(Language::GdScript), "playercontroller.gd").len(), 1);
    }

    /// A GDScript file with no class_name is a feature script and is exempt; other languages too.
    #[test]
    fn no_class_name_and_other_languages_are_exempt() {
        assert!(check("extends Node\nfunc _ready():\n    pass\n", Some(Language::GdScript), "spawner.gd").is_empty());
        assert!(check("pub struct Widget;\n", Some(Language::Rust), "thing.rs").is_empty());
    }

    /// Acronym runs snake_case correctly.
    #[test]
    fn acronyms_convert() {
        assert_eq!(to_snake_case("HTTPServer"), "http_server");
        assert_eq!(to_snake_case("Enemy"), "enemy");
        assert_eq!(to_snake_case("CharacterBody2D"), "character_body_2d");
        assert_eq!(to_snake_case("AIDirector2D"), "ai_director_2d");
    }
}
