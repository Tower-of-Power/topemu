// SPDX-License-Identifier: MPL-2.0
//! Memory and CRU decode and the data held between CLKOUT samples.

use top_psg::Psg;
use top_tms9995::{Access, Cycle, Phase, Reply};
use top_vdp::ti::PortAccess;

use crate::{CPU_TICKS, Cartridge, Firmware, Inputs, PSG_TICKS, Player, Row};

const OPEN_BUS: u8 = 0xff;

/// Responder for a single physical strobe. ROM offsets are file offsets.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Select {
    Firmware(u16),
    Cartridge(u16),
    Video(PortAccess),
    Sound(u8),
    Input(Row),
    Zero,
    OpenBus,
    Ignored,
    Cpu,
    ExternalCru,
}

/// The assembly supplies one clocked PSG and a timed VDP port handler.
/// A checkpoint between clocks also needs the held data and READY deadline.
#[derive(Clone)]
pub struct Board {
    firmware: Firmware,
    cartridge: Option<Cartridge>,
    pub inputs: Inputs,
    data: u8,
    sound_release: u64,
}

impl Board {
    #[must_use]
    pub fn new(firmware: Firmware, cartridge: Option<Cartridge>) -> Self {
        Self {
            firmware,
            cartridge,
            inputs: Inputs::default(),
            data: 0,
            sound_release: 0,
        }
    }

    /// Side-effect-free decode. IAQ does not alter the memory map.
    #[must_use]
    pub fn decode(&self, access: Access) -> Select {
        match access {
            Access::Internal { .. }
            | Access::Cru { internal: true, .. }
            | Access::Read {
                address: 0xf000..=0xf0fb | 0xfffa..=0xffff,
                ..
            }
            | Access::Write {
                address: 0xf000..=0xf0fb | 0xfffa..=0xffff,
                ..
            } => Select::Cpu,
            Access::Cru { .. } => Select::ExternalCru,
            Access::External(_) => Select::Ignored,
            Access::Read { address, .. } => match address {
                0x0000..=0x3fff => Select::Firmware(address),
                0x4000..=0xbfff => self
                    .cartridge
                    .as_ref()
                    .and_then(|cart| cart.geometry().offset(address))
                    .map_or(Select::OpenBus, Select::Cartridge),
                0xe000 => Select::Video(PortAccess::ReadData),
                0xe002 => Select::Video(PortAccess::ReadStatus),
                0xe110 => Select::Zero,
                0xe800 => Select::Input(Row::Pad(Player::One)),
                0xea00 => Select::Input(Row::Functions),
                0xec00 => Select::Input(Row::Movement),
                0xee00 => Select::Input(Row::Pad(Player::Two)),
                _ => Select::OpenBus,
            },
            Access::Write { address, data } => match address {
                0xe000 => Select::Video(PortAccess::WriteData(data)),
                0xe002 => Select::Video(PortAccess::WriteControl(data)),
                0xe200 => Select::Sound(data),
                _ => Select::Ignored,
            },
        }
    }

    /// Inspect a board byte with no strobe. The CPU supplies internal bytes.
    #[must_use]
    pub fn peek(&self, address: u16, video: &top_vdp::ti::TiVdp) -> Option<u8> {
        match self.decode(Access::Read {
            address,
            iaq: false,
        }) {
            Select::Firmware(offset) => Some(self.firmware.read(offset)),
            Select::Cartridge(offset) => self
                .cartridge
                .as_ref()?
                .image()
                .get(usize::from(offset))
                .copied(),
            Select::Video(PortAccess::ReadData) => Some(video.peek_buffer()),
            Select::Video(PortAccess::ReadStatus) => Some(video.peek_status()),
            Select::Input(row) => Some(self.inputs.read(row)),
            Select::Zero => Some(0),
            Select::OpenBus => Some(OPEN_BUS),
            _ => None,
        }
    }

    /// Release after 32 rising edges for a write on the aligned clock grid.
    #[must_use]
    pub const fn ready_deadline(strobe: u64) -> u64 {
        strobe.saturating_add(32 * PSG_TICKS - strobe % PSG_TICKS)
    }

    /// Raw PSG READY release in board ticks, zero before the first write.
    #[must_use]
    pub const fn sound_release(&self) -> u64 {
        self.sound_release
    }

    /// Data held through a continued strobe.
    #[must_use]
    pub const fn held_data(&self) -> u8 {
        self.data
    }

    /// Restore the latches after the assembly validates the CPU pins and time.
    pub fn restore_latches(&mut self, data: u8, release: u64) {
        self.data = data;
        self.sound_release = release;
    }

    /// Respond once per CLKOUT to the callback from `Tms9995::clock`.
    /// Advance the PSG through the strobe tick first. The video handler
    /// applies one select and returns the sampled byte on reads. It owns
    /// the timing reference, including any pending chip events (U-5829).
    #[must_use]
    pub fn respond(
        &mut self,
        cycle: Cycle,
        sound: &mut Psg,
        video: impl FnOnce(PortAccess) -> Option<u8>,
    ) -> Reply {
        match cycle {
            // The CPU samples the strap separately from transfer READY.
            Cycle::Release => {
                return Reply {
                    ready: false,
                    data: 0,
                };
            }
            Cycle::Bus {
                access,
                phase: Phase::Start,
            } => self.data = self.strobe(access, sound, video),
            Cycle::Bus {
                phase: Phase::Continue,
                ..
            } => {}
            Cycle::Reset | Cycle::Hold | Cycle::Idle | Cycle::Compute => return Reply::READY,
        }

        // Provisional opposite-edge synchronizer. A coincident PSG edge
        // precedes the sample. The half-clock offset is independent of
        // the duration of the busy pulse (U-5822).
        let sample = sound.state().reached().saturating_sub(CPU_TICKS / 2);
        Reply {
            ready: sample >= self.sound_release,
            data: self.data,
        }
    }

    fn strobe(
        &mut self,
        access: Access,
        sound: &mut Psg,
        video: impl FnOnce(PortAccess) -> Option<u8>,
    ) -> u8 {
        match self.decode(access) {
            Select::Firmware(offset) => self.firmware.read(offset),
            Select::Cartridge(offset) => {
                let cart = self.cartridge.as_ref().expect("selected occupied socket");
                cart.image()[usize::from(offset)]
            }
            Select::Video(port) => video(port).unwrap_or(OPEN_BUS),
            Select::Sound(byte) => {
                sound.write(byte);
                self.sound_release = Self::ready_deadline(sound.state().reached());
                0
            }
            Select::Input(row) => self.inputs.read(row),
            Select::OpenBus => OPEN_BUS,
            Select::Cpu | Select::Ignored | Select::Zero | Select::ExternalCru => 0,
        }
    }
}
