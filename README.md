# wamp-rs

Classic Winamp 2.x, reborn in Rust — running natively on **Windows and macOS**.

This is a cross-platform rewrite of [wamp](https://github.com/wishval/wamp) (Swift/AppKit, macOS-only).
The original project's `.wsz` skin engine, playlist, CUE-sheet support, gapless playback and 10-band EQ
are being ported to a Rust workspace that builds on both platforms.

## Goals

- Real Winamp 2.x classic skins (`.wsz`), pixel for pixel
- Gapless CUE playback, 10-band EQ, real-time spectrum analyzer
- Native look-and-feel on each OS: media keys, system "Now Playing", tray
- No Electron, no web views — Rust end to end

## Status

Milestone M1 in progress — see [docs/MIGRATION.md](docs/MIGRATION.md) for the full
migration plan, architecture and milestone schedule.

| Crate | Responsibility |
|---|---|
| `wamp-cue` | CUE sheet parsing, encoding detection, track resolution |
| `wamp-skin` (planned) | `.wsz` unpack, BMP sprite sheets, skin model |
| `wamp-playlist` (planned) | playlist manager, M3U, Jump-to-File, persistence |
| `wamp-audio` (planned) | cpal + symphonia engine, EQ, FFT, gapless scheduling |
| `wamp-ui` (planned) | winit + software-rendered skinned UI |
| `wamp-app` (planned) | platform shell: media keys, tray, hotkeys, dialogs |

## Build

```bash
cargo build --workspace
cargo test --workspace
```

## License

MIT. Winamp is a trademark of its owners; wamp-rs is an independent fan project.
