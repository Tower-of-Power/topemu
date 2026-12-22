// SPDX-License-Identifier: MPL-2.0
//! `KoalaPad` surface and buttons (controller peripherals §5).

use top_state::pod_struct;

use super::nominal_pot;
use crate::controller::PotDrive;

/// Surface coordinates, latched POT outputs and held tablet buttons.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct KoalaPadState {
    last_q16: Option<[u32; 2]>,
    drives: [u32; 2],
    buttons: [bool; 2],
}

pod_struct!(KoalaPadState {
    1 => last_q16: Option<[u32; 2]>,
    2 => drives: [u32; 2],
    3 => buttons: [bool; 2],
});

/// `KoalaPad` connected to one controller jack.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct KoalaPad(KoalaPadState);

fn calibrate(axis: u32) -> u32 {
    (228 * axis.min(65536) + 32768) >> 16
}

const fn drive_count(count: u32) -> PotDrive {
    nominal_pot(if count == 0 { 1 } else { count })
}

impl KoalaPad {
    /// Publish a surface contact with signed normalized Q16 axes, X right and Y down.
    /// On lift, retain the previous coordinates for the next contact.
    pub fn set_contact(&mut self, point: Option<[i32; 2]>) {
        let Some(point) = point else {
            self.0.drives = [0; 2];
            return;
        };
        let point = point.map(|axis| u32::try_from(axis.clamp(0, 65536)).unwrap_or_default());
        for (index, axis) in point.into_iter().enumerate() {
            let count = calibrate(axis);
            if self
                .0
                .last_q16
                .is_none_or(|last| count != calibrate(last[index]))
            {
                self.0.drives[index] = count;
            }
        }
        self.0.last_q16 = Some(point);
    }

    pub fn set_buttons(&mut self, left: bool, right: bool) {
        self.0.buttons = [left, right];
    }

    #[must_use]
    pub const fn direction_levels(self) -> u8 {
        15 ^ ((self.0.buttons[0] as u8) << 2) ^ ((self.0.buttons[1] as u8) << 3)
    }

    #[must_use]
    pub const fn pot_drives(self) -> [PotDrive; 2] {
        [drive_count(self.0.drives[0]), drive_count(self.0.drives[1])]
    }

    #[must_use]
    pub const fn state(self) -> KoalaPadState {
        self.0
    }

    #[must_use]
    pub const fn from_state(state: KoalaPadState) -> Self {
        Self(state)
    }
}
