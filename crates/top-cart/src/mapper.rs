// SPDX-License-Identifier: MPL-2.0
//! Address and register decode for the mapper profiles in cartridge.md.

use top_state::pod_struct;

use crate::{Beat, Board, Mapper, SaveGate};

pub(crate) const WINDOW: u32 = 0x8_0000;
pub(crate) const APERTURE: u32 = 8 * WINDOW;

#[derive(Clone, Copy)]
pub(crate) struct Latches {
    banks: [u8; 8],
    pub control: u8,
    d: u8,
    e: u8,
    f: u8,
    select: u8,
    locked: bool,
    pub flash_bank: bool,
    pub th: bool,
    pub pad_one: [u8; 2],
    pub pad_two: [u8; 2],
}

pod_struct!(Latches { 1 => banks: [u8; 8], 2 => control: u8, 3 => d: u8, 4 => e: u8,
    5 => f: u8, 6 => select: u8, 7 => locked: bool, 8 => flash_bank: bool,
    9 => th: bool, 10 => pad_one: [u8; 2], 11 => pad_two: [u8; 2] });

impl Latches {
    pub(crate) const fn reset() -> Self {
        Self {
            banks: [0, 1, 2, 3, 4, 5, 6, 7],
            control: 0,
            d: 0,
            e: 0x80,
            f: 0,
            select: 0,
            locked: false,
            flash_bank: false,
            th: true,
            pad_one: [0x3f; 2],
            pad_two: [0x3f; 2],
        }
    }

    pub(crate) const fn for_board(mapper: Mapper) -> Self {
        let mut latches = Self::reset();
        if matches!(mapper, Mapper::PierSolar { .. }) {
            latches.control = 1;
            latches.select = 3;
        }
        latches
    }

    pub(crate) fn for_image(mapper: Mapper, bank_count: usize) -> Self {
        let mut latches = Self::for_board(mapper);
        if mapper == Mapper::SsfWide8 {
            for bank in &mut latches.banks {
                if usize::from(*bank) >= bank_count {
                    *bank = 0;
                }
            }
        }
        latches
    }

    pub(crate) fn valid_wide(self, bank_count: usize) -> bool {
        self.banks[0] == 0
            && self
                .banks
                .into_iter()
                .all(|bank| usize::from(bank) < bank_count)
    }

    pub(crate) fn valid(self, mapper: Mapper) -> bool {
        let max = match mapper {
            Mapper::Ssf => 63,
            Mapper::EverDriveX | Mapper::EverDriveV2 | Mapper::EverDrivePro => 31,
            Mapper::MegaSdSsf2 => 15,
            Mapper::PierSolar { .. } | Mapper::SsfWide8 => u8::MAX,
            _ => 7,
        };
        (mapper != Mapper::SsfWide8 || self.banks[0] == 0)
            && self.banks.into_iter().all(|bank| bank <= max)
            && [self.pad_one, self.pad_two]
                .into_iter()
                .flatten()
                .all(|pad| pad <= 0x3f)
            && match mapper {
                Mapper::Xband => self.control & !4 == 0 && self.select <= 2,
                Mapper::RealtecPins => self.d <= 3 && self.f <= 3,
                Mapper::RealtecSpan => self.d <= 31 && self.f <= 7 && self.control <= 3,
                Mapper::Multicart1800 { .. } => self.select <= 15,
                Mapper::Golden250 => self.select <= 7,
                Mapper::Radica64 | Mapper::MulticartRotate => self.select <= 63,
                Mapper::Radica128 => self.select <= 31,
                Mapper::PierSolar { .. } => self.select <= 3,
                _ => true,
            }
    }

    pub(crate) fn select_xband_game(&mut self, beat: Beat) {
        if beat.addr == 0x3b_fe02 && beat.low() {
            self.select = if beat.low_byte() == 0 { 1 } else { 2 };
        }
    }

    pub(crate) const fn xband_game_selected(self) -> bool {
        self.select == 1
    }

