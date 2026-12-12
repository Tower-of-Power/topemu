// SPDX-License-Identifier: MPL-2.0
use top_ui::accesskit::{ActionRequest, Rect, TreeUpdate};

/// The shell uses the adapter's activation level before running its UI pass.
pub trait AccessibilityAdapter {
    fn is_active(&self) -> bool;
    fn update(&mut self, update: TreeUpdate);
    fn drain_actions(&mut self, action: &mut dyn FnMut(ActionRequest));
    fn window_state(&mut self, _bounds: Rect, _focused: bool) {}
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

    use super::{AccessibilityAdapter, ActionRequest, Rect, TreeUpdate};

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
        fn window_state(&mut self, bounds: Rect, focused: bool) {
            self.adapter.set_root_window_bounds(bounds, bounds);
            self.adapter.update_window_focus_state(focused);
        }
    }
}

#[cfg(target_os = "linux")]
pub use linux::AtSpi;
