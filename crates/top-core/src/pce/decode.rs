// SPDX-License-Identifier: MPL-2.0
//! Physical target selection. Register effects belong to the selected device.

use top_bus::pce_observe::StorageByte;
use top_huc6280::Read;

use super::{board::Devices, debug::IoView, sound::Sound, video};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u16)]
pub enum PceSpace {
    Logical = 0,
    Physical = 1,
    Wram = 2,
    Card = 3,
    Video = 4,
    Sound = 5,
    Timer = 6,
    Input = 7,
    Interrupt = 8,
    Expansion = 9,
    Vram = 10,
    Satb = 11,
    Palette = 12,
    VdcRegisters = 13,
    Vram1 = 14,
    Satb1 = 15,
    VdcRegisters1 = 16,
    VpcRegisters = 17,
    /// Arcade Card DRAM by linear offset.
    ArcadeRam = 18,
    /// Arcade Card registers, offset 0 at CPU page `FF` offset `$1A00`.
    ArcadePorts = 19,
    CardRam = 21,
    BackupRam = 22,
    CdWorkRam = 23,
    SuperRam = 24,
    AdpcmRam = 25,
}

#[derive(Clone, Copy)]
pub(super) enum Target {
    Card(usize),
    Wram(usize),
    Video(video::Port),
    Psg(u8),
    Timer,
    Input,
    Interrupt(u8),
    Expansion,
    Open,
}

impl Target {
    pub const fn decode(physical: u32, wram_mask: usize) -> Self {
        match physical {
            0..=0x0f_ffff => Self::Card(physical as usize),
            0x10_0000..=0x10_ffff | 0x1e_e000..=0x1e_ffff | 0x1f_f800..=0x1f_ffff => {
                Self::Expansion
            }
            0x1f_0000..=0x1f_7fff => Self::Wram(physical as usize & wram_mask),
            0x1f_e000..=0x1f_e3ff => Self::Video(video::Port::Vdc((physical & 31) as u8)),
            0x1f_e400..=0x1f_e7ff => Self::Video(video::Port::Vce((physical & 7) as u8)),
            0x1f_e800..=0x1f_ebff => Self::Psg((physical & 15) as u8),
            0x1f_ec00..=0x1f_efff => Self::Timer,
            0x1f_f000..=0x1f_f3ff => Self::Input,
            0x1f_f400..=0x1f_f7ff => Self::Interrupt((physical & 3) as u8),
            _ => Self::Open,
        }
    }

    pub const fn space(self) -> PceSpace {
        match self {
            Self::Card(_) => PceSpace::Card,
            Self::Wram(_) => PceSpace::Wram,
            Self::Video(_) => PceSpace::Video,
            Self::Psg(_) => PceSpace::Sound,
            Self::Timer => PceSpace::Timer,
            Self::Input => PceSpace::Input,
            Self::Interrupt(_) => PceSpace::Interrupt,
            Self::Expansion => PceSpace::Expansion,
            Self::Open => PceSpace::Physical,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct PortRead {
    pub value: Read,
    pub storage: Option<StorageByte>,
}

impl PortRead {
    pub const OPEN: Self = Self {
        value: Read::OpenBus(0xff),
        storage: None,
    };

    pub const fn driven(value: u8) -> Self {
        Self {
            value: Read::Driven(value),
            storage: None,
        }
    }

    pub const fn stored(value: u8, storage: StorageByte) -> Self {
        Self {
            value: Read::Driven(value),
            storage: Some(storage),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct PortWrite {
    pub storage: Option<StorageByte>,
    pub pins: Option<u8>,
}

impl PortWrite {
    pub const IGNORED: Self = Self {
        storage: None,
        pins: None,
    };
}

fn wram_byte(offset: usize) -> StorageByte {
    StorageByte {
        id: super::board::WRAM,
        offset: u32::try_from(offset).unwrap_or_default(),
        lane: 0,
    }
}

impl Devices {
    pub fn decode(&self, physical: u32) -> Target {
        if self.expansion.claims_slot_page(physical) {
            Target::Expansion
        } else {
            Target::decode(physical, self.wram.bytes().len() - 1)
        }
    }

    pub fn peek(&self, physical: u32, io: IoView) -> PortRead {
        match self.decode(physical) {
            Target::Card(address) => {
                if let Some(pac) = self
                    .expansion
                    .installed_cd()
                    .and_then(|cd| cd.drive.pac.as_ref())
                {
                    if let Some(card) = &pac.card {
                        let value = card.peek(address);
                        if matches!(value.value, Read::Driven(_)) {
                            return value;
                        }
                    }
                    if address >= super::ld::NEC_PAC_BIOS_LEN {
                        return PortRead::OPEN;
                    }
                }
                self.card.peek(address)
            }
            Target::Wram(offset) => PortRead::stored(self.wram.bytes()[offset], wram_byte(offset)),
            Target::Video(port) => self.video.peek(port),
            Target::Psg(_) => Sound::peek(io.latch),
            Target::Timer => PortRead::driven(io.timer_read()),
            Target::Input => {
                let pad = self.input.read(self.japanese, self.expansion.present());
                PortRead::driven(self.memory_base.as_ref().map_or(pad, |base| base.read(pad)))
            }
            Target::Interrupt(register) => PortRead::driven(io.interrupt_read(register)),
            Target::Expansion => self.expansion.peek(physical),
            Target::Open => PortRead::OPEN,
        }
    }

    pub fn read(&mut self, physical: u32, at: u64) -> PortRead {
        match self.decode(physical) {
            Target::Video(port) => self.video.read(port, at),
            Target::Expansion => self.expansion.read(physical, at),
            _ => self.peek(physical, IoView::default()),
        }
    }

    pub fn write(&mut self, physical: u32, data: u8, at: u64) -> PortWrite {
        match self.decode(physical) {
            Target::Card(address) => self.card.write(address, data),
            Target::Wram(offset) => {
                assert!(
                    self.wram.write(offset, &[data]),
                    "WRAM decode masks the offset"
                );
                PortWrite {
                    storage: Some(wram_byte(offset)),
                    pins: None,
                }
            }
            Target::Video(port) => self.video.write(port, data, at),
            Target::Psg(register) => self.sound.write(register, data, at),
            Target::Input => {
                if let Some(base) = &mut self.memory_base {
                    base.write(data & 3);
                }
                PortWrite {
                    pins: self.input.write(data, at),
                    storage: None,
                }
            }
            Target::Expansion => {
                let effect = self.expansion.write(physical, data, at);
                if let Some(cd) = self.expansion.installed_cd() {
                    if cd.cd_alias(physical, false) == super::expansion::FADER_PORT {
                        self.sound.write_fader(at, data);
                    }
                    if let Some(pac) = &cd.drive.pac {
                        self.sound.set_ld_audio(at, pac.audio());
                    }
                }
                effect
            }
            _ => PortWrite::IGNORED,
        }
    }
}
