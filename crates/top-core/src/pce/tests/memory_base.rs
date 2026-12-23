// SPDX-License-Identifier: MPL-2.0
use alloc::vec;
use core::num::NonZeroU64;

use top_huc6280::Read;
use top_time::{PceTimebase as Grid, Time};

use crate::{
    Play, RunOutcome, System,
    pce::{
        Pce, PceAccessories, PceProfile, PceSaveStore, input::memory_base::LEN, prelude::*,
        tests::tamper,
    },
};

#[test]
fn in_flight_transfer_round_trips_all_state_forms() {
    let mut rom = vec![0; 8192];
    rom[..2].copy_from_slice(&[0x80, 0xfe]);
    rom[8190..].copy_from_slice(&0xe000u16.to_le_bytes());
    let mut sys = System::new_pce_with_accessories(
        PceProfile::default(),
        &rom,
        PceAccessories {
            memory_base: true,
            ..PceAccessories::default()
        },
        NonZeroU64::MIN,
    )
    .unwrap();
    let cut = Time::pce(Grid::LINE);
    assert_eq!(
        sys.run_pce(&mut Play, cut, &mut ()),
        RunOutcome::Reached(cut)
    );

    // Drive the same board port as the guest. Save after the first bit
    // of a two-bit read while CLR remains high.
    let clock = |sys: &mut System<Pce>, bit| {
        tamper(sys, |devices| {
            devices.write(0x1f_f000, bit, cut.edge);
            devices.write(0x1f_f000, bit | 2, cut.edge);
        });
    };
    let kind = PceSaveStore::MemoryBase;
    let mut expected = vec![0; LEN];
    expected[0] = 1;
    sys.pce_import_save(kind, &expected).unwrap();
    for bit in [0, 0, 0, 1, 0, 1, 0, 1, 1, 0, 1] {
        clock(&mut sys, bit);
    }
    for _ in 0..10 {
        clock(&mut sys, 0);
    }
    clock(&mut sys, 0);
    clock(&mut sys, 1);
    for _ in 2..20 {
        clock(&mut sys, 0);
    }
    clock(&mut sys, 0);

    let assert_resume = |sys: &mut System<Pce>| {
        assert_eq!(sys.pce_save_image(kind).unwrap(), expected);
        assert_eq!(sys.pce_peek_physical(0x1f_f000).value, Read::Driven(0xf1));
        tamper(sys, |dev| dev.write(0x1f_f000, 3, cut.edge));
        assert_eq!(sys.pce_peek_physical(0x1f_f000).value, Read::Driven(0xf1));
        clock(sys, 0);
        assert_eq!(sys.pce_peek_physical(0x1f_f000).value, Read::Driven(0xf0));
    };

    let mut slot = sys.slot();
    sys.save(&mut slot).unwrap();
    let mut scratch = sys.state_scratch();
    let mut positional = vec![0; sys.pce_positional_len()];
    sys.pce_encode(&mut positional, &mut scratch).unwrap();
    let mut tools = sys.pce_file_tools().unwrap();
    let mut file = vec![0; tools.bound];
    let len = sys.pce_save_file(&mut file, &mut tools).unwrap();

    let zero = vec![0; LEN];
    assert_resume(&mut sys);
    sys.pce_import_save(kind, &zero).unwrap();
    sys.load(&mut slot).unwrap();
    assert_resume(&mut sys);
    sys.pce_import_save(kind, &zero).unwrap();
    sys.pce_decode(&positional, &mut scratch).unwrap();
    assert_resume(&mut sys);
    sys.pce_import_save(kind, &zero).unwrap();
    sys.pce_load_file(&file[..len], &mut tools).unwrap();
    assert_resume(&mut sys);
}
