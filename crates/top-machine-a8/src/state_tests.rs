// SPDX-License-Identifier: MPL-2.0

extern crate alloc;

use alloc::vec;
use core::num::NonZeroU64;

use top_state::{Slot, Synced, load, save};

use super::*;

#[test]
fn hostile_keyboard_checkpoint_is_refused_before_installing_scalars() {
    let machine = Machine::new(
        Config::default(),
        RomImages {
            os: Some(vec![0; 0x4000].into()),
            ..RomImages::default()
        },
    )
    .unwrap();
    let identity = machine.identity();
    let mut synced = Synced::new(machine, NonZeroU64::MIN, &identity).unwrap();
    synced.set_cut(Time::md(0));
    let mut slot = Slot::new(&synced, synced.sys.scalars());

    for bytes in [
        [0, 0, 0, 0, 0, 0, 0, 1, 0, 0], // L held on a detached panel.
        [0, 0, 0, 0, 0, 0, 0, 8, 0, 1], // Unfitted switch at scan code 3.
        [0, 0, 0, 0, 0, 0, 0, 0, 2, 1], // Unwired KR2 row.
        [0, 0, 0, 0, 0, 0, 0, 0, 0, 1], // Presence differs from live TRIG2.
    ] {
        let KeyboardConnector::Detachable(mut panel) = KeyboardConnector::new(false);
        panel.get(&mut bytes.as_slice()).unwrap();
        synced.sys.keyboard = KeyboardConnector::Detachable(panel);
        save(&mut synced, &mut slot).unwrap();
        synced.sys.keyboard = KeyboardConnector::default();
        assert_eq!(load(&mut synced, &mut slot), Err(StateError::InvalidScalar));
        assert_eq!(synced.sys.keyboard, KeyboardConnector::default());
        assert_eq!(synced.cut(), Time::md(0));
    }
}
