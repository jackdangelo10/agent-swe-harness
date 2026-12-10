//! A snapshot of a repository's refs and working tree, to detect what an executor changed.
//!
//! An edit executor may change files but must not move refs, and a failed executor that
//! changed files must not be followed by another. Comparing two snapshots answers both.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::process::Command;

use anyhow::{bail, Context, Result};

/// The refs and working-tree content of a repository at one moment.
#[derive(Debug, PartialEq, Eq)]
pub struct RepoState {
    /// HEAD's target and commit, plus every ref and the object it names.
    refs: String,
    /// `git status --porcelain`, one entry per line.
    status: String,
    /// A digest of tracked changes and of every untracked file's content.
    content: u64,
}

impl RepoState {
    /// Snapshot the repository at `repo`; errors when it is not a git work tree.
    pub fn capture(repo: &Path) -> Result<Self> {
        // The ref listing fails outside a repository, which is the error the caller needs.
        let all_refs = git(repo, &["for-each-ref", "--format=%(refname) %(objectname)"])?
            .context("not a git repository: edit tasks need one for the ref and change checks")?;
        // An unborn or detached HEAD makes these two fail; an empty value still compares correctly.
        let head = git(repo, &["rev-parse", "--verify", "-q", "HEAD"])?.unwrap_or_default();
        let branch = git(repo, &["symbolic-ref", "-q", "HEAD"])?.unwrap_or_default();
        let status = git(repo, &["status", "--porcelain"])?.context("reading git status")?;
        // Tracked content: against HEAD when it exists, else the index-relative diff.
        let tracked = match git(repo, &["diff", "HEAD"])? {
            Some(diff) => diff,
            None => git(repo, &["diff"])?.unwrap_or_default(),
        };
        let untracked = git(repo, &["ls-files", "--others", "--exclude-standard"])?.unwrap_or_default();
        let mut hasher = DefaultHasher::new();
        tracked.hash(&mut hasher);
        for path in untracked.lines() {
            // A file that vanished mid-scan hashes as absent rather than failing the snapshot.
            path.hash(&mut hasher);
            std::fs::read(repo.join(path)).ok().hash(&mut hasher);
        }
        Ok(Self { refs: format!("{branch}\n{head}\n{all_refs}"), status, content: hasher.finish() })
    }

    /// Whether HEAD or any ref differs between this snapshot and a later one.
    pub fn refs_moved(&self, later: &Self) -> bool {
        self.refs != later.refs
    }

    /// Whether the working tree's content differs between this snapshot and a later one.
    pub fn tree_changed(&self, later: &Self) -> bool {
        self.status != later.status || self.content != later.content
    }

    /// The status entries present in `later` but not in this snapshot.
    pub fn new_entries(&self, later: &Self) -> Vec<String> {
        later.status.lines().filter(|line| !self.status.lines().any(|old| old == *line)).map(str::to_string).collect()
    }
}

/// Run git in `repo`; `None` when git ran but exited non-zero, an error when it could not run.
fn git(repo: &Path, args: &[&str]) -> Result<Option<String>> {
    let output = Command::new("git").args(args).current_dir(repo).output().context("running git")?;
    if !output.status.success() {
        return Ok(None);
    }
    match String::from_utf8(output.stdout) {
        Ok(text) => Ok(Some(text)),
        Err(_) => bail!("git {} printed invalid UTF-8", args.join(" ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::verify::{git_in, init_test_repo};

    #[test]
    fn detects_tree_changes_and_ref_moves_separately() {
        let repo = std::env::temp_dir().join(format!("swe-harness-offload-state-{}", std::process::id()));
        init_test_repo(&repo);
        std::fs::write(repo.join("a.txt"), "one").expect("write");
        git_in(&repo, &["add", "-A"]);
        git_in(&repo, &["commit", "-q", "-m", "init"]);
        let start = RepoState::capture(&repo).expect("snapshot");
        // An edit to a tracked file and a new untracked file change the tree, not the refs.
        std::fs::write(repo.join("a.txt"), "two").expect("edit");
        std::fs::write(repo.join("b.txt"), "new").expect("add");
        let edited = RepoState::capture(&repo).expect("snapshot");
        assert!(start.tree_changed(&edited));
        assert!(!start.refs_moved(&edited));
        assert_eq!(start.new_entries(&edited).len(), 2);
        // Editing an already-untracked file is still a change.
        std::fs::write(repo.join("b.txt"), "newer").expect("edit untracked");
        assert!(edited.tree_changed(&RepoState::capture(&repo).expect("snapshot")));
        // A commit moves the refs.
        git_in(&repo, &["add", "-A"]);
        git_in(&repo, &["commit", "-q", "-m", "more"]);
        assert!(start.refs_moved(&RepoState::capture(&repo).expect("snapshot")));
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn outside_a_repository_is_an_error() {
        let dir = std::env::temp_dir().join(format!("swe-harness-offload-norepo-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create dir");
        assert!(RepoState::capture(&dir).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
