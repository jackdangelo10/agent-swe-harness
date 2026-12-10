//! The leaf CLI command handlers.
//!
//! Each submodule implements one `swe-harness` subcommand end to end. The core modules
//! (`check`, `rules`, `source`, `config`, `lang`, `report`) stay at the crate root; this
//! groups the command surface so the root does not sprawl.

pub mod baseline;
pub mod claude_settings;
pub mod deps;
pub mod efficiency;
pub mod guard;
pub mod hook;
pub mod init;
pub mod lint;
pub mod offload;
pub mod plan;
pub mod registry;
pub mod score;
pub mod uninstall;
pub mod verify;