    pub(crate) const fn xband_reset_map(self) -> bool {
        self.select == 0
    }

    pub(crate) const fn megasd_pcm(self) -> bool {
        self.select == 0x81
    }

    pub(crate) fn sf_readback(self) -> u8 {
        self.f & 0xf0
    }

    pub(crate) fn swapped(self, mapper: Mapper) -> bool {
        matches!(mapper, Mapper::EverDrivePro) && self.control & 8 != 0
    }

    pub(crate) fn writable_rom(self, mapper: Mapper) -> bool {
        match mapper {
            Mapper::EverDriveX | Mapper::EverDriveV2 | Mapper::EverDrivePro => {
                self.control & 0x20 != 0
            }
            Mapper::MegaSdSsf2 => self.control & 0xa0 == 0xa0,
            Mapper::MegaSdWritable => self.control == 0x57,
            _ => false,
        }
    }

    pub(crate) fn save_gate(self, board: Board, gate: SaveGate) -> (bool, bool) {
        match gate {
            SaveGate::Always => (true, true),
            SaveGate::Standard { protect_wired } => (
                self.control & 1 != 0,
                !protect_wired || self.control & 2 == 0,
            ),
            SaveGate::Mapper => match board.mapper {
                Mapper::Sf001 => (self.control & 0x80 != 0, true),
                Mapper::Sf004 => (self.d & 0x80 != 0, self.e & 0x80 != 0),
                Mapper::Wd1601 => (self.select != 0, true),
                Mapper::EverDrivePro
                | Mapper::EverDriveX
                | Mapper::EverDriveV2
                | Mapper::MegaSdSsf2 => (true, self.writable_rom(board.mapper)),
                _ => (false, false),
            },
        }
    }

    pub(crate) fn banked_save(self, board: Mapper, addr: u32) -> Option<u32> {
        let bank = self.banks[(addr / WINDOW) as usize];
        let offset = addr % WINDOW;
        match board {
            Mapper::EverDrivePro if bank == 31 => Some(offset),
            Mapper::EverDriveX if bank == 31 => offset.checked_sub(WINDOW / 2),
            Mapper::EverDriveV2 if bank == 28 && offset < 0x8000 => Some(offset),
            Mapper::MegaSdSsf2 if addr / WINDOW == 7 && self.select == 0x80 => Some(offset),
            _ => None,
        }
    }

