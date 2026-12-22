// SPDX-License-Identifier: MPL-2.0
//! Feed the sensors of a running Game Boy Advance cartridge from the host.
//!
//! A running game holds a sensor host when its board has sensors. Rumble needs nothing here: the session reports a motor
//! level and `Desktop::sync_rumble` drives the pad.

use top_platform_sdl::{AccessibilityAdapter, SdlPlatform, Window};
use top_runtime::input::InputProvider;

use super::Desktop;

impl<I: InputProvider + Clone + 'static> Desktop<I> {
    /// Publish one sample while a sensor cartridge runs with input focus.
    pub(super) fn sync_gba_sensors(
        &mut self,
        platform: &mut SdlPlatform<impl AccessibilityAdapter>,
        window: &Window,
    ) {
        let active = window.has_input_focus()
            && !self.ui_owns_input()
            && self.game.as_ref().is_some_and(|game| !game.paused());
        let host = self.game.as_ref().and_then(|game| game.gba_sensors);
        let sample = host.filter(|_| active).map(|host| {
            let slot = self.port_zero_pad_slot();
            host.sample(platform.host_motion(window, slot))
        });
        self.input.set_gba_sensors(sample);
    }
}
