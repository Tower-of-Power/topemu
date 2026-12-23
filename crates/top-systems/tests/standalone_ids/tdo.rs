// SPDX-License-Identifier: MPL-2.0
use top_systems::{
    System,
    tdo::{
        ROM_LEN, Tdo, TdoCdSpeed, TdoCelSpeed, TdoClockMultiplier, TdoConfig, TdoFirmware,
        TdoProfile, prelude::*,
    },
};

use super::common::INSTANCE;

#[test]
fn tdo_board_identity() {
    let rom_a = vec![0xEA; ROM_LEN].into_boxed_slice();
    let mut rom_b = vec![0xEA; ROM_LEN];
    rom_b[0] = 0xE1;
    let boot = |config, rom1, rom2| {
        System::<Tdo>::tdo_power_on(
            config,
            TdoFirmware::synthetic(rom1, rom2).unwrap(),
            INSTANCE,
        )
        .unwrap()
    };

    let base = boot(TdoConfig::stock(TdoProfile::Fz1Usa), rom_a.clone(), None);
    let base_id = base.tdo_state_identity();
    assert_eq!(base_id.1, 17);

    let pal = boot(
        TdoConfig::stock(TdoProfile::Fz10EuropeAnvil),
        rom_a.clone(),
        None,
    );
    let overclock = boot(
        TdoConfig {
            multiplier: TdoClockMultiplier::X2,
            ..TdoConfig::stock(TdoProfile::Fz1Usa)
        },
        rom_a.clone(),
        None,
    );
    let fast_cd = boot(
        TdoConfig {
            cd_speed: TdoCdSpeed::Fast8x,
            ..TdoConfig::stock(TdoProfile::Fz1Usa)
        },
        rom_a.clone(),
        None,
    );
    let fast_cel = boot(
        TdoConfig {
            cel_speed: TdoCelSpeed::Fast,
            ..TdoConfig::stock(TdoProfile::Fz1Usa)
        },
        rom_a.clone(),
        None,
    );
    let reseeded = boot(
        TdoConfig {
            seed: 42,
            ..TdoConfig::stock(TdoProfile::Fz1Usa)
        },
        rom_a.clone(),
        None,
    );
    let alt_rom = boot(
        TdoConfig::stock(TdoProfile::Fz1Usa),
        rom_b.into_boxed_slice(),
        None,
    );
    let with_rom2 = boot(
        TdoConfig::stock(TdoProfile::Fz1Usa),
        rom_a.clone(),
        Some(vec![0xFF; ROM_LEN].into_boxed_slice()),
    );
    for other in [
        &pal, &overclock, &fast_cd, &fast_cel, &reseeded, &alt_rom, &with_rom2,
    ] {
        assert_ne!(base_id.0, other.tdo_state_identity().0);
    }

    let mut tools = base.tdo_file_tools().unwrap();
    let mut buf = vec![0u8; tools.bound];
    let len = base.tdo_save_file(&mut buf, &mut tools).unwrap();
    let mut same = boot(TdoConfig::stock(TdoProfile::Fz1Usa), rom_a, None);
    same.tdo_load_file(&buf[..len], &mut tools).unwrap();

    let mut other = pal;
    let mut other_tools = other.tdo_file_tools().unwrap();
    assert!(other.tdo_load_file(&buf[..len], &mut other_tools).is_err());
}
