// SPDX-License-Identifier: MPL-2.0
use top_runtime::input::GunInput;

// Justifier games can acquire the two guns on alternate fields. Keep a
// host press through three field samples so a short tap spans acquisition
// and the following button poll. This is host input policy, not core timing.
const PRESS_FIELDS: u8 = 3;

/// Shared by the UI publisher and field sampler. A release must not erase a
/// press before the core thread samples it, even with multiple UI pumps.
#[derive(Default)]
pub(super) struct GunState {
    latest: Option<GunInput>,
    pending: Option<GunInput>,
    pulse: Option<GunInput>,
    remaining: u8,
    release: bool,
    /// The pointer is a contact on a touch panel. Its press lasts as long as a
    /// shot, but the position follows the stroke.
    contact: bool,
    /// Where the contact last was.
    touch: GunInput,
}

impl GunState {
    pub(super) fn set_contact(&mut self, contact: bool) {
        if self.contact != contact {
            self.publish(None);
            self.contact = contact;
        }
    }

    pub(super) fn publish(&mut self, input: Option<GunInput>) {
        let Some(input) = input else {
            // Focus/menu/device changes cancel a pending shot and release
            // anything already delivered to the core on its next field.
            self.release |= self.latest.is_some();
            self.latest = None;
            self.pending = None;
            self.pulse = None;
            self.remaining = 0;
            return;
        };
        let previous = self.latest.map_or(0, |sample| sample.buttons);
        if input.buttons & !previous != 0 {
            if let Some(pending) = &mut self.pending {
                pending.buttons |= input.buttons;
            } else {
                self.pending = Some(input);
            }
        }
        if input.buttons != 0 && !input.offscreen {
            self.touch = input;
        }
        self.latest = Some(input);
        self.release = false;
    }

    pub(super) fn clear_pulses(&mut self) {
        // The latest UI sample may itself be a synthesized same-pump tap,
        // with no release pump yet. Require fresh input after the new cut.
        if let Some(latest) = &mut self.latest {
            latest.buttons = 0;
        }
        self.pending = None;
        self.pulse = None;
        self.remaining = 0;
    }

