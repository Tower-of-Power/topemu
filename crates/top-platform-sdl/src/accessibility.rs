// SPDX-License-Identifier: MPL-2.0
use top_ui::accesskit::{ActionRequest, Rect, TreeUpdate};

/// The shell uses the adapter's activation level before running its UI pass.
pub trait AccessibilityAdapter {
    fn is_active(&self) -> bool;
    fn update(&mut self, update: TreeUpdate);
    fn drain_actions(&mut self, action: &mut dyn FnMut(ActionRequest));
    /// The window's place on the screen and whether it has the keyboard.
    fn window_state(&mut self, _bounds: WindowBounds, _focused: bool) {}
}

/// Where the window is on the screen, in physical pixels: the unit of the
/// accessibility tree the UI draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowBounds {
    /// The window with its title bar and borders.
    pub outer: Rect,
    /// The drawable area.
    pub inner: Rect,
}

impl WindowBounds {
    /// SDL gives the position and the borders in window coordinates and the
    /// drawable size in pixels. `density` is the number of pixels per window
    /// coordinate, and `borders` the top, left, bottom and right border.
    #[must_use]
    pub fn new(
        position: (i32, i32),
        pixels: (u32, u32),
        borders: (u16, u16, u16, u16),
        density: f32,
    ) -> Self {
        let density = if density.is_finite() && density > 0. {
            f64::from(density)
        } else {
            1.
        };
        let x0 = f64::from(position.0) * density;
        let y0 = f64::from(position.1) * density;
        let inner = Rect {
            x0,
            y0,
            x1: x0 + f64::from(pixels.0),
            y1: y0 + f64::from(pixels.1),
        };
        let (top, left, bottom, right) = borders;
        let outer = Rect {
            x0: inner.x0 - f64::from(left) * density,
            y0: inner.y0 - f64::from(top) * density,
            x1: inner.x1 + f64::from(right) * density,
            y1: inner.y1 + f64::from(bottom) * density,
        };
        Self { outer, inner }
    }
}

#[derive(Default)]
pub struct NoAccessibility;

impl AccessibilityAdapter for NoAccessibility {
    fn is_active(&self) -> bool {
        false
    }
    fn update(&mut self, _: TreeUpdate) {}
    fn drain_actions(&mut self, _: &mut dyn FnMut(ActionRequest)) {}
}

/// The AccessKit AT-SPI adapter. Its callbacks run off the SDL main thread.
#[cfg(target_os = "linux")]
mod linux {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    };
    use top_ui::accesskit::{ActionHandler, ActivationHandler, DeactivationHandler};

    use super::{AccessibilityAdapter, ActionRequest, TreeUpdate, WindowBounds};

    pub struct AtSpi {
        adapter: accesskit_unix::Adapter,
        active: Arc<AtomicBool>,
        actions: mpsc::Receiver<ActionRequest>,
    }

    struct Activation(Arc<AtomicBool>);
    impl ActivationHandler for Activation {
        fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
            self.0.store(true, Ordering::Release);
            // The main-thread UI pass provides the full tree.
            None
        }
    }
    impl DeactivationHandler for Activation {
        fn deactivate_accessibility(&mut self) {
            self.0.store(false, Ordering::Release);
        }
    }
    struct Actions(mpsc::Sender<ActionRequest>);
    impl ActionHandler for Actions {
        fn do_action(&mut self, request: ActionRequest) {
            let _ = self.0.send(request);
        }
    }

    impl Default for AtSpi {
        fn default() -> Self {
            let active = Arc::new(AtomicBool::new(false));
            let (send, actions) = mpsc::channel();
            let adapter = accesskit_unix::Adapter::new(
                Activation(active.clone()),
                Actions(send),
                Activation(active.clone()),
            );
            Self {
                adapter,
                active,
                actions,
            }
        }
    }

    impl AccessibilityAdapter for AtSpi {
        fn is_active(&self) -> bool {
            self.active.load(Ordering::Acquire)
        }
        fn update(&mut self, update: TreeUpdate) {
            self.adapter.update_if_active(|| update);
        }
        fn drain_actions(&mut self, action: &mut dyn FnMut(ActionRequest)) {
            self.actions.try_iter().for_each(action);
        }
        fn window_state(&mut self, bounds: WindowBounds, focused: bool) {
            self.adapter
                .set_root_window_bounds(bounds.outer, bounds.inner);
            self.adapter.update_window_focus_state(focused);
        }
    }
}

#[cfg(target_os = "linux")]
pub use linux::AtSpi;

#[cfg(test)]
mod tests {
    use super::*;

    const fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Rect {
        Rect { x0, y0, x1, y1 }
    }

    #[test]
    fn window_bounds_are_physical_pixels_at_any_density() {
        let borders = (30, 2, 4, 6);
        assert_eq!(
            WindowBounds::new((100, -50), (1600, 900), borders, 1.),
            WindowBounds {
                outer: rect(98., -80., 1706., 854.),
                inner: rect(100., -50., 1700., 850.),
            }
        );
        // The same window on a display with two pixels per coordinate.
        assert_eq!(
            WindowBounds::new((100, -50), (3200, 1800), borders, 2.),
            WindowBounds {
                outer: rect(196., -160., 3412., 1708.),
                inner: rect(200., -100., 3400., 1700.),
            }
        );
    }

    #[test]
    fn an_unknown_density_or_border_leaves_the_window_rectangle() {
        for density in [0., f32::NAN] {
            let bounds = WindowBounds::new((10, 20), (640, 480), (0, 0, 0, 0), density);
            assert_eq!(bounds.inner, rect(10., 20., 650., 500.));
            assert_eq!(bounds.outer, bounds.inner);
        }
    }
}
