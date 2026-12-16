//! winit + softbuffer window shell.
//!
//! Owns three OS windows (main / EQ / playlist), a shared event loop, and
//! an application-supplied draw callback that returns a `Framebuffer`. The
//! renderer logic itself lives in `viewport.rs` and is fully device-free.
//!
//! Skinned windows are borderless (Winamp draws its own title bar). To keep
//! sprite coordinates pixel-exact on HiDPI displays, each window is sized in
//! *physical* pixels as `logical_size * integer_scale`, and the renderer is
//! invoked with that same integer scale so the framebuffer matches the
//! softbuffer surface 1:1 — no black letterboxing.

use crate::framebuffer::Framebuffer;
use crate::snap::{snap_rect, Obstacle, Rect, MIN_OVERLAP_LOGICAL_PX, SNAP_LOGICAL_PX};
use softbuffer::{Context, Surface};
use std::collections::HashMap;
use std::num::NonZeroU32;
use std::rc::Rc;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize, Position};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

/// Which of the three windows is being drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Panel {
    Main,
    Eq,
    Playlist,
    /// Borderless, screen-sized oscilloscope window (double-click the main
    /// window's visualization area to open it).
    Visualizer,
}

/// Arguments passed to the draw callback for one frame. `width`/`height` are
/// *logical* pixels (275×116 / 275×232); the returned framebuffer is expected
/// to be `width * scale` by `height * scale` physical pixels.
#[derive(Debug, Clone, Copy)]
pub struct DrawArgs<'a> {
    pub panel: Panel,
    pub width: u32,
    pub height: u32,
    pub scale: u32,
    pub frame: f64,
    pub _marker: std::marker::PhantomData<&'a ()>,
}

/// Callback the app implements to render a panel into a framebuffer and
/// handle UI input events.
pub trait PanelRenderer {
    fn draw(&mut self, args: DrawArgs<'_>) -> Framebuffer;
    /// A pointer press / drag / release or key press for one panel.
    /// Coordinates are panel-local logical skin pixels.
    fn on_event(&mut self, _event: &UiEvent) {}
    /// Whether a panel window should currently be visible (EQ/PL toggles).
    fn panel_visible(&self, _panel: Panel) -> bool {
        true
    }
}

/// Generic UI event produced by the window shell and forwarded to the app.
#[derive(Debug, Clone)]
pub enum UiEvent {
    /// A pointer press at panel-local *logical* pixel coordinates.
    PointerDown { panel: Panel, x: i32, y: i32 },
    /// A pointer move while the left button is held on the panel (slider drags).
    PointerMove { panel: Panel, x: i32, y: i32 },
    /// The left button was released on the panel.
    PointerUp { panel: Panel, x: i32, y: i32 },
    /// Two left presses on the same spot within 400 ms.
    DoubleClick { panel: Panel, x: i32, y: i32 },
    /// A key press while a window is focused.
    Key(char),
    /// The user closed one of the windows.
    PanelClosed(Panel),
    /// The shell wants to quit (close button on main).
    Quit,
}

struct PanelSurface {
    surface: Surface<Rc<Window>, Rc<Window>>,
    window: Rc<Window>,
    /// Integer scale used for this window's framebuffer.
    scale: u32,
    /// Logical size (the skin's native size for this panel).
    logical: (u32, u32),
    /// Last cursor position seen for this window, in physical pixels.
    cursor: (f64, f64),
    /// Last size passed to `softbuffer::Surface::resize`, to avoid resizing
    /// (and reallocating the buffer) on every single paint.
    surface_size: (u32, u32),
    /// Last known window top-left in physical screen pixels. Kept in sync with
    /// `set_outer_position` so drag/dock math does not depend on querying the
    /// OS (which is expensive and unreliable for hidden windows).
    pos: (i32, i32),
}

/// State captured when the user starts dragging a window by its title bar.
struct DragState {
    id: WindowId,
    panel: Panel,
    /// Screen-space cursor position (physical pixels) at press time.
    start_cursor: (i32, i32),
    /// Dragged window position (physical screen pixels) at press time.
    start_outer: (i32, i32),
    /// All panels moving with this drag (the dragged panel plus its docked
    /// children), each with its position at press time.
    members: Vec<(Panel, (i32, i32))>,
    /// Panel the dragged window was last snapped flush against; committed as a
    /// dock relationship on mouse release.
    dock_target: Option<Panel>,
}

fn panel_index(panel: Panel) -> usize {
    match panel {
        Panel::Main => 0,
        Panel::Eq => 1,
        Panel::Playlist => 2,
        Panel::Visualizer => 3,
    }
}

fn panel_from_index(index: usize) -> Option<Panel> {
    match index {
        0 => Some(Panel::Main),
        1 => Some(Panel::Eq),
        2 => Some(Panel::Playlist),
        _ => None,
    }
}

/// Screen-space cursor position in physical pixels. Using global coordinates
/// is essential while moving a window: winit's `CursorMoved` position is
/// window-local, so feeding it back into the drag calculation causes the
/// window to chase its own movement and jitter badly.
#[cfg(target_os = "windows")]
fn global_cursor() -> Option<(i32, i32)> {
    let mut point = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
    // SAFETY: GetCursorPos only writes to the provided POINT.
    if unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut point) } != 0 {
        Some((point.x, point.y))
    } else {
        None
    }
}

