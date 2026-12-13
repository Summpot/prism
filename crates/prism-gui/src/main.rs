#![cfg_attr(windows, windows_subsystem = "windows")]

mod admin_api;
mod backend;
mod extensions;
mod i18n;
mod integration;
mod links;
mod logs;
mod metrics;
mod model;
mod navigation;
mod preferences;
mod profiles;

mod desktop;
mod views;

fn main() -> anyhow::Result<()> {
    desktop::run()
}
