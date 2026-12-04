#![forbid(unsafe_code)]

//! Shared process capability for tools, hooks, frontends, and protocol plugins.
//!
//! It centralizes bounded stdout/stderr capture, controlled environment
//! construction, stdin feeding and timeouts. The crate is a reusable mechanism
//! rather than a model-facing handler: higher-level plugins decide which
//! programs may run and expose the relevant operation.

mod capture;
pub mod env;
mod group;

pub use capture::{CommandOutput, command, feed};
pub use group::{Group, scope};

/// The shell a command line is handed to.
///
/// Named by path, and bash where there is one. `sh` is looked for along
/// `PATH` on every command, and on macOS what it finds then starts bash
/// itself: over a millisecond in front of each command, which is more than
/// the rest of running one costs. And bash is what the command lines are
/// written in — a model's `[[` and arrays fail where `sh` is dash.
pub fn shell() -> &'static str {
    static SHELL: std::sync::LazyLock<&str> = std::sync::LazyLock::new(|| {
        if std::path::Path::new("/bin/bash").exists() { "/bin/bash" } else { "/bin/sh" }
    });
    *SHELL
}
