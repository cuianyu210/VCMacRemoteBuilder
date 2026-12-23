#![cfg_attr(not(test), windows_subsystem = "windows")]
mod assistant;
mod engine;
mod intent;
mod macho;
mod native;
mod provider;
mod setup;
mod ssh_login;
mod transport;
mod vault;
include!("app.rs");
