//! Check: the module import graph must be acyclic.
//!
//! Builds a file-to-file import graph for TypeScript/JavaScript and Python and reports any
//! import cycle. Scoped to these languages on purpose: Rust and Go permit mutual module
//! references (and the Go compiler already rejects package cycles), so file-level cycle
//! detection there would be a false positive.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::check::RawFinding;
use crate::lang::Language;
use crate::source::SourceFile;

/// A finding bound to the file it belongs to.
pub struct Located {
    /// The file the finding is in.
    pub path: PathBuf,
    /// The violation.
    pub finding: RawFinding,
}

/// Build the import graph over `files` and report every import cycle.
pub fn check(files: &[SourceFile]) -> Vec<Located> {
    // Index every file by its lexically-cleaned path so imports can resolve to a node.
    let cleaned: Vec<String> = files.iter().map(|file| clean_path(&file.path)).collect();
    let mut index: HashMap<String, usize> = HashMap::new();
    for (node, key) in cleaned.iter().enumerate() {
        index.insert(key.clone(), node);
    }

    // Build edges from each importer to the files it imports.
    let mut adjacency: Vec<Vec<usize>> = vec![Vec::new(); files.len()];
    for (node, file) in files.iter().enumerate() {
        let targets = match file.language {
            Some(Language::TypeScript) => resolve_all(&file.path, &specifiers_ts(&file.content), &index, resolve_ts),
            Some(Language::Python) => resolve_all(&file.path, &specifiers_py(&file.content), &index, resolve_py),
            _ => Vec::new(),
        };
        for target in targets {
            // Ignore self-imports; they are not a meaningful cycle here.
            if target != node {
                adjacency[node].push(target);
            }
        }
    }

    // Find strongly-connected components; any with more than one node is a cycle.
    let components = strongly_connected(&adjacency);
    let mut located = Vec::new();
    for component in components {
        if component.len() < 2 {
            continue;
        }
        // Name the cycle by the basenames of its members.
        let names: Vec<String> = component.iter().map(|&node| basename(&files[node].path)).collect();
        let summary = names.join(", ");
        for &node in &component {
            located.push(Located {
                path: files[node].path.clone(),
                finding: RawFinding {
                    rule_id: "import_cycles",
                    line: None,
                    message: format!("file participates in an import cycle with: {summary}"),
                },
            });
        }
    }
    located
}

/// Resolve every specifier to a node index, using the given per-language resolver.
fn resolve_all(
    from: &Path,
    specifiers: &[String],
    index: &HashMap<String, usize>,
    resolver: fn(&Path, &str, &HashMap<String, usize>) -> Option<usize>,
) -> Vec<usize> {
    specifiers
        .iter()
        .filter_map(|specifier| resolver(from, specifier, index))
        .collect()
}

/// Extract relative import specifiers from TypeScript/JavaScript source.
fn specifiers_ts(content: &str) -> Vec<String> {
    let mut found = Vec::new();
    // Pull the quoted target out of each import, re-export, or require form.
    for marker in ["from ", "require(", "import("] {
        let mut from = 0;
        while let Some(relative) = content[from..].find(marker) {
            let start = from + relative + marker.len();
            if let Some(spec) = quoted(&content[start..]) {
                // Only relative specifiers can point inside the repo.
                if spec.starts_with('.') {
                    found.push(spec);
                }
            }
            from = start;
        }
    }
    found
}

/// Read a quoted string at the start of `rest`, after optional whitespace or an open paren.
fn quoted(rest: &str) -> Option<String> {
    // Skip whitespace and a possible opening parenthesis.
    let trimmed = rest.trim_start_matches([' ', '\t', '(']);
    let mut chars = trimmed.chars();
    let quote = chars.next()?;
    if quote != '\'' && quote != '"' && quote != '`' {
        return None;
    }
    // Collect until the matching closing quote.
    let body: String = chars.take_while(|&c| c != quote).collect();
    if body.is_empty() {
        None
    } else {
        Some(body)
    }
}

/// Extract relative import module paths from Python source.
fn specifiers_py(content: &str) -> Vec<String> {
    let mut found = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim_start();
        // Only `from .module import ...` relative imports resolve inside the repo reliably.
        if let Some(rest) = trimmed.strip_prefix("from ") {
            let module = rest.split_whitespace().next().unwrap_or("");
            if module.starts_with('.') {
                found.push(module.to_string());
            }
        }
    }
    found
}

/// Resolve a TypeScript/JavaScript relative specifier to a file node.
fn resolve_ts(from: &Path, spec: &str, index: &HashMap<String, usize>) -> Option<usize> {
    let base = from.parent().unwrap_or_else(|| Path::new(""));
    // Try the specifier directly, then common extensions and index files.
    const SUFFIXES: &[&str] = &[
        "", ".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs", "/index.ts", "/index.tsx",
        "/index.js", "/index.jsx",
    ];
    for suffix in SUFFIXES {
        let candidate = clean_path(&base.join(format!("{spec}{suffix}")));
        if let Some(&node) = index.get(&candidate) {
            return Some(node);
        }
    }
    None
}

