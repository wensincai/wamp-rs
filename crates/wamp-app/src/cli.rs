//! Command-line parsing for the `wamp` binary.
//!
//! Kept free of any OS/window dependency so it can be unit-tested headlessly.

use std::path::PathBuf;

/// Everything the shell needs to know before the first frame is drawn.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct StartupOptions {
    /// Explicit `.wsz` skin path (`--skin <file>`); `None` uses the embedded
    /// `base-2.91` skin.
    pub skin: Option<PathBuf>,
    /// Audio / CUE / M3U files or folders to enqueue at startup.
    pub files: Vec<PathBuf>,
    /// Whether to start playback right after enqueueing (Winamp behaviour for
    /// `winamp.exe <file>`).
    pub autoplay: bool,
}

/// Result of a failed argument parse: the user-facing message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliError(pub String);

impl std::fmt::Display for CliError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CliError {}

/// Usage text shown for `--help` / `-h`.
pub const USAGE: &str = "\
WAMP-rs — a skinned Winamp-compatible player

USAGE:
    wamp [OPTIONS] [FILE]...

OPTIONS:
    --skin <FILE>    Load a Winamp skin (.wsz) instead of the built-in one
    --no-play        Enqueue FILEs without starting playback
    -h, --help       Print this help and exit

FILE may be an audio file (mp3/flac/aac/m4a/wav/aiff/ogg), a CUE sheet,
an M3U/M3U8 playlist, or a folder (scanned recursively).";

/// Outcome of parsing: run the app, or print help and exit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseOutcome {
    Run(StartupOptions),
    Help,
}

/// Parse command-line arguments (without argv[0]).
pub fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<ParseOutcome, CliError> {
    let mut opts = StartupOptions::default();
    let mut no_play = false;
    let mut it = args.into_iter();

    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(ParseOutcome::Help),
            "--no-play" => no_play = true,
            "--skin" => {
                let value = it
                    .next()
                    .filter(|v| !v.starts_with('-'))
                    .ok_or_else(|| CliError("--skin requires a .wsz file path".into()))?;
                opts.skin = Some(PathBuf::from(value));
            }
            _ if arg.starts_with("--skin=") => {
                let value = &arg["--skin=".len()..];
                if value.is_empty() {
                    return Err(CliError("--skin requires a .wsz file path".into()));
                }
                opts.skin = Some(PathBuf::from(value));
            }
            _ if arg.starts_with("--") => {
                return Err(CliError(format!("unknown option: {arg}")));
            }
            _ => opts.files.push(PathBuf::from(arg)),
        }
    }

    // Winamp starts playing right after being handed files; --no-play opts out.
    opts.autoplay = !opts.files.is_empty() && !no_play;
    Ok(ParseOutcome::Run(opts))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> StartupOptions {
        match parse_args(args.iter().map(|s| s.to_string())).unwrap() {
            ParseOutcome::Run(o) => o,
            ParseOutcome::Help => panic!("unexpected help"),
        }
    }

    #[test]
    fn empty_args_defaults() {
        let o = parse(&[]);
        assert_eq!(o, StartupOptions::default());
        assert!(!o.autoplay);
        assert!(o.skin.is_none());
    }

    #[test]
    fn files_enable_autoplay() {
        let o = parse(&["a.mp3", "album.cue"]);
        assert_eq!(o.files.len(), 2);
        assert!(o.autoplay);
    }

    #[test]
    fn no_play_flag_disables_autoplay() {
        let o = parse(&["--no-play", "a.mp3"]);
        assert_eq!(o.files.len(), 1);
        assert!(!o.autoplay);
    }

    #[test]
    fn skin_both_forms() {
        assert_eq!(
            parse(&["--skin", "x.wsz"]).skin,
            Some(PathBuf::from("x.wsz"))
        );
        assert_eq!(parse(&["--skin=y.wsz"]).skin, Some(PathBuf::from("y.wsz")));
    }

    #[test]
    fn skin_without_value_is_error() {
        assert!(parse_args(["--skin".to_string()]).is_err());
        assert!(parse_args(["--skin=".to_string()]).is_err());
        assert!(parse_args(["--skin".to_string(), "--no-play".to_string()]).is_err());
    }

    #[test]
    fn unknown_option_is_error() {
        let e = parse_args(["--bogus".to_string()]).unwrap_err();
        assert!(e.0.contains("unknown option"));
    }

    #[test]
    fn help_is_not_error() {
        assert_eq!(
            parse_args(["--help".to_string()]).unwrap(),
            ParseOutcome::Help
        );
        assert_eq!(parse_args(["-h".to_string()]).unwrap(), ParseOutcome::Help);
    }
}
