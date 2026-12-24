//! Per-viewport native window and raw-input hooks.
//!
//! eframe exposes the root window's handles through [`crate::CreationContext`] only, and runs
//! [`crate::App::raw_input_hook`] for the root and deferred viewports but not for immediate ones.
//! Integrations that need every viewport's native window (for example to match Wayland surfaces
//! named by a protocol the windowing layer doesn't implement) or that must add input to every
//! viewport before egui processes it can set [`crate::NativeOptions::viewport_hooks`].

use std::sync::Arc;

use parking_lot::RwLock;

/// Callbacks eframe makes for every viewport. All methods have empty defaults.
///
/// They run on the event loop thread, inside eframe's frame handling: keep them short and don't
/// call back into eframe or block.
pub trait ViewportHooks: Send + Sync {
    /// eframe created the native window of `viewport` (root, deferred or immediate).
    fn window_created(&self, _viewport: egui::ViewportId, _window: &winit::window::Window) {}

    /// eframe dropped `viewport`; its window is about to be (or has been) destroyed.
    fn window_destroyed(&self, _viewport: egui::ViewportId) {}

    /// The raw input of one viewport (`raw_input.viewport_id`), before egui processes it. Runs for
    /// root, deferred and immediate viewports, before [`crate::App::raw_input_hook`].
    fn raw_input(&self, _ctx: &egui::Context, _raw_input: &mut egui::RawInput) {}

    /// OpenGL (glow): whether the next buffer swap of `viewport` waits for the screen's refresh,
    /// asked before each of its swaps. `info` is the window's state now; `vsync` is the interval
    /// eframe gave every window ([`crate::NativeOptions::vsync`], never on Wayland, where winit
    /// paces the frames). eframe sets the window's swap interval when the answer changes.
    ///
    /// Every viewport of an app draws in one pass of the event loop (immediate ones in their
    /// parent's), so with vsync on each window's swap can wait a refresh of its own, and a swap
    /// to a window the compositor isn't showing can wait much longer; an app can let one window
    /// wait and the others swap at once.
    fn swap_waits_for_vsync(
        &self,
        _viewport: egui::ViewportId,
        _info: &egui::ViewportInfo,
        vsync: bool,
    ) -> bool {
        vsync
    }

    /// wgpu: the color `viewport`'s window shows where its last frame doesn't reach, asked before
    /// each of its paints. A window that grows is shown at its new size before the first frame of
    /// that size: with Direct3D 12 and a swap chain that isn't stretched, the new part is black
    /// for that moment unless a color is given here. Give the color the window is filled with.
    ///
    /// Used on Windows with Direct3D 12 only (`egui-wgpu`'s `dx12-surface-background` feature).
    fn window_background(&self, _viewport: egui::ViewportId) -> Option<egui::Color32> {
        None
    }

    /// OpenGL (glow): `viewport` wasn't painted this time. eframe couldn't make its OpenGL
    /// context current on the window, the window has no OpenGL surface (one couldn't be made for
    /// it), or the frame couldn't be shown (its buffer swap failed). eframe logs it, keeps the
    /// context, and paints the viewport again shortly (an immediate one through its parent).
    ///
    /// `error` says which, with the driver's error; `in_a_row` is how many of this viewport's
    /// paints in a row failed, this one included, and `failing_for` the time since the first of
    /// them. Some drivers fail now and then and the next paint works: Intel's on Windows fail
    /// `wglMakeCurrent` while a window is destroyed or hidden, on a desktop switch, or under
    /// memory pressure. A viewport that keeps failing may have lost its graphics device (a driver
    /// reset or update), which OpenGL doesn't come back from by itself: the app can start again,
    /// or draw another way.
    fn gl_paint_failed(
        &self,
        _viewport: egui::ViewportId,
        _error: &str,
        _in_a_row: u32,
        _failing_for: core::time::Duration,
    ) {
    }
}

static HOOKS: RwLock<Option<Arc<dyn ViewportHooks>>> = RwLock::new(None);

pub(crate) fn install(hooks: Option<Arc<dyn ViewportHooks>>) {
    *HOOKS.write() = hooks;
}

pub(crate) fn with(f: impl FnOnce(&dyn ViewportHooks)) {
    let hooks = HOOKS.read().clone();
    if let Some(hooks) = hooks {
        f(&*hooks);
    }
}

/// The installed hooks' answer, or `default` without hooks.
pub(crate) fn ask<R>(default: R, f: impl FnOnce(&dyn ViewportHooks) -> R) -> R {
    let hooks = HOOKS.read().clone();
    match hooks {
        Some(hooks) => f(&*hooks),
        None => default,
    }
}

#[cfg(test)]
mod tests {
    use core::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    struct CountRawInput(AtomicUsize);

    impl ViewportHooks for CountRawInput {
        fn raw_input(&self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
            self.0.fetch_add(1, Ordering::Relaxed);
            raw_input.focused = false;
        }
    }

    #[test]
    fn installed_hooks_run_until_replaced() {
        let hooks = Arc::new(CountRawInput(AtomicUsize::new(0)));
        let options = crate::NativeOptions {
            viewport_hooks: Some(Arc::clone(&hooks) as Arc<dyn ViewportHooks>),
            ..Default::default()
        };
        install(options.clone().viewport_hooks);

        let ctx = egui::Context::default();
        let mut raw_input = egui::RawInput::default();
        with(|h| h.raw_input(&ctx, &mut raw_input));
        assert_eq!(hooks.0.load(Ordering::Relaxed), 1);
        assert!(!raw_input.focused, "the hook can change the input");

        install(None);
        with(|h| h.raw_input(&ctx, &mut raw_input));
        assert_eq!(hooks.0.load(Ordering::Relaxed), 1);
    }
}
