// SPDX-License-Identifier: MPL-2.0
//! Intellivision launch identities with synthetic zero-filled firmware.

use top_state::Stateful;
use top_systems::intv::{BoardProfile, ECS_ROM_WORDS, Firmware, MACHINE_TAG, Machine, Units};

#[test]
fn intv_optional_units_preserve_existing_launch_identities() {
    assert_eq!(MACHINE_TAG, *b"INTV");
    assert_eq!((Machine::CHUNK, Machine::VERSION), (*b"IVBD", 1));
    assert_eq!(
        Machine::resource_table().fingerprint(),
        0xca9d_4de8_82d8_8427
    );
    let ids = [(false, false), (true, false), (false, true), (true, true)].map(|(voice, ecs)| {
        let profile = BoardProfile {
            voice,
            ecs,
            ..BoardProfile::default()
        };
        let firmware = Firmware {
            executive: vec![0; 4096].into(),
            grom: vec![0; 2048].into(),
            extension: None,
            ecs_rom: ecs.then(|| vec![0; ECS_ROM_WORDS].into()),
        };
        let units = Units {
            cartridge: None,
            speech_rom: voice.then(|| vec![0; 2048].into()),
        };
        let machine = Machine::power_on_with_units(profile, firmware, units).unwrap();
        let id = machine.identity();
        (id.behaviour_epoch, u128::from_be_bytes(id.fingerprint))
    });
    assert_eq!(
        ids,
        [
            (1, 0x9519_035c_96cf_5a39_2e7e_6ee7_29a8_7c6e),
            (2, 0x4257_b7e0_45da_4d08_77ae_23e8_d464_68b7),
            (3, 0xe134_9148_b782_4c7e_2914_58d6_ba59_d9ca),
            (3, 0xb3e2_0087_07fd_00ae_a914_4e67_debd_5139),
        ]
    );
}
