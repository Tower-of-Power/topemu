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
    assert_eq!(BEHAVIOUR_EPOCH, 15);
    assert_eq!(resource_table().fingerprint(), 0xa8a7_c249_15b7_e671);
    assert_eq!(locked_layout(*b"CIBD", 3), Some(0xef70_5782_0ddd_8880));
    assert_eq!(locked_layout(*b"CIBD", 4), Some(0x1f16_af4e_bb8c_3f4d));
    assert_eq!(locked_layout(*b"CIDV", 2), Some(0x2c9b_4823_f9a0_3df7));
    assert_eq!(locked_layout(*b"CIDV", 3), Some(0x3dc6_c1c1_a472_2506));
    assert_eq!(locked_layout(*b"CIAU", 2), Some(0xb359_b6be_c72b_65e6));
    assert_eq!(locked_layout(*b"CIAU", 3), Some(0x2361_db27_5666_8b3e));
    assert_eq!(locked_layout(*b"CIPT", 1), Some(0xacc0_8ba5_232f_68bb));
    assert_eq!(locked_layout(*b"CIPT", 2), Some(0x7a8d_bc01_b30a_7e78));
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
                0x2b17_f084_659f_a5ee_055f_f5f5_3e03_6715,
                0x3c1d_f886_6db3_e761_01c4_20fc_b1d7_775b,
            ],
            [
                0xe2dd_c8f3_69a9_4945_5084_401c_d9a6_77b8,
                0x9bc7_61e5_f97f_0cf6_f36e_af26_ff70_1839,
            ],
        ]
    );
}
