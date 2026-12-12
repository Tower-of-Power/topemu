// SPDX-License-Identifier: MPL-2.0
//! Entirely synthetic VDP storage: no cartridge or extracted assets.
use top_host_api::*;
pub struct Synthetic {
    ram: Vec<u8>,
    cram: Vec<u8>,
    vsram: [u8; 80],
    sat: [[u8; 4]; 80],
    registers: [u8; 24],
}
impl Default for Synthetic {
    fn default() -> Self {
        let mut s = Self {
            ram: vec![0; 65536],
            cram: vec![0; 128],
            vsram: [0; 80],
            sat: [[0; 4]; 80],
            registers: [0; 24],
        };
        s.registers[1] = 0x44;
        s.registers[2] = 0x20;
        s.registers[3] = 0x30;
        s.registers[4] = 5;
        s.registers[5] = 0x68;
        s.registers[12] = 0x81;
        s.registers[13] = 0x3c;
        s.registers[15] = 2;
        s.registers[16] = 1;
        s.registers[17] = 0x94;
        s.registers[18] = 3;
        for i in 0..64_u16 {
            let word = ((i & 7) << 1) | (((i >> 1) & 7) << 5) | (((i >> 2) & 7) << 9);
            let start = usize::from(i) * 2;
            s.cram[start..start + 2].copy_from_slice(&word.to_be_bytes());
        }
        for tile in 1..16 {
            for y in 0..8 {
                for pair in 0..4 {
                    s.ram[(tile * 32 + y * 4 + pair) ^ 1] = if (pair + y) % 2 == 0 {
                        0x11 * tile.to_le_bytes()[0]
                    } else {
                        0
                    };
                }
            }
        }
        for base in [0x8000, 0xa000, 0xc000] {
            for cell in 0..2048 {
                let word = (1 + u16::try_from(cell % 15).unwrap())
                    | (u16::try_from(cell % 4).unwrap() << 13);
                s.ram[base + cell * 2..base + cell * 2 + 2].copy_from_slice(&word.to_le_bytes());
            }
        }
        s.sat[0] = [128, 0, 1, 5];
        s.sat[1] = [152, 0, 0, 0];
        for i in 0..2 {
            let start = 0xd000 + i * 8;
            s.ram[start + 4..start + 6].copy_from_slice(&1_u16.to_le_bytes());
            s.ram[start + 6..start + 8]
                .copy_from_slice(&(128_u16 + u16::try_from(i).unwrap() * 32).to_le_bytes());
        }
        s
    }
}
impl Probe for Synthetic {
    fn cpus(&self) -> &[DebugCpu] {
        const CPUS: [DebugCpu; 1] = [DebugCpu {
            source: SourceId(1),
            name: "M68K",
            address_digits: 6,
            space: AddressSpace(5),
            ram_start: 0xff_0000,
        }];
        &CPUS
    }

    fn address_spaces(&self) -> &[(AddressSpace, &'static str)] {
        &[(AddressSpace(5), "Mega Drive memory")]
    }

    fn vdp(&self) -> Option<VdpDebug<'_>> {
        Some(VdpDebug {
            vram: &self.ram,
            cram: &self.cram,
            vsram: &self.vsram,
            registers: self.registers,
            sat_cache: &self.sat,
            raster: [0, 0],
            sprite_line: 0,
            sprite_selected: &[0, 1],
            sprite_masked: false,
            sprite_flags: 0,
        })
    }
    fn set_rule(&mut self, _: Rule) -> Result<RuleId, DebugError> {
        Err(DebugError::Unsupported)
    }
    fn clear_rule(&mut self, _: RuleId) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
    fn step(&mut self, _: StepUnit) -> Result<RuleId, DebugError> {
        Err(DebugError::Unsupported)
    }
    fn pause(&mut self) -> Result<Time, DebugError> {
        Err(DebugError::Unsupported)
    }
    fn peek(&self, space: AddressSpace, at: u64, out: &mut [u8]) -> Result<(), DebugError> {
        if space != AddressSpace(5) || at != 0xff_0000 || out.len() != 1 {
            return Err(DebugError::Unsupported);
        }
        out[0] = 0xa5;
        Ok(())
    }
    fn registers(&self, _: SourceId) -> Result<Vec<Register>, DebugError> {
        Err(DebugError::Unsupported)
    }
    fn last_writer(&self, _: AddressSpace, _: u64) -> Result<LastWriter, DebugError> {
        Err(DebugError::Unsupported)
    }
    fn write(&mut self, _: AddressSpace, _: u64, _: u8, _: u64, _: Time) -> Result<(), DebugError> {
        Err(DebugError::Unsupported)
    }
}
