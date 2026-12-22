//! Tabula - lightweight fan-curve and RGB controller for NZXT Smart Device V2.

pub mod accent;
pub mod autostart;
pub mod board_led;
pub mod cam_import;
pub mod config;
pub mod console;
pub mod curve;
pub mod device;
pub mod elevate;
pub mod engine;
pub mod filter;
pub mod gui;
pub mod log;
pub mod profiles;
pub mod ram_led;
pub mod runner;
pub mod status;
pub mod update;
#[cfg(windows)]
pub mod tray;
pub mod sensors;
