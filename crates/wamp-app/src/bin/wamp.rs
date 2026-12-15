//! `wamp` binary — the runnable WAMP-rs player.
//!
//! Usage:
//!   wamp                       launch the skinned player with the built-in skin
//!   wamp <file>...             launch, enqueue audio/CUE/M3U/folders and play
//!   wamp --no-play <file>...   launch and enqueue without starting playback
//!   wamp --skin <file.wsz>     launch with a specific Winamp skin

// Release builds are a GUI app: no console window pops up behind the player
// when launched from Explorer. Debug builds keep the console for logs.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

/// A GUI-subsystem process has no console by default; re-attach to the parent
/// console so `--help` and argument errors are still visible when run from a
/// terminal.
#[cfg(all(target_os = "windows", not(debug_assertions)))]
fn attach_parent_console() {
    extern "system" {
        fn AttachConsole(process_id: u32) -> i32;
    }
    // ATTACH_PARENT_PROCESS = -1
    unsafe {
        AttachConsole(u32::MAX);
    }
}

#[cfg(not(all(target_os = "windows", not(debug_assertions))))]
fn attach_parent_console() {}

fn main() {
    env_logger::init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let options = match wamp_app::parse_args(args) {
        Ok(wamp_app::ParseOutcome::Help) => {
            attach_parent_console();
            println!("{}", wamp_app::cli::USAGE);
            return;
        }
        Ok(wamp_app::ParseOutcome::Run(o)) => o,
        Err(e) => {
            attach_parent_console();
            eprintln!("wamp: {e}\n\n{}", wamp_app::cli::USAGE);
            std::process::exit(2);
        }
    };
    if let Err(e) = wamp_app::run_app_with(options) {
        log::error!("application error: {}", e);
        std::process::exit(1);
    }
}
