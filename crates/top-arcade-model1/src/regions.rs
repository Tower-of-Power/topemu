// SPDX-License-Identifier: MPL-2.0
//! Assembled regions. See docs/research/model1/README.md:248-310,
//! single-source inventory for the first I/O board and optional local comm PCB.
//! The caller resolves the sockets and verifies each member before assembly.

use alloc::boxed::Box;
use top_eeprom_93c46::Timing;
use top_state::{pod_struct, xxh64};

pub struct Regions {
    pub main: Box<[u8]>,
    pub polygons: Box<[u8]>,
    pub copro_program: Box<[u8]>,
    pub copro_table: Box<[u8]>,
    pub copro_data: Option<Box<[u8]>>,
    /// Socket pairs 315-5571 and 315-5572 in that order.
    pub geometry: [Box<[u8]>; 2],
    pub geometry_tables: Box<[u8]>,
    pub raster_table: Box<[u8]>,
    pub sound: Box<[u8]>,
    pub samples: [Box<[u8]>; 2],
    pub io: Box<[u8]>,
    pub comm: Option<Box<[u8]>>,
    pub eeprom_seed: Option<[u8; 128]>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RegionError {
    pub name: &'static str,
    pub expected: usize,
    pub actual: usize,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) struct Identity {
    pub hashes: [u64; 15],
    pub population: u8,
    pub dips: [u8; 3],
    pub durations: [u64; 4],
    pub versions: [u16; 8],
    pub grid: u32,
}

pod_struct!(Identity {
    1 => hashes: [u64; 15],
    2 => population: u8,
    3 => dips: [u8; 3],
    4 => durations: [u64; 4],
    5 => versions: [u16; 8],
    6 => grid: u32,
});

impl Regions {
    pub(crate) fn identity(&self, dips: [u8; 3], timing: Timing) -> Result<Identity, RegionError> {
        let sockets: [(&str, &[u8], usize); 15] = [
            ("maincpu", &self.main, 0x200_0000),
            ("polygons", &self.polygons, 0x100_0000),
            ("tgp_copro", &self.copro_program, 0x2000),
            ("copro_tables", &self.copro_table, 0x4_0000),
            ("315_5571", &self.geometry[0], 0x2000),
            ("315_5572", &self.geometry[1], 0x2000),
            ("other_data", &self.geometry_tables, 0x8_0000),
            ("other_other_data", &self.raster_table, 0x2_0000),
            ("sndcpu", &self.sound, 0xc_0000),
            ("pcm1", &self.samples[0], 0x40_0000),
            ("pcm2", &self.samples[1], 0x40_0000),
            ("iocpu", &self.io, 0x1_0000),
            (
                "copro_data",
                self.copro_data.as_deref().unwrap_or_default(),
                if self.copro_data.is_some() {
                    0x20_0000
                } else {
                    0
                },
            ),
            (
                "commcpu",
                self.comm.as_deref().unwrap_or_default(),
                if self.comm.is_some() { 0x2_0000 } else { 0 },
            ),
            (
                "eeprom",
                self.eeprom_seed.as_slice().as_flattened(),
                usize::from(self.eeprom_seed.is_some()) * 128,
            ),
        ];
        for (name, data, expected) in sockets {
            if data.len() != expected {
                return Err(RegionError {
                    name,
                    expected,
                    actual: data.len(),
                });
            }
        }
        Ok(Identity {
            hashes: sockets.map(|(_, data, _)| xxh64(0, data)),
            population: u8::from(self.copro_data.is_some())
                | (u8::from(self.comm.is_some()) << 1)
                | (u8::from(self.eeprom_seed.is_some()) << 2),
            dips,
            durations: [
                timing.write,
                timing.erase,
                timing.write_all,
                timing.erase_all,
            ],
            versions: crate::state::VERSIONS,
            grid: crate::MASTER_HZ,
        })
    }
}
