// SPDX-License-Identifier: MPL-2.0
//! Virtual Boy start for a desktop or headless launch. The console has no
//! firmware, so a cartridge file is all it needs.
//!
//! The start locks the file of the battery RAM, and the driver writes to it what
//! the game changes (ADR-0070). A new save has no file until then.

use std::{io, num::NonZeroU64};

use sha2::{Digest as _, Sha256};
use top_content::vb::DEFAULT_RAM_BYTES;
use top_host_api::{CoreSession as _, HostEvent, HostEventKind};
use top_session::{VbSession, vb::PAK_SAVE};

use crate::{
    content_key,
    family::VB_SAVES,
    save_media::{Attached, FileSize, SaveFolder, SaveStore},
    save_names::{Holder, save_files},
};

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

/// A console and the file of its battery RAM, until the driver takes it.
pub struct Console {
    pub session: VbSession,
    pub(crate) files: Option<SaveStore>,
}

/// Power the console on with its save file in the folder `saves`. Without a
/// folder the battery RAM is new and goes to no file.
///
/// # Errors
/// Those of [`boot`], and a save file that cannot be read or has another size.
pub fn open(
    rom: Box<[u8]>,
    saves: Option<SaveFolder>,
    options: impl IntoIterator<Item = (String, String)>,
) -> io::Result<Console> {
    let mut files = saves.map(SaveStore::open).transpose()?;
    let found = match &mut files {
        Some(store) => {
            let holder = Holder::Content(Sha256::digest(&rom).into());
            let names = save_files("vb", VB_SAVES, PAK_SAVE.decl.into(), holder)
                .map_err(|error| io::Error::other(format!("Save file name: {error:?}")))?;
            let size = FileSize::Exactly(DEFAULT_RAM_BYTES as u64);
            store.attach(PAK_SAVE, &names, size)?
        }
        None => Attached::default(),
    };
    let mut session = boot(rom, found.memory.as_deref(), options)?;
    if let Some(why) = found.detached {
        session.saves().detach(PAK_SAVE, why);
    }
    Ok(Console { session, files })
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

    #[test]
    fn what_a_game_saves_is_in_the_next_start() {
        use std::{fs, time::Duration};

        use top_session::save_set::DetachReason;

        use crate::save_media::SaveMedia;

        let dir = tempfile::tempdir().unwrap();
        let start = || open(rom(), Some(dir.path().to_owned().into()), []);
        // The name from before the declaration, so old files are found.
        let path = dir.path().join(save_filename(&rom()));
        let mut console = start().unwrap();
        let mut media = SaveMedia::take(&mut console).unwrap().unwrap();
        media.commit(Duration::ZERO, &mut console).unwrap();
        assert!(!path.exists(), "a new save makes no file");
        console.session.saves().confirm(PAK_SAVE, &[0x33; 0x2000]);
        media.commit(Duration::ZERO, &mut console).unwrap();

        // A second console with the same cartridge goes on without the file.
        let mut second = start().unwrap();
        let why = second.session.saves().detached(PAK_SAVE);
        assert_eq!(why, Some(DetachReason::Locked));
        drop(second);
        media.close(&mut console).unwrap();
        drop(console);
        assert_eq!(fs::read(&path).unwrap(), [0x33; 0x2000]);

        let mut next = start().unwrap();
        assert_eq!(next.session.battery_ram().unwrap(), [0x33; 0x2000]);
        assert_eq!(next.session.saves().detached(PAK_SAVE), None);
        drop(next);

        fs::write(&path, [1; 12]).unwrap();
        let error = start().err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        let folder = SaveFolder {
            path: dir.path().to_owned(),
            leave_unfit: true,
        };
        let mut without = open(rom(), Some(folder), []).unwrap();
        assert_eq!(without.session.battery_ram().unwrap(), [0; 0x2000]);
        let why = without.session.saves().detached(PAK_SAVE);
        assert_eq!(why, Some(DetachReason::Unfit));
        assert_eq!(fs::read(&path).unwrap(), [1; 12]);
        assert!(open(rom(), None, []).unwrap().files.is_none());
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
