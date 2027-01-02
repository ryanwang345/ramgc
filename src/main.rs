//! `vitals` — lightweight macOS & Linux terminal system monitor and developer RAM manager.
//!
//! Architecture overview:
//! - [`cli`]: argument parsing and non-interactive subcommand dispatch.
//! - [`config`]: persistent user settings (`~/.config/vitals/config.toml`).
//! - [`state`]: platform-agnostic telemetry domain models, ring buffers, and unit formatters.
//! - [`collectors`]: OS-specific telemetry sampling (macOS IOKit/SMC/libproc & Linux `/proc`/`/sys`).
//! - [`ui`]: interactive `ratatui` terminal dashboard, modals, theming, and i18n.

mod cli;
mod collectors;
mod config;
mod shared;
mod state;
mod ui;

fn main() {
    cli::run();
}
