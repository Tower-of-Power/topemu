// SPDX-License-Identifier: MPL-2.0
use top_state::{
    Stateful,
    file::{Directory, locked_layout},
};
use top_systems::{
    Play, RunOutcome, Time,
    cdi::{
        BEHAVIOUR_EPOCH, Cdi, CdiExt, Config, DiscSet, Launch, MACHINE_TAG, Machine, resource_table,
    },
};
use top_time::{CdiStandard, civil::CivilTime};

use super::common::INSTANCE;

fn launch(standard: CdiStandard, fitted: bool) -> Launch<'static> {
    let mut rom = vec![0; 512 * 1024];
    // Reset vectors, then STOP with interrupts masked.
    rom[..12].copy_from_slice(&[0, 0, 0x80, 0, 0, 0x40, 0, 8, 0x4e, 0x72, 0x27, 0]);
    Launch {
        config: Config { standard },
        system_rom: Some(rom.into()),
        cartridge_rom: fitted.then(|| vec![0; 128 * 1024].into()),
        battery: None,
        now: CivilTime::Y2000,
        away: None,
        discs: DiscSet::default(),
        pointers: [false; 2],
    }
}

#[test]
fn cdi_tables_identities_and_files() {
    assert_eq!(MACHINE_TAG, *b"CDI1");
    assert_eq!((Machine::CHUNK, Machine::VERSION), (*b"CIBD", 4));
    assert_eq!(BEHAVIOUR_EPOCH, 11);
    assert_eq!(resource_table().fingerprint(), 0xa8a7_c249_15b7_e671);
    assert_eq!(locked_layout(*b"CIBD", 3), Some(0xef70_5782_0ddd_8880));
    assert_eq!(locked_layout(*b"CIBD", 4), Some(0x1f16_af4e_bb8c_3f4d));
    assert_eq!(locked_layout(*b"CIDV", 2), Some(0x2c9b_4823_f9a0_3df7));
    assert_eq!(locked_layout(*b"CIDV", 3), Some(0x3dc6_c1c1_a472_2506));
    let ids = [CdiStandard::Hz50, CdiStandard::Hz60].map(|standard| {
        [false, true].map(|fitted| {
            let boot = || {
                let machine = Machine::new(launch(standard, fitted)).unwrap();
                Cdi::power_on(machine, INSTANCE).unwrap()
            };
            let mut player = boot();
            // Past retrace and timer expiry, with both video flags masked.
            let at = Time::cdi(9_000_000_000);
            let mut slot = player.slot();
            assert!(matches!(
                player.run_until(&mut Play, at, &mut slot),
                RunOutcome::Reached(cut) if cut == at
            ));
            let mut scratch = player.state_scratch();
            let (bytes, entries) = player.cdi_file_requirements(&mut scratch).unwrap();
            let mut file = vec![0; bytes];
            let len = player.cdi_save_file(&mut file, &mut scratch).unwrap();
            let mut other = boot();
            other
                .cdi_load_file(&file[..len], &mut scratch, &mut Directory::new(entries))
                .unwrap();
            assert_eq!(other.cut(), at);
            assert_eq!(
                other.machine().board().cartridge_state().video_status,
                if fitted { 0x0900 } else { 0 }
            );
            u128::from_be_bytes(other.machine().identity().fingerprint)
        })
    });
    assert_eq!(
        ids,
        [
            [
                0xbfd0_1d60_c9fc_88cb_143d_e6c8_4262_a867,
                0x4872_6be0_98dc_943d_95a9_d6a7_0877_5cf4,
            ],
            [
                0x206b_5093_55ab_3f94_feaa_2175_d0b1_f54e,
                0xb3a3_770b_33ae_f312_3878_8ad0_a3c2_97d0,
            ],
        ]
    );
}