    pub(super) fn sample(&mut self) -> Option<GunInput> {
        if self.release {
            self.release = false;
            return Some(GunInput::default());
        }
        if let Some(mut press) = self.pending.take() {
            if self.remaining != 0
                && let Some(previous) = self.pulse
            {
                press.buttons |= previous.buttons;
            }
            self.pulse = Some(press);
            self.remaining = PRESS_FIELDS;
        }
        let mut sample = self.latest?;
        if self.remaining != 0 {
            self.remaining -= 1;
            if let Some(press) = self.pulse {
                let place = if self.contact { self.touch } else { press };
                sample.x = place.x;
                sample.y = place.y;
                sample.offscreen = place.offscreen;
                sample.buttons |= press.buttons;
            }
        }
        Some(sample)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shot(buttons: u8) -> GunInput {
        GunInput {
            x: 128,
            y: 112,
            offscreen: false,
            buttons,
        }
    }

    #[test]
    fn two_taps_merge_until_a_released_field_separates_them() {
        let mut gun = GunState::default();
        let tap = |gun: &mut GunState| {
            gun.publish(Some(shot(1)));
            gun.publish(Some(shot(0)));
        };
        tap(&mut gun);
        assert_eq!(gun.sample(), Some(shot(1)));
        tap(&mut gun);
        for _ in 0..PRESS_FIELDS {
            assert_eq!(gun.sample(), Some(shot(1)));
        }
        assert_eq!(gun.sample(), Some(shot(0))); // only one rising edge so far
        tap(&mut gun);
        assert_eq!(gun.sample(), Some(shot(1))); // second shot after release
    }

    #[test]
    fn timeline_changes_drop_queued_and_partly_consumed_pulses() {
        use super::super::SdlInput;
        use top_runtime::input::InputProvider;
        for consumed in [false, true] {
            for released in [false, true] {
                let mut reader = SdlInput::default();
                reader.set_gun(Some(shot(1)));
                if released {
                    reader.set_gun(Some(shot(0)));
                }
                if consumed {
                    reader.gun();
                }
                reader.clear_gun_pulses();
                for _ in 0..5 {
                    assert_eq!(reader.gun(), Some(shot(0)));
                }
                reader.set_gun(Some(shot(1))); // fresh input after the restored cut
                assert_eq!(reader.gun(), Some(shot(1)));
            }
        }
    }

    #[test]
    fn tap_survives_ui_overwrites_for_three_emulated_fields() {
        let mut gun = GunState::default();
        gun.publish(Some(shot(1)));
        // Release and moving outside the image arrive before the first field.
        for _ in 0..10 {
            gun.publish(Some(GunInput::default()));
        }
        for _ in 0..PRESS_FIELDS {
            assert_eq!(gun.sample(), Some(shot(1)));
        }
        assert_eq!(gun.sample(), Some(GunInput::default()));
        gun.publish(Some(shot(1)));
        assert_eq!(gun.sample(), Some(shot(1)));
    }

    #[test]
    fn cloned_publisher_and_field_reader_share_taps_and_overlapping_presses() {
        use super::super::SdlInput;
        use top_runtime::input::InputProvider;

        let mut reader = SdlInput::default();
        let publisher = reader.clone();
        publisher.set_gun(Some(shot(1)));
        publisher.set_gun(Some(shot(0)));
        assert_eq!(reader.gun(), Some(shot(1)));
        // A second button must not truncate the minimum trigger duration.
        publisher.set_gun(Some(shot(2)));
        for _ in 0..PRESS_FIELDS {
            assert_eq!(reader.gun(), Some(shot(3)));
        }
        assert_eq!(reader.gun(), Some(shot(2)));
        publisher.set_gun(None);
        assert_eq!(reader.gun(), Some(GunInput::default()));
        assert_eq!(reader.gun(), None);
    }

    #[test]
    fn held_buttons_and_aim_resume_after_the_minimum() {
        for button in [1, 2, 4, 8] {
            let mut gun = GunState::default();
            gun.publish(Some(shot(button)));
            for _ in 0..PRESS_FIELDS {
                assert_eq!(gun.sample(), Some(shot(button)));
            }
            let moved = GunInput {
                x: 180,
                ..shot(button)
            };
            gun.publish(Some(moved));
            assert_eq!(gun.sample(), Some(moved));
            gun.publish(Some(shot(0)));
            assert_eq!(gun.sample(), Some(shot(0)));
        }
    }

    fn contact() -> GunState {
        let mut gun = GunState::default();
        gun.set_contact(true);
        gun
    }

    fn touch(x: u16) -> GunInput {
        GunInput { x, ..shot(1) }
    }

    /// The hover after the tap does not draw a stroke.
    #[test]
    fn a_short_contact_lasts_where_it_was() {
        let mut gun = contact();
        gun.publish(Some(touch(40)));
        gun.publish(Some(GunInput::default()));
        for _ in 0..PRESS_FIELDS {
            assert_eq!(gun.sample(), Some(touch(40)));
        }
        assert_eq!(gun.sample(), Some(GunInput::default()));
    }

    #[test]
    fn a_stroke_moves_while_the_contact_is_held() {
        let mut gun = contact();
        for x in 40..50 {
            gun.publish(Some(touch(x)));
            assert_eq!(gun.sample(), Some(touch(x)));
        }
        gun.publish(Some(GunInput::default()));
        assert_eq!(gun.sample(), Some(GunInput::default()));
        // Leaving the panel at once still shows the contact at the edge.
        gun.publish(Some(touch(198)));
        assert_eq!(gun.sample(), Some(touch(198)));
        gun.publish(Some(touch(199)));
        gun.publish(Some(GunInput::default()));
        assert_eq!(gun.sample(), Some(touch(199)));
        assert_eq!(gun.sample(), Some(touch(199)));
        assert_eq!(gun.sample(), Some(GunInput::default()));
    }

    #[test]
    fn a_gun_keeps_the_aim_of_its_shot() {
        let mut gun = contact();
        gun.publish(Some(touch(40)));
        gun.set_contact(false);
        assert_eq!(gun.sample(), Some(GunInput::default()));
        gun.publish(Some(touch(41)));
        assert_eq!(gun.sample(), Some(touch(41)));
        gun.publish(Some(touch(42)));
        assert_eq!(gun.sample(), Some(touch(41)));
    }

    #[test]
    fn blocked_input_cancels_pending_and_active_presses_and_releases_core() {
        for consumed in [false, true] {
            let mut gun = GunState::default();
            gun.publish(Some(shot(1)));
            if consumed {
                gun.sample();
            }
            gun.publish(None);
            assert_eq!(gun.sample(), Some(GunInput::default()));
            assert_eq!(gun.sample(), None);
            gun.publish(Some(shot(0)));
            assert_eq!(gun.sample(), Some(shot(0)));
        }
    }
}
