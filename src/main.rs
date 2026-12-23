#![cfg_attr(not(test), windows_subsystem = "windows")]
mod engine;
mod macho;
mod native;
mod setup;
mod transport;
include!("app.rs");
