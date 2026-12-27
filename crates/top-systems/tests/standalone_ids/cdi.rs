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
    assert_eq!(BEHAVIOUR_EPOCH, 12);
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
                0x10f1_635a_11f0_78c3_cca9_7662_8d27_d9ac,
                0x0043_1d77_3074_727a_261b_d6c7_ef79_fe99,
            ],
            [
                0x4c74_f8f0_f59d_aac7_3eca_d8bf_af53_1dae,
                0x48e5_d243_c239_f1ab_9865_4dc8_559a_982a,
            ],
        ]
    );
}