#[cfg(not(target_os = "windows"))]
fn global_cursor() -> Option<(i32, i32)> {
    None
}

/// The winit application handler driving all panels.
pub struct ShellApp<R: PanelRenderer> {
    renderer: R,
    min_scale: u32,
    surfaces: HashMap<WindowId, (Panel, PanelSurface)>,
    id_to_panel: HashMap<WindowId, Panel>,
    panel_to_id: HashMap<Panel, WindowId>,
    events: Vec<UiEvent>,
    /// Title-bar window move drag.
    drag: Option<DragState>,
    /// Window that received a body press; stays set until button release so
    /// CursorMoved is forwarded as `PointerMove` for slider drags.
    body_press: Option<WindowId>,
    /// Last known visibility per panel, to avoid redundant set_visible calls.
    panel_visible: HashMap<Panel, bool>,
    /// Dock tree: child panel -> panel it is attached to. Dragging a parent
    /// carries all descendants; dragging a non-main child detaches it first.
    dock_parent: HashMap<Panel, Panel>,
    last_cursor: (f64, f64),
    /// Used to synthesise double-clicks from winit's raw mouse presses.
    last_click: Option<(WindowId, i32, i32, std::time::Instant)>,
    /// Physical size of the primary monitor, for the fullscreen visualizer.
    screen_size: (u32, u32),
    /// Monitor DPI scale, used to size the visualizer in logical pixels.
    screen_scale: u32,
}

