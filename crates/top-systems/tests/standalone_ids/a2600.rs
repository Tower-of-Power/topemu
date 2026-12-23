// SPDX-License-Identifier: MPL-2.0
use top_state::xxh64;
use top_systems::{Composition, System};

use super::common::{INSTANCE, KINDS, run};

#[test]
fn a2600_tables_files_and_probes() {
    use top_systems::a2600::{A2600, A2600Ext, A2600StateExt, Config};

    let ids = KINDS.map(|kind| {
        let mut rom = vec![0xea; 4096];
        // The 8,000-tick cut lands in CPU cycle 59, during the first WSYNC hold.
        rom[..9].copy_from_slice(&[0xa9, 0, 0x85, 2, 0xa5, 0x80, 0x4c, 0, 0xf0]);
        rom[0xffc..0xffe].copy_from_slice(&0xf000_u16.to_le_bytes());
        let mut system =
            System::<A2600>::a2600_power_on(Config::default(), rom.into(), INSTANCE).unwrap();
        let trace = run(&mut system, kind, 1);
        let mut tools = system.a2600_file_tools().unwrap();
        let mut file = vec![0; tools.size_bound()];
        let len = system.a2600_save_file(&mut file, &mut tools).unwrap();
        (
            A2600::table(kind).fingerprint(),
            trace,
            xxh64(0, &file[..len]),
        )
    });
    assert_eq!(
        ids,
        [
            (
                0xa2a1_cf7b_d369_040f,
                0xa17a_7549_422e_948c,
                0xe573_c0e4_d33a_5df9,
            ),
            (
                0xa2a1_cf7b_d369_040f,
                0xa17a_7549_422e_948c,
                0xe573_c0e4_d33a_5df9,
            ),
            (
                0x9be7_58e9_4153_6ed6,
                0xa17a_7549_422e_948c,
                0xe573_c0e4_d33a_5df9,
            ),
        ]
    );
}
