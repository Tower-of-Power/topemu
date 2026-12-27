// SPDX-License-Identifier: MPL-2.0
//! Intellivision launch identities with synthetic zero-filled firmware.

use top_core::Composition as _;
use top_state::Stateful;
use top_systems::intv::{
    BoardProfile, ECS_ROM_WORDS, Firmware, Intellivision, MACHINE_TAG, Machine, Units,
    VideoStandard,
};
use top_time::DomainId;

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
            (4, 0xaea7_b223_6f6b_1366_a9f0_473c_44fc_486e),
            (4, 0x26bc_97ff_ef60_7a6d_3565_ca1c_3bfe_dc6f),
        ]
    );
}

#[test]
fn intv_pal_launch_identities_are_distinct_from_ntsc() {
    let ntsc_fingerprints = [
        0x9519_035c_96cf_5a39_2e7e_6ee7_29a8_7c6e_u128,
        0x4257_b7e0_45da_4d08_77ae_23e8_d464_68b7,
        0xaea7_b223_6f6b_1366_a9f0_473c_44fc_486e,
        0x26bc_97ff_ef60_7a6d_3565_ca1c_3bfe_dc6f,
    ];
    let build = |video, voice, ecs| {
        let profile = BoardProfile {
            video,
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
        Machine::power_on_with_units(profile, firmware, units).unwrap()
    };

    let mut pal_ids = Vec::new();
    for ((voice, ecs), expected_epoch) in [
        ((false, false), 1),
        ((true, false), 2),
        ((false, true), 4),
        ((true, true), 4),
    ] {
        let ntsc = build(VideoStandard::Ntsc, voice, ecs);
        let pal = build(VideoStandard::Pal, voice, ecs);
        assert_eq!(Intellivision::reference_domain(&ntsc), DomainId::Md);
        assert_eq!(Intellivision::reference_domain(&pal), DomainId::Lynx);
        let id = pal.identity();
        assert_eq!(id.behaviour_epoch, expected_epoch);
        let fp = u128::from_be_bytes(id.fingerprint);
        assert!(!ntsc_fingerprints.contains(&fp));
        assert!(!pal_ids.contains(&fp));
        assert_eq!(
            u128::from_be_bytes(build(VideoStandard::Pal, voice, ecs).identity().fingerprint),
            fp
        );
        pal_ids.push(fp);
    }
}
