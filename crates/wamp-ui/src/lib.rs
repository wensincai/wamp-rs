//! wamp-ui — Winamp 2.x skinned UI: software renderer + winit shell, ported
//! from wamp (Swift) `Wamp/UI/` and `Wamp/Skinning/`.
//!
//! Module map:
//! - [`framebuffer`] — device-independent RGBA canvas, sprite blit, seven-segment font
//! - [`viewport`]    — composes main / EQ / playlist windows from a `SkinModel` + `UiState`
//! - [`window`]      — winit + softbuffer desktop shell (desktop targets only)
//!
//! The renderer is deliberately split from the window shell: every pixel can
//! be verified headlessly, which is how M5's `base-2.91` regression is tested.

pub mod framebuffer;
pub mod interaction;
pub mod snap;
pub mod text;
pub mod viewport;

pub use framebuffer::Framebuffer;
pub use viewport::{UiState, MAIN_H, MAIN_W, PLAYLIST_W};

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub mod window;
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub use window::{copy_framebuffer, DrawArgs, Panel, PanelRenderer, UiEvent};
