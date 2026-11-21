//! Per-file content checks: the artifact-level rules that read a single file's text (its blurb,
//! docs, filename, emojis, swallowed errors, length, private access) or compare file contents for
//! duplication. Grouped here to keep `check/` from sprawling; the repo/plan-level checks stay above.

pub mod duplication;
pub mod emojis;
pub mod file_length;
pub mod filename_symbol;
pub mod function_docs;
pub mod module_blurb;
pub mod private_access;
pub mod swallowed_errors;