    pub(crate) fn rom_index(self, mapper: Mapper, addr: u32, len: usize) -> Option<u32> {
        let page = addr >> 16;
        let physical = match mapper {
            Mapper::Xband => return (addr < 0x8_0000).then_some(addr),
            Mapper::PierSolar { boot_offset } if self.select != 0 => {
                return boot_offset.checked_add(addr & 0x7fff);
            }
            Mapper::PierSolar { .. } if addr >= 5 * WINDOW => {
                u32::from(self.banks[(addr / WINDOW) as usize]) * WINDOW + addr % WINDOW
            }
            Mapper::Ssf
            | Mapper::SsfWide8
            | Mapper::EverDriveX
            | Mapper::EverDriveV2
            | Mapper::EverDrivePro
            | Mapper::MegaSdSsf2 => {
                if mapper == Mapper::MegaSdSsf2 && addr / WINDOW == 7 && self.select == 0x81 {
                    return None;
                }
                u32::from(self.banks[(addr / WINDOW) as usize]) * WINDOW + addr % WINDOW
            }
            Mapper::LockOn {
                top_present,
                top_mask,
            } => {
                return match addr {
                    0..=0x1f_ffff => Some(addr),
                    0x30_0000..=0x3f_ffff if self.control & 1 != 0 => {
                        Some(0x60_0000 | (addr & 0x3_ffff))
                    }
                    _ if top_present => Some(0x20_0000 + (addr & top_mask)),
                    _ => None,
                };
            }
            Mapper::RealtecPins if self.locked => {
                let mask = u32::from(self.d) << 1;
                let page = ((page & 7) & !mask) | (u32::from(self.f) << 1 & mask);
                (page << 16) | (addr & 0xffff)
            }
            Mapper::RealtecPins => 0x7e000 | (addr & 0x1fff),
            Mapper::RealtecSpan => {
                let base = (u32::from(self.control) * 8 + u32::from(self.f)) * 0x2_0000;
                let span = u32::from(self.d) * 0x2_0000;
                if span == 0 || (base + span) as usize > len {
                    return u32::try_from(len.checked_sub(0x2000)? + (addr & 0x1fff) as usize).ok();
                }
                base + addr % span
            }
            Mapper::MulticartBase => (u32::from(self.select) << 16) + addr,
            Mapper::MulticartRotate => {
                (((page + u32::from(self.select)) & 63) << 16) | (addr & 0xffff)
            }
            Mapper::Radica64 => addr | (u32::from(self.select) << 16),
            Mapper::Radica128 if addr < 0x20_0000 => addr | (u32::from(self.select) << 17),
            Mapper::Multicart1800 { .. } => (u32::from(self.select) << 17) + addr,
            Mapper::Golden250 => ((u32::from(self.select) << 18) + addr) & 0x1f_ffff,
            Mapper::Wd1601 if self.select != 0 && addr < 0x20_0000 => addr + 0x20_0000,
            Mapper::Sf001 if self.control & 0x80 != 0 && addr < 0x4_0000 => addr + 0x38_0000,
            Mapper::Sf002 if self.control & 0x80 != 0 && (0x20_0000..0x3c_0000).contains(&addr) => {
                addr - 0x20_0000
            }
            Mapper::Sf004 if addr < 0x20_0000 => {
                let bank = u32::from(self.f >> 4 & 7);
                let ascending = if self.e & 0x40 != 0 { addr >> 18 } else { 0 };
                (((bank + ascending) & 7) << 18) | (addr & 0x3_ffff)
            }
            _ => addr,
        };
        Some(physical)
    }

    pub(crate) fn write(&mut self, board: Mapper, beat: Beat) {
        if beat.time_port() {
            self.write_time(board, beat);
            return;
        }
        let value = beat.handler_byte();
        match board {
            Mapper::RealtecPins | Mapper::RealtecSpan if beat.high() => {
                let value = beat.high_byte();
                if matches!(board, Mapper::RealtecPins) {
                    if !self.locked {
                        match beat.addr {
                            0x40_0000 => self.locked = value & 1 != 0,
                            0x40_2000 => self.d = value & 3,
                            0x40_4000 => self.f = value & 3,
                            _ => {}
                        }
                    }
                } else {
                    match beat.addr {
                        0x40_0000 => self.control = value >> 1 & 3,
                        0x40_2000 => self.d = value & 31,
                        0x40_4000 => self.f = value & 7,
                        _ => {}
                    }
                }
            }
            Mapper::Xband if beat.addr == 0x3b_fe02 && beat.low() => {
                self.control = beat.low_byte() & 4;
            }
            Mapper::Golden250 if (0x8_0000..0x9_0000).contains(&beat.addr) => {
                self.select = ((value & 1) << 2) | (value >> 6 & 3);
            }
            Mapper::Sf001 if beat.addr < 0x1_0000 && beat.addr & 0xf00 == 0xe00 && !self.locked => {
                self.control = value;
                self.locked = value & 0x20 != 0;
            }
            Mapper::Sf002 if beat.addr < 0x1_0000 && beat.addr & 0xf00 == 0xe00 => {
                self.control = value;
            }
            Mapper::Sf004 if beat.addr < 0x1_0000 => match beat.addr & 0xf00 {
                0xd00 => self.d = value,
                0xe00 => self.e = value,
                0xf00 if self.e & 0x80 != 0 => self.f = value,
                _ => {}
            },
            _ => {}
        }
    }

