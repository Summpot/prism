pub mod acme;
pub mod admin;
pub mod app;
pub mod auth;
pub(crate) mod client_api;
pub(crate) mod client_config;
pub mod control;
pub mod config;
mod doh;
pub(crate) mod identity;
pub mod logging;
pub mod middleware;
pub(crate) mod middleware_names;
pub(crate) mod middleware_settings;
pub mod net;
pub mod proxy;
pub mod router;
pub mod runtime_paths;
pub(crate) mod services;
mod shutdown;
pub mod storage;
pub mod telemetry;
pub mod tunnel;
pub mod updater;


pub async fn run(
    config_path: Option<std::path::PathBuf>,
    workdir: Option<std::path::PathBuf>,
    middleware_dir: Option<std::path::PathBuf>,
) -> anyhow::Result<()> {
    app::run(config_path, workdir, middleware_dir).await
}
