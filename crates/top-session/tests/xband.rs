// SPDX-License-Identifier: MPL-2.0
use std::{env, fs, num::NonZeroU64};
use top_core::cartridge::{Format, Image};
use top_host_api::{CoreSession, OptionSet, StateContext, StateError, StateSink, StateSource};
use top_session::{MdSettings, XbandSaveImages};

#[derive(Default)]
struct Bytes(Vec<u8>);

impl StateSink for Bytes {
    fn write(&mut self, data: &[u8]) -> Result<(), StateError> {
        self.0.extend_from_slice(data);
        Ok(())
    }
}

#[test]
#[ignore = "requires the private modem image in TOP_XBAND_ROM"]
fn standalone_modem_save_loads_with_a_battery_backed_game() {
    let Some(path) = env::var_os("TOP_XBAND_ROM") else {
        eprintln!("skipped: supply the private modem image with TOP_XBAND_ROM");
        return;
    };
    let modem = fs::read(path).unwrap();
    let settings = MdSettings::default();
    let modem_save = vec![0x42; 0x1_0000];
    let standalone = settings
        .load_with_save(
            &modem,
            Format::Auto,
            Box::new([]),
            &[],
            NonZeroU64::MIN,
            Some(&modem_save),
        )
        .unwrap();
    assert_eq!(standalone.settings().value("HACK-0022"), None);

    let mut game = vec![0; 0x400];
    game[0x1b0..0x1b4].copy_from_slice(b"RA\xe0\x20");
    game[0x1b4..0x1b8].copy_from_slice(&0x20_0000_u32.to_be_bytes());
    game[0x1b8..0x1bc].copy_from_slice(&0x20_001f_u32.to_be_bytes());
    let game_save = [0x73; 32];
    let mut pair = settings
        .load_xband(
            Image::load(&modem, Format::Auto).unwrap(),
            Image::from_raw(game.into_boxed_slice()),
            Box::new([]),
            NonZeroU64::MIN,
            XbandSaveImages {
                modem: Some(standalone.persisted_save()),
                game: Some(&game_save),
            },
        )
        .unwrap();
    assert_eq!(pair.settings().value("HACK-0022"), Some("on"));
    assert_eq!(pair.persisted_save(), modem_save);
    assert_eq!(pair.persisted_xband_game_save(), Some(game_save.as_slice()));
    for form in [StateContext::SameInstance, StateContext::File] {
        let mut state = Bytes::default();
        pair.save_state(form, &mut state).unwrap();
        pair.import_xband_game_save(&[0x31; 32]).unwrap();
        assert_eq!(pair.xband_game_save(), Some([0x31; 32].as_slice()));
        pair.load_state(form, StateSource::Bytes(&state.0)).unwrap();
        assert_eq!(pair.xband_game_save(), Some(game_save.as_slice()));
        assert_eq!(pair.persisted_save(), modem_save);
    }
}
