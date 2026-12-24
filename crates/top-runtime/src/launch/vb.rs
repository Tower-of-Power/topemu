// SPDX-License-Identifier: MPL-2.0
//! Virtual Boy start for a desktop or headless launch. The console has no
//! firmware, so a cartridge file is all it needs.

use std::{io, num::NonZeroU64};

use top_host_api::{CoreSession as _, HostEvent, HostEventKind};
use top_session::VbSession;

use crate::content_key;

/// Name of the battery RAM file of a cartridge, in the saves folder. It
/// comes from the contents of the cartridge and not from its file name.
#[must_use]
pub fn save_filename(rom: &[u8]) -> String {
    format!("vb-{}.sav", content_key::image(rom))
}

/// Power the console on with the contents of the save file, if there is one,
/// and the player's options. The options stay live. A value that does not
/// exist leaves the default.
///
/// # Errors
/// Holds the [`LaunchError`](top_core::vb::LaunchError) that says why the
/// cartridge or the save file cannot be used.
pub fn boot(
    rom: Box<[u8]>,
    saved: Option<&[u8]>,
    options: impl IntoIterator<Item = (String, String)>,
) -> io::Result<VbSession> {
    let mut session = VbSession::boot(rom, saved, NonZeroU64::MIN)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    for (key, value) in options {
        let kind = HostEventKind::Option { key, value };
        // The session refuses what its schema does not have.
        let _ = session.push_event(HostEvent { at: None, kind });
    }
    Ok(session)
}

#[cfg(test)]
mod tests {
    use top_host_api::{DevicePath, OptionSet as _};
    use top_session::vb::{VB_3D_KEY, VB_TINT_KEY};

    use super::*;
    use crate::input::{
        Button, Control, ControlChange, Input, InputProvider, Sticks, declared_devices,
    };

    fn rom() -> Box<[u8]> {
        vec![0; 0x400].into()
    }

    #[test]
    fn a_start_takes_the_options_and_names_what_it_refuses() {
        let options = [(VB_3D_KEY, "side-by-side"), (VB_TINT_KEY, "blue")];
        let options = options.map(|(key, value)| (key.to_owned(), value.to_owned()));
        let session = boot(rom(), Some(&[7; 0x2000]), options).unwrap();
        assert_eq!(session.value(VB_3D_KEY), Some("side-by-side"));
        assert_eq!(session.value(VB_TINT_KEY), Some("red"));
        assert_eq!(session.battery_ram().unwrap(), [7; 0x2000]);

        let refused =
            |rom: Box<[u8]>, saved: Option<&[u8]>| boot(rom, saved, []).err().unwrap().to_string();
        assert!(refused(vec![0; 0x401].into(), None).contains("1025 bytes"));
        assert!(refused(rom(), Some(&[0; 12])).contains("12 bytes"));
    }

    #[test]
    fn the_save_file_is_named_by_the_contents() {
        let name = save_filename(b"");
        assert_eq!(
            name,
            "vb-e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855.sav"
        );
        assert_ne!(save_filename(&rom()), name);
    }

    /// What a player holds down.
    struct Held(Vec<Control>, [i16; 4]);

    impl InputProvider for Held {
        fn sticks(&mut self) -> Sticks {
            [self.1, [0; 4], [0; 4], [0; 4]]
        }

        fn poll(&mut self, _: u64, change: &mut dyn FnMut(ControlChange)) {
            for control in self.0.drain(..) {
                change(ControlChange {
                    control,
                    pressed: true,
                });
            }
        }
    }

    #[test]
    fn a_host_pad_drives_both_direction_pads_without_a_table_here() {
        let mut session = boot(rom(), None, []).unwrap();
        let mut press = |held| {
            let mut input = Input::new(held, Vec::new());
            input.observe_declared(&declared_devices(session.ports()));
            let cut = session.cut();
            input
                .latch(0, cut, [None; 2], |event| session.push_event(event))
                .unwrap();
            let state = session.ports().device_state(DevicePath::port(0));
            state.unwrap().actions
        };
        for (button, bit) in [
            (Button::Up, 4),
            (Button::Right, 7),
            (Button::A, 8),
            (Button::Start, 3),
        ] {
            let held = Held(vec![Control::Gamepad(0, button)], [0; 4]);
            assert_eq!(press(held), 1 << bit);
        }
        // The right stick: left x, left y, right x, right y.
        let end = i16::MAX;
        for (stick, bit) in [
            ([0, 0, 0, -end], 16),
            ([0, 0, 0, end], 17),
            ([0, 0, -end, 0], 18),
            ([0, 0, end, 0], 19),
        ] {
            assert_eq!(press(Held(Vec::new(), stick)), 1 << bit);
        }
    }
}
