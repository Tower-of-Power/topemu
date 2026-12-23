// SPDX-License-Identifier: MPL-2.0

use alloc::{boxed::Box, vec};
use core::num::NonZeroU64;

use top_huc6280::Read;
use top_pce::ld::{PacState, TAG};

use super::{LdBootMedia, NEC_PAC_BIOS_LEN, NecPacRegion};
use crate::{
    CdMedia, CdSector, CdTrack,
    pce::{Pce, PceAccessories, prelude::*, tests::tamper},
};

fn disc() -> CdMedia {
    CdMedia::new(
        Box::new([CdTrack {
            start: 0,
            index_one: 150,
            data: true,
        }]),
        180,
    )
    .unwrap()
    .with_sectors(
        vec![
            CdSector {
                raw: [0; 2352],
                subcode: [0; 96]
            };
            180
        ]
        .into_boxed_slice(),
    )
    .unwrap()
}

#[test]
fn nec_bank_and_cd_register_aliases_round_trip_through_pcld() {
    let media = LdBootMedia::Cd(Box::new([disc()]));
    let mut system = Pce::power_on_ld_checked(
        &vec![0; NEC_PAC_BIOS_LEN],
        NecPacRegion::Japan,
        media,
        None,
        PceAccessories::default(),
        NonZeroU64::MIN,
    )
    .unwrap();
    tamper(&mut system, |devices| {
        assert_eq!(devices.read(0x1f_f947, 0).value, Read::Driven(0));
        assert_eq!(devices.read(0x1f_f944, 0).value, Read::Driven(0x20));
        devices.write(0x1f_f920, 0, 0);
        devices.write(0x1f_f923, 0x36, 0);
        assert_eq!(devices.read(0x1f_f947, 0).value, Read::Driven(0));
        devices.write(0x1f_f920, 0x80, 0);
        assert_eq!(devices.read(0x1f_f947, 0).value, Read::Driven(0x36));
        devices.write(0x1f_f947, 0x45, 0);
        assert_eq!(
            devices.read(0x1f_f8d0, 0).value,
            devices.read(0x1f_f800, 0).value
        );
    });
    let mut tools = system.pce_file_tools().unwrap();
    let mut bytes = vec![0; tools.bound];
    let count = system.pce_save_file(&mut bytes, &mut tools).unwrap();
    assert!(bytes[..count].windows(4).any(|tag| tag == TAG));
    assert_eq!(top_state::file::layout::<PacState>(), 0xdac6_297b_b89b_51a4);
    tamper(&mut system, |devices| {
        for _ in 0..5 {
            assert_eq!(devices.read(0x1f_f947, 0).value, Read::Driven(0x45));
        }
        assert_eq!(devices.read(0x1f_f947, 0).value, Read::Driven(0x36));
    });
    system.pce_load_file(&bytes[..count], &mut tools).unwrap();
    assert_eq!(
        tamper(&mut system, |dev| dev.read(0x1f_f947, 0).value),
        Read::Driven(0x45)
    );
}