    /// Bounded compatibility policy from large-rom-mappers.md §6; single-source.
    /// Kept on the TIME write path so plain ROM reads pay no new size check.
    pub(crate) fn write_wide(&mut self, beat: Beat, bank_count: usize) {
        let port = beat.addr.to_le_bytes()[0];
        if port < 0xf0 || !beat.low() {
            return;
        }
        let window = usize::from((port & 15) >> 1);
        if window == 0 {
            self.control = beat.low_byte() & 3;
        } else if (!beat.word() || beat.high_byte() == 0)
            && usize::from(beat.low_byte()) < bank_count
        {
            self.banks[window] = beat.low_byte();
        }
    }

    fn write_time(&mut self, mapper: Mapper, beat: Beat) {
        let value = beat.low_byte();
        let port = beat.addr.to_le_bytes()[0];
        let window = usize::from((port & 15) >> 1);
        match mapper {
            Mapper::PierSolar { .. } if port == 0 && beat.low() => self.control = value,
            Mapper::PierSolar { .. }
                if matches!(port, 2 | 4 | 6) && beat.low() && self.control & 2 != 0 =>
            {
                self.banks[4 + window] = value;
            }
            Mapper::MulticartBase => self.select = port & 0x3e,
            Mapper::MulticartRotate if port < 0x60 && beat.low() => self.select = (port | 1) & 63,
            Mapper::Wd1601 if port == 2 && beat.word() => self.select = 1,
            Mapper::MegaSdSsf2 if port == 0xf0 && beat.high() => {
                self.control = beat.handler_byte() & 0xa0;
                self.banks[0] = 0;
            }
            Mapper::MegaSdSsf2 if port >= 0xf0 && beat.low() => {
                if window != 0 || self.control & 0x80 != 0 {
                    self.banks[window] = value & 15;
                }
                if window == 7 {
                    self.select = value;
                }
            }
            Mapper::MegaSdWritable if port == 0xfe && beat.low() => self.control = value,
            Mapper::EverDriveX | Mapper::EverDriveV2 | Mapper::EverDrivePro
                if port >= 0xf0 && beat.low() =>
            {
                if beat.word() {
                    if window != 0 || beat.data & 0x8000 != 0 {
                        self.banks[window] = value & 31;
                        if window == 0 {
                            self.control = beat.high_byte() & 0x78;
                        }
                    }
                } else if mapper == Mapper::EverDrivePro {
                    self.banks[window] = value & 31;
                }
            }
            Mapper::Linear | Mapper::LockOn { .. } | Mapper::Ssf if port == 0xf0 && beat.low() => {
                self.control = value & 3;
            }
            Mapper::Ssf if port > 0xf0 && beat.low() => self.banks[window] = value & 63,
            _ => {}
        }
    }

    pub(crate) fn read_effect(&mut self, board: Mapper, beat: Beat) {
        if !beat.word() && pier_read_select(board, beat.addr) {
            self.select = self.select.saturating_sub(1);
        }
        if !beat.time_port() {
            return;
        }
        match board {
            Mapper::Radica64 => self.select = ((beat.addr >> 1) & 63).to_le_bytes()[0],
            Mapper::Radica128 => self.select = ((beat.addr >> 2) & 31).to_le_bytes()[0],
            Mapper::Multicart1800 { .. } if beat.word() => {
                let a = beat.addr.to_le_bytes()[0];
                self.select = ((a & 2) << 2) | (a & 4) | ((a & 16) >> 3) | ((a & 32) >> 5);
            }
            _ => {}
        }
    }
}

pub(crate) fn pier_read_select(board: Mapper, addr: u32) -> bool {
    matches!(board, Mapper::PierSolar { .. }) && (0x1_0000..0x2_0000).contains(&addr)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pier_solar_control_latch_resets_to_one() {
        let reset = Latches::for_board(Mapper::PierSolar { boot_offset: 0 });
        assert_eq!(reset.control, 1);
    }
}
