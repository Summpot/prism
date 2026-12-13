pub mod ffi;
pub mod prism;

pub use ffi::*;
pub use prism::run;

uniffi::setup_scaffolding!("prism_native");

/// Shared by the CLI, server metadata, the desktop and its updater.
pub const VERSION: &str = env!("PRISM_VERSION");