impl<R: PanelRenderer> ShellApp<R> {
    /// Render and present one panel right now.
    ///
    /// This intentionally does **not** wait for `RedrawRequested`: on Windows
    /// winit requests repaints with `RedrawWindow(RDW_INTERNALPAINT)`, and the
    /// OS never delivers `WM_PAINT` to a window that is fully covered by
    /// another window. Driving the present from the event loop keeps every
    /// panel painted even when it is occluded (its surface then shows as soon
    /// as it becomes visible again).
    fn paint_panel(&mut self, id: WindowId) {
        // Do not repaint while the user is dragging a window: the content is
        // static, and repainting competes with window moves for the event
        // loop / GPU, which makes dragging feel heavy and jittery.
        if self.drag.is_some() {
            return;
        }
        let (scale, logical) = match self.surfaces.get(&id) {
            Some((_, ps)) => (ps.scale, ps.logical),
            None => return,
        };
        let Some(&panel) = self.id_to_panel.get(&id) else {
            return;
        };
        let phys_w = logical.0 * scale;
        let phys_h = logical.1 * scale;
        let fb = self.renderer.draw(DrawArgs {
            panel,
            width: logical.0,
            height: logical.1,
            scale,
            frame: 0.0,
            _marker: std::marker::PhantomData,
        });
        if let Some((_, ps)) = self.surfaces.get_mut(&id) {
            if let (Some(nw), Some(nh)) = (NonZeroU32::new(phys_w), NonZeroU32::new(phys_h)) {
                if ps.surface_size != (phys_w, phys_h) {
                    if let Err(e) = ps.surface.resize(nw, nh) {
                        log::warn!("resize {:?} failed: {}", panel, e);
                    }
                    ps.surface_size = (phys_w, phys_h);
                }
            }
            let mut buf = match ps.surface.buffer_mut() {
                Ok(b) => b,
                Err(e) => {
                    log::warn!("buffer_mut {:?} failed: {}", panel, e);
                    return;
                }
            };
            copy_framebuffer(&fb, &mut buf);
            if let Err(e) = buf.present() {
                log::warn!("present {:?} failed: {}", panel, e);
            }
        }
    }

    fn create_panel(
        &mut self,
        event_loop: &ActiveEventLoop,
        panel: Panel,
        title: &str,
        (lw, lh): (u32, u32),
        position: (i32, i32),
    ) {
        let visualizer = panel == Panel::Visualizer;
        let scale = self.min_scale.max(self.screen_scale.max(1));
        // The fullscreen scope covers the primary monitor: a borderless
        // window at (0,0) sized in physical pixels, with logical size chosen
        // so the framebuffer matches the softbuffer surface exactly.
        let (lw, lh, position) = if visualizer {
            (
                (self.screen_size.0 / scale).max(320),
                (self.screen_size.1 / scale).max(200),
                (0, 0),
            )
        } else {
            (lw, lh, position)
        };
        let attrs = Window::default_attributes()
            .with_title(title)
            .with_decorations(false)
            .with_resizable(false)
            .with_visible(!visualizer)
            .with_position(Position::Logical(LogicalPosition::new(
                position.0 as f64,
                position.1 as f64,
            )))
            .with_inner_size(LogicalSize::new(lw as f64, lh as f64));
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Rc::new(w),
            Err(e) => {
                log::warn!("failed to create {:?} window: {}", panel, e);
                return;
            }
        };
        // Integer scale: honour the caller's minimum and round up the OS DPI
        // factor so physical pixels are an exact multiple of skin pixels.
        let dpi = window.scale_factor().round().max(1.0) as u32;
        let scale = self.min_scale.max(dpi);
        let _ = window.request_inner_size(PhysicalSize::new(lw * scale, lh * scale));
        // Re-assert the staggered layout in physical pixels now that the DPI
        // scale is known, so panels never overlap on HiDPI displays.
        window.set_outer_position(PhysicalPosition::new(
            position.0 * scale as i32,
            position.1 * scale as i32,
        ));

