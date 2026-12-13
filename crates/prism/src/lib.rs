pub mod prism;

pub use prism::run;

/// Shared by the CLI, server metadata, the desktop and its updater.
pub const VERSION: &str = env!("PRISM_VERSION");
