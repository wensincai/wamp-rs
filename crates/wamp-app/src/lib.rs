//! wamp-app — platform shell that ties M1–M5 into a runnable player.
//!
//! Module map:
//! - [`actions`]  — device-independent shell command model + binding tables
//! - [`media`]    — souvlaki media controls / Now Playing facade
//! - [`dialogs`]  — rfd file dialogs + path classification
//! - [`app`]      — `AppState`: the device-independent application state machine
//! - [`shell`]    — desktop entry point wiring winit + tray + media (desktop only)
//!
//! The state machine is deliberately independent of OS handles so the whole
//! command flow (media key → action → playlist/engine) can be tested headlessly.

pub mod actions;
pub mod app;
pub mod cli;
pub mod dialogs;
pub mod media;

pub use actions::ShellAction;
pub use app::{AppState, AppStateSnapshot, LoadSummary};
pub use cli::{parse_args, CliError, ParseOutcome, StartupOptions};
pub use media::{MediaNotification, NowPlaying, PlaybackStatus};

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub mod shell;
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub use shell::{run_app, run_app_with, AppRenderer};