        let context = match Context::new(window.clone()) {
            Ok(c) => c,
            Err(e) => {
                log::warn!("failed to create softbuffer context: {}", e);
                return;
            }
        };
        let surface = match Surface::new(&context, window.clone()) {
            Ok(s) => s,
            Err(e) => {
                log::warn!("failed to create softbuffer surface: {}", e);
                return;
            }
        };
        let id = window.id();
        self.id_to_panel.insert(id, panel);
        self.panel_to_id.insert(panel, id);
        self.panel_visible.insert(panel, !visualizer);
        self.surfaces.insert(
            id,
            (
                panel,
                PanelSurface {
                    surface,
                    window,
                    scale,
                    logical: (lw, lh),
                    cursor: (0.0, 0.0),
                    surface_size: (0, 0),
                    pos: (position.0 * scale as i32, position.1 * scale as i32),
                },
            ),
        );
    }

    /// Show or hide a panel window (EQ / PL toggles).
    pub fn set_panel_visible(&self, panel: Panel, visible: bool) {
        if let Some(&id) = self.panel_to_id.get(&panel) {
            if let Some((_, ps)) = self.surfaces.get(&id) {
                ps.window.set_visible(visible);
            }
        }
    }

    /// Take all queued UI events (called by the app each frame).
    pub fn drain_events(&mut self) -> Vec<UiEvent> {
        std::mem::take(&mut self.events)
    }

    /// Feed queued events into the renderer and sync EQ/PL window visibility.
    fn apply_events(&mut self) {
        let events = std::mem::take(&mut self.events);
        for ev in &events {
            self.renderer.on_event(ev);
        }
    }

    fn sync_visibility(&mut self) {
        for panel in [Panel::Main, Panel::Eq, Panel::Playlist, Panel::Visualizer] {
            let desired = self.renderer.panel_visible(panel);
            let prev = self.panel_visible.entry(panel).or_insert(true);
            if *prev != desired {
                *prev = desired;
                if let Some(&id) = self.panel_to_id.get(&panel) {
                    if let Some((_, ps)) = self.surfaces.get(&id) {
                        ps.window.set_visible(desired);
                    }
                }
            }
        }
    }

    /// Logical pointer position for `id`: prefer the live OS cursor position
    /// (accurate even if no `CursorMoved` preceded the press), fall back to
    /// the last observed cursor event.
    fn logical_cursor(&self, id: WindowId) -> Option<(f64, f64)> {
        let (_, ps) = self.surfaces.get(&id)?;
        let (px, py) = ps.cursor;
        Some((px / ps.scale as f64, py / ps.scale as f64))
    }

    /// Handle a press in a window's self-drawn title bar: top-right closes,
    /// elsewhere starts a drag. Presses below the title bar become app
    /// `PointerDown` events.
    fn handle_title_press(&mut self, event_loop: &ActiveEventLoop, id: WindowId, panel: Panel) {
        let Some((lx, ly)) = self.logical_cursor(id) else {
            return;
        };
        let (lw, scale) = match self.surfaces.get(&id) {
            Some((_, ps)) => (ps.logical.0, ps.scale),
            None => return,
        };
        let outer = self
            .surfaces
            .get(&id)
            .map(|(_, ps)| ps.pos)
            .unwrap_or((0, 0));
        let title_h = if panel == Panel::Playlist {
            20.0
        } else if panel == Panel::Visualizer {
            0.0
        } else {
            14.0
        };
        if panel == Panel::Visualizer || ly > title_h {
            self.body_press = Some(id);
            self.events.push(UiEvent::PointerDown {
                panel,
                x: lx as i32,
                y: ly as i32,
            });
            return;
        }
        // Close hotspot in the top-right corner of the drawn title bar.
        // The fullscreen visualizer has no title bar; its clicks are handled
        // by the app (click / double-click / Esc to exit).
        if panel != Panel::Visualizer && lx >= (lw.saturating_sub(16)) as f64 {
            self.close_panel(event_loop, panel);
            return;
        }
        // Capture the screen-space cursor position; all drag math is done in
        // global coordinates to avoid feedback from the moving window.
        let (lx_phys, ly_phys) = self
            .surfaces
            .get(&id)
            .map(|(_, ps)| ps.cursor)
            .unwrap_or((lx * scale as f64, ly * scale as f64));
        let start_cursor = global_cursor().unwrap_or((
            outer.0 + lx_phys.round() as i32,
            outer.1 + ly_phys.round() as i32,
        ));
        // Original Winamp behaviour: dragging a docked child window detaches
        // it; dragging the main window (or another parent) carries its
        // attached children along. The actual detach happens on the first
        // move in `apply_drag_move` so a plain title-bar click does not
        // silently undock a window.
        let members = self
            .subtree(panel)
            .into_iter()
            .filter_map(|p| {
                let pid = *self.panel_to_id.get(&p)?;
                let (_, ps) = self.surfaces.get(&pid)?;
                Some((p, ps.pos))
            })
            .collect();
        self.drag = Some(DragState {
            id,
            panel,
            start_cursor,
            start_outer: outer,
            members,
            dock_target: None,
        });
    }

    /// All panels docked under `root`, including `root` itself.
    fn subtree(&self, root: Panel) -> Vec<Panel> {
        let mut out = vec![root];
        let mut i = 0;
        while i < out.len() {
            let parent = out[i];
            for (child, p) in &self.dock_parent {
                if *p == parent && !out.contains(child) {
                    out.push(*child);
                }
            }
            i += 1;
        }
        out
    }

    /// Move the currently dragged window (and its docked children) to follow
    /// the screen-space cursor `(cx, cy)`, applying magnetic snapping against
    /// the other visible windows.
    fn apply_drag_move(&mut self, cx: i32, cy: i32) {
        let (id, panel, start_outer, start_cursor, members) = match self.drag.as_ref() {
            Some(d) => (
                d.id,
                d.panel,
                d.start_outer,
                d.start_cursor,
                d.members.clone(),
            ),
            None => return,
        };
        if panel != Panel::Main {
            self.dock_parent.remove(&panel);
        }
        let (rect_w, rect_h, scale) = match self.surfaces.get(&id) {
            Some((_, ps)) => (
                ps.logical.0 as i32 * ps.scale as i32,
                ps.logical.1 as i32 * ps.scale as i32,
                ps.scale as i32,
            ),
            None => return,
        };
        let raw_x = start_outer.0 + (cx - start_cursor.0);
        let raw_y = start_outer.1 + (cy - start_cursor.1);
        let dragged = Rect::new(raw_x, raw_y, rect_w, rect_h);

        let mut obstacles = Vec::new();
        for p in [Panel::Main, Panel::Eq, Panel::Playlist] {
            if members.iter().any(|(m, _)| *m == p) {
                continue;
            }
            let Some(pid) = self.panel_to_id.get(&p).copied() else {
                continue;
            };
            let Some((_, ps)) = self.surfaces.get(&pid) else {
                continue;
            };
            if !ps.window.is_visible().unwrap_or(true) {
                continue;
            }
            let w = ps.logical.0 as i32 * ps.scale as i32;
            let h = ps.logical.1 as i32 * ps.scale as i32;
            obstacles.push(Obstacle {
                id: panel_index(p),
                rect: Rect::new(ps.pos.0, ps.pos.1, w, h),
            });
        }

        let snapped = snap_rect(
            dragged,
            &obstacles,
            SNAP_LOGICAL_PX * scale,
            MIN_OVERLAP_LOGICAL_PX * scale,
        );
        let target_x = raw_x + snapped.offset_x;
        let target_y = raw_y + snapped.offset_y;
        let dx = target_x - start_outer.0;
        let dy = target_y - start_outer.1;

        for (p, start_pos) in &members {
            let Some(pid) = self.panel_to_id.get(p).copied() else {
                continue;
            };
            if let Some((_, ps)) = self.surfaces.get_mut(&pid) {
                let nx = start_pos.0 + dx;
                let ny = start_pos.1 + dy;
                if ps.pos != (nx, ny) {
                    ps.pos = (nx, ny);
                    ps.window.set_outer_position(PhysicalPosition::new(nx, ny));
                }
            }
        }
        if let Some(d) = self.drag.as_mut() {
            d.dock_target = snapped.dock_with.and_then(panel_from_index);
        }
    }

    /// Commit the drag on mouse release: if the window was snapped flush
    /// against another window, remember the dock relationship.
    fn finish_drag(&mut self) {
        let Some(d) = self.drag.take() else {
            return;
        };
        if let Some(target) = d.dock_target {
            if target == d.panel {
                return;
            }
            if d.panel == Panel::Main {
                self.dock_parent.insert(target, Panel::Main);
            } else {
                self.dock_parent.insert(d.panel, target);
            }
        }
    }

    fn close_panel(&mut self, event_loop: &ActiveEventLoop, panel: Panel) {
        if panel == Panel::Main {
            self.events.push(UiEvent::Quit);
            event_loop.exit();
        } else {
            if panel == Panel::Visualizer {
                // Esc / close on the scope: hide it but keep the app alive.
                self.events.push(UiEvent::Key('\u{1b}'));
            } else {
                self.events.push(UiEvent::PanelClosed(panel));
            }
            self.set_panel_visible(panel, false);
            self.panel_visible.insert(panel, false);
        }
    }
}

