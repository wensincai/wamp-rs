# wamp-rs

Classic Winamp 2.x, reborn in Rust — running natively on **Windows and macOS**.

This is a cross-platform rewrite of [wamp](https://github.com/wishval/wamp) (Swift/AppKit, macOS-only).
The original project's `.wsz` skin engine, playlist, CUE-sheet support, gapless playback and 10-band EQ
are being ported to a Rust workspace that builds on both platforms.

![wamp-rs UI prototype](_prototype/preview.png)

## Features

- Pixel-accurate Winamp 2.x classic skin rendering (`.wsz`), three docked windows
- Window snapping and docking — dragging the main window carries docked EQ / playlist;
  drag a child window away to undock it
- Playlists with Chinese / Unicode titles (skin bitmap font + system CJK glyph fallback),
  M3U and Jump-to-File
- Gapless CUE playback for FLAC/APE + `.cue`, plus plain MP3, FLAC, AAC/M4A, WAV,
  AIFF and Ogg Vorbis
- Software audio engine: 10-band equalizer, real-time FFT spectrum, resampling
- Real-time oscilloscope: small waveform in the 76×16 vis area by default, double-click (or `V`) for a fullscreen wave + spectrum window; click the vis area to switch to spectrum bars, Esc / click to exit

![Fullscreen oscilloscope](_prototype/visualizer.png)

## Goals

- Real Winamp 2.x classic skins (`.wsz`), pixel for pixel
- Gapless CUE playback, 10-band EQ, real-time spectrum analyzer
- Native look-and-feel on each OS: media keys, system "Now Playing", tray
- No Electron, no web views — Rust end to end

## Status

Milestones M1–M6 complete — see [docs/MIGRATION.md](docs/MIGRATION.md)
for the full migration plan, architecture and milestone schedule.

Supported audio: MP3, FLAC (incl. FLAC/APE + CUE), AAC/M4A, WAV, AIFF, Ogg Vorbis and
Monkey's Audio (`.ape`, via the pure-Rust `ape-decoder` crate).

| Crate | Responsibility | Status |
|---|---|---|
| `wamp-cue` | CUE sheet parsing, encoding detection, track resolution | done |
| `wamp-skin` | `.wsz` unpack, BMP sprite sheets, skin model | done |
| `wamp-playlist` | playlist manager, M3U, Jump-to-File, persistence | done |
| `wamp-audio` | cpal + symphonia/ape-decoder engine, EQ, FFT, gapless scheduling | done |
| `wamp-ui` | device-free software renderer + winit/softbuffer skinned windows | done |
| `wamp-app` | platform shell: media keys, tray, hotkeys, dialogs; `wamp` binary | done |

A high-fidelity interactive UI prototype (built from real `base-2.91.wsz` sprite
slices, with working transport / spectrum / EQ / playlist) lives in `_prototype/index.html`.

## Build & Run

```bash
cargo build --workspace
cargo test --workspace
cargo run -p wamp-app --bin wamp     # launch the skinned player
```

Windows x64 release builds (`wamp.exe`) are attached to
[GitHub Releases](https://github.com/wensincai/wamp-rs/releases).
Build locally with `cargo build --release -p wamp-app`; the binary is placed in
`target/release/wamp.exe`.

```text
wamp                       launch with the built-in base-2.91 skin
wamp <file>...             enqueue audio / .cue / .m3u / folders and start playing
wamp --no-play <file>...   enqueue without starting playback
wamp --skin <file.wsz>     load a specific Winamp skin
wamp --help                usage summary
```

The renderer is split from the window shell, so all pixel-level rendering is
verifiable headlessly; audio-device output, window feel and OS integrations
(media keys / tray / dialogs) still need manual acceptance on real hardware.

## License

MIT. Winamp is a trademark of its owners; wamp-rs is an independent fan project.