/// Resolve a Python relative module (`.mod`, `..pkg.mod`) to a file node.
fn resolve_py(from: &Path, spec: &str, index: &HashMap<String, usize>) -> Option<usize> {
    // Count the leading dots: one means the current package, each extra climbs a level.
    let dots = spec.chars().take_while(|&c| c == '.').count();
    let module = &spec[dots..];
    let mut base = from.parent().unwrap_or_else(|| Path::new("")).to_path_buf();
    // Each dot beyond the first climbs one directory.
    for _ in 1..dots {
        base = base.parent().map(Path::to_path_buf).unwrap_or(base);
    }
    // The dotted remainder becomes a path under the resolved package directory.
    let relative = module.replace('.', "/");
    for suffix in [".py", "/__init__.py"] {
        let candidate = clean_path(&base.join(format!("{relative}{suffix}")));
        if let Some(&node) = index.get(&candidate) {
            return Some(node);
        }
    }
    None
}

/// Lexically clean a path into a normalized `a/b/c` string, resolving `.` and `..`.
fn clean_path(path: &Path) -> String {
    let mut parts: Vec<String> = Vec::new();
    for component in path.components() {
        match component.as_os_str().to_str() {
            Some(".") => {}
            Some("..") => {
                parts.pop();
            }
            Some(name) => parts.push(name.to_string()),
            None => {}
        }
    }
    parts.join("/")
}

/// The final path component, for naming a cycle.
fn basename(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("?")
        .to_string()
}

/// Return the strongly-connected components of a directed graph (Tarjan's algorithm).
fn strongly_connected(adjacency: &[Vec<usize>]) -> Vec<Vec<usize>> {
    let mut state = Tarjan {
        adjacency,
        index_of: vec![None; adjacency.len()],
        lowlink: vec![0; adjacency.len()],
        on_stack: vec![false; adjacency.len()],
        stack: Vec::new(),
        next_index: 0,
        components: Vec::new(),
    };
    // Visit every node not yet assigned an index.
    for node in 0..adjacency.len() {
        if state.index_of[node].is_none() {
            state.connect(node);
        }
    }
    state.components
}

/// Working state for Tarjan's strongly-connected-components algorithm.
struct Tarjan<'a> {
    adjacency: &'a [Vec<usize>],
    index_of: Vec<Option<usize>>,
    lowlink: Vec<usize>,
    on_stack: Vec<bool>,
    stack: Vec<usize>,
    next_index: usize,
    components: Vec<Vec<usize>>,
}

impl Tarjan<'_> {
    /// Depth-first visit that assigns `node` to a strongly-connected component.
    fn connect(&mut self, node: usize) {
        // Assign this node the next index and push it on the stack.
        self.index_of[node] = Some(self.next_index);
        self.lowlink[node] = self.next_index;
        self.next_index += 1;
        self.stack.push(node);
        self.on_stack[node] = true;

        // Explore successors, updating the lowlink. Copy the row so the recursive call
        // can take a mutable borrow of self without conflicting with this iteration.
        let successors = self.adjacency[node].clone();
        for &next in &successors {
            match self.index_of[next] {
                None => {
                    self.connect(next);
                    self.lowlink[node] = self.lowlink[node].min(self.lowlink[next]);
                }
                Some(next_index) if self.on_stack[next] => {
                    self.lowlink[node] = self.lowlink[node].min(next_index);
                }
                _ => {}
            }
        }

        // A root node closes off a component.
        if self.index_of[node] == Some(self.lowlink[node]) {
            let mut component = Vec::new();
            loop {
                let member = self.stack.pop().expect("stack holds the component members");
                self.on_stack[member] = false;
                component.push(member);
                if member == node {
                    break;
                }
            }
            self.components.push(component);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::Language;

    /// Build a source file fixture at `path` with the given content.
    fn file(path: &str, content: &str) -> SourceFile {
        SourceFile {
            path: PathBuf::from(path),
            content: content.to_string(),
            language: Language::from_path(Path::new(path)),
        }
    }

    #[test]
    fn detects_a_two_file_cycle() {
        // a imports b and b imports a: a cycle.
        let files = vec![
            file("src/a.ts", "import { b } from './b';\n"),
            file("src/b.ts", "import { a } from './a';\n"),
        ];
        let findings = check(&files);
        assert_eq!(findings.len(), 2);
    }

    #[test]
    fn passes_an_acyclic_graph() {
        // a imports b, b imports nothing: no cycle.
        let files = vec![
            file("src/a.ts", "import { b } from './b';\n"),
            file("src/b.ts", "export const b = 1;\n"),
        ];
        assert!(check(&files).is_empty());
    }
}
