//! Path resolution for import edges: map a language's import reference to a scanned file (or, for
//! Go, the files of a package directory), plus the small path utilities the resolvers share. Pure
//! path logic over the scanned file set - no parsing.

use super::FileIndex;

/// Resolve a Rust `mod name;` in the importer to the module file that holds it, if present.
///
/// A module owner (`lib.rs`/`main.rs`/`mod.rs`) holds its submodules as siblings; any other file
/// holds them in a directory named after it. Rust allows only one of these, so the base directory
/// is chosen by ownership, not merged - a sibling `name.rs` is not a submodule of a non-owner file.
pub(super) fn resolve_rust_mod(from: &str, name: &str, index: &FileIndex) -> Option<String> {
    let dir = parent_dir(from);
    let stem = file_stem(from);
    let base = if matches!(stem, "lib" | "main" | "mod") { dir.to_string() } else { join(dir, stem) };
    [join(&base, &format!("{name}.rs")), join(&base, &format!("{name}/mod.rs"))].into_iter().find(|candidate| index.contains(candidate))
}

/// Resolve an absolute Python module path ("a/b") to a file anywhere in the scan, if present.
pub(super) fn resolve_py_abs(index: &FileIndex, module_path: &str) -> Option<String> {
    for suffix in [format!("{module_path}.py"), format!("{module_path}/__init__.py")] {
        // Several files may match the suffix; pick the lexicographically smallest for a
        // deterministic result, since HashSet iteration order is not stable.
        if let Some(hit) = index.iter().filter(|path| **path == suffix || path.ends_with(&format!("/{suffix}"))).min() {
            return Some(hit.clone());
        }
    }
    None
}

/// Resolve a Python module base ("pkg/sub") to an exact file, for relative imports.
pub(super) fn resolve_py_exact(index: &FileIndex, base: &str) -> Option<String> {
    [format!("{base}.py"), format!("{base}/__init__.py")].into_iter().find(|candidate| index.contains(candidate))
}

/// Resolve a GDScript `res://` path (or a bare path) to a file in the scan, if present.
pub(super) fn resolve_res(raw: &str, index: &FileIndex) -> Option<String> {
    let stripped = raw.trim_matches(|character| character == '"' || character == '\'');
    let rel = stripped.strip_prefix("res://").unwrap_or(stripped);
    if index.contains(rel) {
        return Some(rel.to_string());
    }
    // Deterministic tie-break over the unordered index.
    index.iter().filter(|path| path.ends_with(&format!("/{rel}"))).min().cloned()
}

/// Resolve a relative TypeScript/JavaScript specifier to a scanned file, trying the common
/// extensions and an `index` file, or `None` for an external (bare) specifier or an unscanned path.
pub(super) fn resolve_ts(from: &str, spec: &str, index: &FileIndex) -> Option<String> {
    if !spec.starts_with('.') {
        return None;
    }
    const EXTENSIONS: [&str; 6] = ["ts", "tsx", "js", "jsx", "mjs", "cjs"];
    let base = resolve_relative(parent_dir(from), spec);
    // The specifier may already name a scanned file (an explicit extension).
    if index.contains(&base) {
        return Some(base);
    }
    // In TS/ESM an explicit `.js`-family extension usually refers to the `.ts` source, so drop a
    // `.js`/`.jsx`/`.mjs`/`.cjs` suffix before trying the source extensions.
    let stem = ["js", "jsx", "mjs", "cjs"].iter().find_map(|ext| base.strip_suffix(&format!(".{ext}"))).unwrap_or(&base);
    EXTENSIONS
        .iter()
        .map(|ext| format!("{stem}.{ext}"))
        .chain(EXTENSIONS.iter().map(|ext| format!("{stem}/index.{ext}")))
        .find(|candidate| index.contains(candidate))
}

/// The scanned `.go` files of the package a Go import path names, or empty when none are in scan.
///
/// Go imports are by package path, not file; the local package is the scanned directory matching
/// the longest trailing segment-suffix of the import path (one directory, chosen deterministically),
/// and every `.go` file directly in it is returned. A single trailing segment can collide with an
/// unrelated directory of the same name (a stdlib `net/http` and a local `http/`); exact go.mod
/// module-path resolution is deferred (ADR 0008), so this stays a suffix heuristic over the scan.
pub(super) fn go_package_files(import_path: &str, index: &FileIndex) -> Vec<String> {
    let segments: Vec<&str> = import_path.split('/').filter(|segment| !segment.is_empty()).collect();
    for take in (1..=segments.len()).rev() {
        let suffix = segments[segments.len() - take..].join("/");
        let directory = index
            .iter()
            .filter(|path| path.ends_with(".go"))
            .map(|path| parent_dir(path))
            .filter(|parent| *parent == suffix || parent.ends_with(&format!("/{suffix}")))
            .min();
        if let Some(directory) = directory {
            let directory = directory.to_string();
            let mut files: Vec<String> = index.iter().filter(|path| path.ends_with(".go") && parent_dir(path) == directory).cloned().collect();
            files.sort();
            return files;
        }
    }
    Vec::new()
}

/// Strip surrounding quotes (", ', or `) from a string literal's text.
pub(super) fn unquote(literal: &str) -> &str {
    literal.trim_matches(|character| character == '"' || character == '\'' || character == '`')
}

/// Resolve a relative path `spec` against directory `dir`, collapsing `.` and `..` segments.
fn resolve_relative(dir: &str, spec: &str) -> String {
    let mut parts: Vec<&str> = if dir.is_empty() { Vec::new() } else { dir.split('/').collect() };
    for segment in spec.split('/') {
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

/// The parent directory of a normalized path ("" when there is none).
pub(super) fn parent_dir(path: &str) -> &str {
    match path.rfind('/') {
        Some(index) => &path[..index],
        None => "",
    }
}

/// The file stem of a normalized path (basename without its extension).
fn file_stem(path: &str) -> &str {
    let base = path.rsplit('/').next().unwrap_or(path);
    match base.rfind('.') {
        Some(index) => &base[..index],
        None => base,
    }
}

/// Join a directory and a relative path, handling an empty directory.
pub(super) fn join(dir: &str, rest: &str) -> String {
    if dir.is_empty() {
        rest.to_string()
    } else {
        format!("{dir}/{rest}")
    }
}

/// Go up from `dir` so that level 1 is `dir` itself, level 2 its parent, and so on.
pub(super) fn go_up(dir: &str, level: usize) -> String {
    let mut current = dir;
    for _ in 1..level {
        current = parent_dir(current);
    }
    current.to_string()
}