impl<R: PanelRenderer> ApplicationHandler for ShellApp<R> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if !self.surfaces.is_empty() {
            return;
        }
        // Stagger the three windows in logical pixels (scaled by DPI inside
        // create_panel) instead of stacking them all at origin.
        if let Some(monitor) = event_loop.primary_monitor() {
            let size = monitor.size();
            self.screen_size = (size.width, size.height);
            self.screen_scale = monitor.scale_factor().round().max(1.0) as u32;
        }
        self.create_panel(event_loop, Panel::Main, "WAMP", (275, 116), (60, 60));
        self.create_panel(
            event_loop,
            Panel::Eq,
            "WAMP Equalizer",
            (275, 116),
            (60, 190),
        );
        self.create_panel(
            event_loop,
            Panel::Playlist,
            "WAMP Playlist",
            (275, 232),
            (355, 60),
        );
        let scope_scale = self.min_scale.max(self.screen_scale.max(1));
        self.create_panel(
            event_loop,
            Panel::Visualizer,
            "WAMP Visualizer",
            (
                (self.screen_size.0 / scope_scale).max(320),
                (self.screen_size.1 / scope_scale).max(200),
            ),
            (0, 0),
        );
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(&panel) = self.id_to_panel.get(&id) else {
            return;
        };
        match event {
            WindowEvent::CloseRequested => {
                if panel == Panel::Main {
                    event_loop.exit();
                } else {
                    self.close_panel(event_loop, panel);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.last_cursor = (position.x, position.y);
                if let Some((_, ps)) = self.surfaces.get_mut(&id) {
                    ps.cursor = (position.x, position.y);
                }
                if let Some(drag) = self.drag.as_ref() {
                    if drag.id == id {
                        let (cx, cy) = global_cursor().unwrap_or_else(|| {
                            // Fallback for platforms without a global cursor
                            // API: reconstruct screen coords from the window's
                            // current position and local cursor.
                            let outer = self
                                .surfaces
                                .get(&id)
                                .map(|(_, ps)| ps.pos)
                                .unwrap_or((0, 0));
                            (
                                outer.0 + position.x.round() as i32,
                                outer.1 + position.y.round() as i32,
                            )
                        });
                        self.apply_drag_move(cx, cy);
                    }
                } else if self.body_press == Some(id) {
                    if let Some((lx, ly)) = self.logical_cursor(id) {
                        self.events.push(UiEvent::PointerMove {
                            panel,
                            x: lx as i32,
                            y: ly as i32,
                        });
                    }
                }
            }
            WindowEvent::MouseInput {
                state: winit::event::ElementState::Pressed,
                button: winit::event::MouseButton::Left,
                ..
            } => {
                self.handle_title_press(event_loop, id, panel);
                if let Some((lx, ly)) = self.logical_cursor(id) {
                    let (px, py) = (lx as i32, ly as i32);
                    let now = std::time::Instant::now();
                    let double = matches!(
                        self.last_click,
                        Some((last_id, cx, cy, t))
                            if last_id == id
                                && (cx - px).abs() <= 4
                                && (cy - py).abs() <= 4
                                && now.duration_since(t) < std::time::Duration::from_millis(400)
                    );
                    if double {
                        self.events.push(UiEvent::DoubleClick {
                            panel,
                            x: px,
                            y: py,
                        });
                        self.last_click = None;
                    } else {
                        self.last_click = Some((id, px, py, now));
                    }
                }
            }
            WindowEvent::MouseInput {
                state: winit::event::ElementState::Released,
                button: winit::event::MouseButton::Left,
                ..
            } => {
                if self.body_press == Some(id) {
                    self.body_press = None;
                    if let Some((lx, ly)) = self.logical_cursor(id) {
                        self.events.push(UiEvent::PointerUp {
                            panel,
                            x: lx as i32,
                            y: ly as i32,
                        });
                    }
                }
                self.finish_drag();
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if let winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape) =
                    event.logical_key
                {
                    self.events.push(UiEvent::Key('\u{1b}'));
                } else if let Some(text) = event.text.as_deref() {
                    if let Some(ch) = text.chars().next() {
                        self.events.push(UiEvent::Key(ch));
                    }
                }
            }
            WindowEvent::Resized(_) => {
                self.paint_panel(id);
            }
            WindowEvent::RedrawRequested => {
                self.paint_panel(id);
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        self.apply_events();
        self.sync_visibility();
        if self.drag.is_some() {
            // Freeze repaint during a title-bar drag; mouse move events wake
            // the loop, and the full repaint happens once the button is up.
            _event_loop.set_control_flow(ControlFlow::Wait);
            return;
        }
        let visible: HashMap<Panel, bool> = self
            .panel_to_id
            .iter()
            .map(|(p, id)| {
                let vis = self
                    .surfaces
                    .get(id)
                    .map(|(_, ps)| ps.window.is_visible().unwrap_or(true))
                    .unwrap_or(false);
                (*p, vis)
            })
            .collect();
        let ids: Vec<WindowId> = self
            .id_to_panel
            .iter()
            .filter(|(_, panel)| visible.get(panel).copied().unwrap_or(true))
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            self.paint_panel(id);
        }
        // ~60 Hz repaint cadence without busy-spinning the CPU.
        let next = std::time::Instant::now() + std::time::Duration::from_millis(16);
        _event_loop.set_control_flow(ControlFlow::WaitUntil(next));
    }
}

