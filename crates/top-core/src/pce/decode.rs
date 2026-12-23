// SPDX-License-Identifier: MPL-2.0
//! Physical target selection. Register effects belong to the selected device.

use top_bus::pce_observe::StorageByte;
use top_huc6280::Read;

use super::{board::Devices, debug::IoView, sound::Sound};

pub(super) use top_pce::{
    decode::Target,
    port::{PortRead, PortWrite},
};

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
                        let value = PortRead::from(card.peek(address));
                        if matches!(value.value, Read::Driven(_)) {
                            return value;
                        }
                    }
                    if address >= super::ld::NEC_PAC_BIOS_LEN {
                        return PortRead::OPEN;
                    }
                }
                self.card.peek(address).into()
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
            Target::Card(address) => self.card.write(address, data).into(),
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