/// Copy an RGBA framebuffer into a softbuffer u32 buffer (ARGB8888, native endian).
pub fn copy_framebuffer(fb: &Framebuffer, dst: &mut [u32]) {
    let chunks = fb.pixels.chunks_exact(4).take(dst.len());
    for (out, px) in dst.iter_mut().zip(chunks) {
        let r = px[0] as u32;
        let g = px[1] as u32;
        let b = px[2] as u32;
        *out = 0xFF00_0000 | (r << 16) | (g << 8) | b;
    }
}

/// Run the winit event loop with the given renderer. Blocks until quit.
pub fn run<R: PanelRenderer + 'static>(
    renderer: R,
    min_scale: u32,
) -> Result<(), winit::error::EventLoopError> {
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = ShellApp {
        renderer,
        min_scale: min_scale.max(1),
        surfaces: HashMap::new(),
        id_to_panel: HashMap::new(),
        panel_to_id: HashMap::new(),
        events: Vec::new(),
        drag: None,
        body_press: None,
        panel_visible: HashMap::new(),
        dock_parent: HashMap::new(),
        last_cursor: (0.0, 0.0),
        last_click: None,
        screen_size: (1920, 1080),
        screen_scale: 1,
    };
    event_loop.run_app(&mut app)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_framebuffer_argb_layout() {
        let mut fb = Framebuffer::new(1, 1);
        fb.put_pixel(0, 0, wamp_skin::Rgb8::new(0x12, 0x34, 0x56));
        let mut dst = [0u32; 1];
        copy_framebuffer(&fb, &mut dst);
        assert_eq!(dst[0], 0xFF12_3456);
    }

    #[test]
    fn copy_framebuffer_handles_short_dst() {
        let fb = Framebuffer::new(4, 4);
        let mut dst = [0u32; 2];
        copy_framebuffer(&fb, &mut dst);
        assert_eq!(dst.len(), 2);
    }
}
