// SPDX-License-Identifier: MPL-2.0
//! Everything on the bus except the processor (lib.rs wiring notes).

use alloc::{boxed::Box, vec};

use top_cp1610::{Bus, Lines, Phase};
use top_intv::{
    bus::{Access, Latch},
    controller::Contacts,
    memory::{
        self, DECLE_MASK, EXECUTIVE_SIZE, EXTENSION_SIZE, FLOATING_BUS, INTERRUPT_ADDRESS,
        RESET_ADDRESS, Ram, Region,
    },
    profile::{BoardProfile, FirmwareRole, LaunchError, VideoStandard, identities},
    psg,
};
use top_stic::{
    COLUMNS, GRAM_BYTES, GROM_BYTES,
    compose::{Graphics, WIDTH},
    decode::{self as stic_decode, Target},
    picture::{self, HEIGHT, Picture},
    registers::{MODE_SELECT, Registers},
    sequencer::{FrameState, Tick},
    timing::{Timing, Window},
};

use crate::Cartridge;

/// The firmware images of a launch. Never part of a saved state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Firmware {
    /// 4096 words.
    pub executive: Box<[u16]>,
    /// 2048 bytes.
    pub grom: Box<[u8]>,
    /// 256 words, on boards that carry the extension ROM.
    pub extension: Option<Box<[u16]>>,
}

/// An image file offered to a launch.
#[derive(Clone, Copy, Debug)]
pub struct FirmwareImage<'a> {
    /// SHA-1 of `bytes`, lower-case hexadecimal. The caller computes it.
    pub sha1: &'a str,
    pub bytes: &'a [u8],
}

impl Firmware {
    /// Picks the images the profile's model needs out of `images`, by their
    /// SHA-1.
    ///
    /// # Errors
    /// Returns [`LaunchError::MissingFirmware`] with the role no offered
    /// image fills.
    pub fn from_images(
        profile: BoardProfile,
        images: &[FirmwareImage<'_>],
    ) -> Result<Self, LaunchError> {
        let find = |role| {
            identities(profile.model, role)
                .find_map(|known| {
                    images
                        .iter()
                        .find(|image| image.sha1 == known.sha1 && image.bytes.len() == known.bytes)
                        .map(|image| (known, image.bytes))
                })
                .ok_or(LaunchError::MissingFirmware(role))
        };
        let (known, bytes) = find(FirmwareRole::Executive)?;
        let words: Box<[u16]> = bytes
            .chunks_exact(2)
            .map(|pair| known.order.word([pair[0], pair[1]]))
            .collect();
        // The Intellivision II image starts with the extension.
        let (extension, executive) = words.split_at(words.len() - EXECUTIVE_SIZE);
        let (_, grom) = find(FirmwareRole::Grom)?;
        Ok(Self {
            executive: executive.into(),
            grom: grom.into(),
            extension: (!extension.is_empty()).then(|| extension.into()),
        })
    }
}

const COLUMNS_PER_ROW: u16 = 20;
const _: () = assert!(COLUMNS_PER_ROW as usize == COLUMNS);

/// Index of the left hand controller in [`Board::controllers`].
pub const LEFT: usize = 0;
/// Index of the right hand controller in [`Board::controllers`].
pub const RIGHT: usize = 1;

/// The board: latch, memories, video registers, controllers, firmware and
/// cartridge.
#[derive(Clone, Debug)]
pub struct Board {
    profile: BoardProfile,
    timing: Timing,
    latch: Latch,
    ram: Ram,
    stic: Registers,
    frame: FrameState,
    gram: [u8; GRAM_BYTES],
    /// Sound chip registers by address offset, stored bits only.
    psg: [u8; 16],
    /// Closed contacts of the two hand controllers.
    pub controllers: [Contacts; 2],
    firmware: Firmware,
    cartridge: Option<Cartridge>,
    /// The next IAB phase answers with the reset address.
    reset_vector: bool,
    /// The displayed area, complete at the start of each frame. Derived
    /// output, not machine state.
    picture: Box<Picture>,
    /// Machine cycles since power-on.
    cycles: u64,
}

impl Board {
    /// Assembles a board at power-on.
    ///
    /// # Errors
    /// Refuses a profile that cannot run yet and firmware of the wrong size.
    pub fn new(
        profile: BoardProfile,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
    ) -> Result<Self, LaunchError> {
        profile.check()?;
        if firmware.executive.len() != EXECUTIVE_SIZE {
            return Err(LaunchError::MissingFirmware(FirmwareRole::Executive));
        }
        if firmware.grom.len() != GROM_BYTES {
            return Err(LaunchError::MissingFirmware(FirmwareRole::Grom));
        }
        let extension_ok = firmware
            .extension
            .as_ref()
            .is_some_and(|rom| rom.len() == EXTENSION_SIZE);
        if profile.model.has_extension() && !extension_ok {
            return Err(LaunchError::MissingFirmware(
                FirmwareRole::ExecutiveExtension,
            ));
        }
        let timing = match profile.video {
            VideoStandard::Ntsc => Timing::NTSC,
            VideoStandard::Pal => Timing::PAL,
        };
        Ok(Self {
            profile,
            timing,
            latch: Latch::COLD,
            ram: Ram::COLD,
            stic: Registers::COLD,
            frame: FrameState::COLD,
            gram: [0; GRAM_BYTES],
            psg: [0; 16],
            controllers: [Contacts::RELEASED; 2],
            firmware,
            cartridge,
            reset_vector: true,
            picture: vec![[0; WIDTH]; HEIGHT].into_boxed_slice(),
            cycles: 0,
        })
    }

    /// Machine cycles since power-on.
    #[must_use]
    pub const fn cycles(&self) -> u64 {
        self.cycles
    }

    /// The video chip registers.
    #[must_use]
    pub const fn stic(&self) -> &Registers {
        &self.stic
    }

    /// The position in the frame sequence.
    #[must_use]
    pub const fn frame(&self) -> &FrameState {
        &self.frame
    }

    /// The displayed area in colour numbers. Rows are drawn as the frame
    /// advances; the picture is complete when [`Self::frame`] restarts.
    #[must_use]
    pub fn picture(&self) -> &Picture {
        &self.picture
    }

    /// The board RAMs.
    #[must_use]
    pub const fn ram(&self) -> &Ram {
        &self.ram
    }

    /// Arms the reset address for the next IAB phase.
    pub fn arm_reset(&mut self) {
        self.reset_vector = true;
    }

    /// Request levels for the processor at this cycle.
    #[must_use]
    pub fn lines(&self) -> Lines {
        Lines {
            intrm: self.frame.interrupt,
            intr: false,
            busrq: self.frame.bus_request(),
        }
    }

    /// The processor released the bus: time passes until the STIC ends its
    /// request. Returns the machine cycles that took.
    pub fn grant_bus(&mut self) -> u8 {
        self.frame.grant_bus(&self.timing);
        let mut cycles = 0;
        while self.frame.bus_request() {
            self.advance();
            cycles += 1;
        }
        cycles
    }

    fn window(&self) -> Window {
        self.frame.window(&self.timing)
    }

    fn read(&mut self, address: u16) -> u16 {
        let window = self.window();
        match stic_decode::read(address) {
            Some(Target::Register(index)) => {
                return if window == Window::Registers {
                    self.stic.read(index)
                } else {
                    Registers::closed_read(address)
                };
            }
            Some(Target::Grom(offset)) => {
                return match self.firmware.grom.get(usize::from(offset)) {
                    Some(byte) if window != Window::Display => u16::from(*byte),
                    _ => FLOATING_BUS,
                };
            }
            Some(Target::Gram(offset)) => {
                return match self.gram.get(usize::from(offset)) {
                    Some(byte) if window != Window::Display => u16::from(*byte),
                    _ => FLOATING_BUS,
                };
            }
            // The strobe acts; another device may still drive the bus.
            Some(Target::ModeStrobe) if window == Window::Registers => {
                self.stic.read(MODE_SELECT);
            }
            Some(Target::ModeStrobe) | None => {}
        }
        if let Some(region) = memory::region(address, self.profile.model.has_extension()) {
            return self.read_console(region);
        }
        self.cartridge
            .as_ref()
            .and_then(|cartridge| cartridge.read(address))
            .unwrap_or(FLOATING_BUS)
    }

    fn read_console(&self, region: Region) -> u16 {
        match region {
            Region::ScratchRam(offset) => self.ram.read_scratch(offset),
            // The ports read the controllers whatever the direction bits
            // say, until the sound chip variant models them (ticket C2).
            Region::Psg(psg::PORT_RIGHT) => u16::from(self.controllers[RIGHT].port()),
            Region::Psg(psg::PORT_LEFT) => u16::from(self.controllers[LEFT].port()),
            Region::Psg(offset) => self
                .psg
                .get(usize::from(offset))
                .map_or(FLOATING_BUS, |byte| u16::from(*byte)),
            Region::SystemRam(offset) => self.ram.read_system(offset),
            Region::ExecutiveExtension(offset) => self
                .firmware
                .extension
                .as_ref()
                .and_then(|rom| rom.get(usize::from(offset)))
                .map_or(FLOATING_BUS, |word| word & DECLE_MASK),
            Region::Executive(offset) => self
                .firmware
                .executive
                .get(usize::from(offset))
                .map_or(FLOATING_BUS, |word| word & DECLE_MASK),
        }
    }

    fn write(&mut self, address: u16, data: u16) {
        let window = self.window();
        let low = data.to_le_bytes()[0];
        match stic_decode::write(address) {
            Some(Target::Register(index)) if window == Window::Registers => {
                self.stic.write(index, data);
            }
            Some(Target::Gram(offset)) if window != Window::Display => {
                if let Some(byte) = self.gram.get_mut(usize::from(offset)) {
                    *byte = low;
                }
            }
            _ => {}
        }
        match memory::region(address, self.profile.model.has_extension()) {
            Some(Region::ScratchRam(offset)) => self.ram.write_scratch(offset, data),
            Some(Region::Psg(offset)) => {
                let index = usize::from(offset);
                if let (Some(byte), Some(mask)) =
                    (self.psg.get_mut(index), psg::STORED_BITS.get(index))
                {
                    *byte = low & mask;
                }
            }
            Some(Region::SystemRam(offset)) => self.ram.write_system(offset, data),
            Some(Region::ExecutiveExtension(_) | Region::Executive(_)) | None => {}
        }
        if let Some(cartridge) = &mut self.cartridge {
            cartridge.write(address, data);
        }
    }

    /// One machine cycle of frame time, with the background copy when the
    /// STIC asks for it (`top-stic` notes 1 and 4).
    fn advance(&mut self) {
        self.cycles = self.cycles.wrapping_add(1);
        match self.frame.tick(&self.timing, &mut self.stic) {
            Tick::Idle | Tick::FrameStart { shown: true } => {}
            Tick::FrameStart { shown: false } => picture::blank(&self.stic, &mut self.picture),
            Tick::CopyRow(row) => {
                let start = u16::from(row) * COLUMNS_PER_ROW;
                for (word, offset) in self.frame.row_buffer.iter_mut().zip(start..) {
                    *word = self.ram.read_system(offset);
                }
                let graphics = Graphics {
                    grom: &self.firmware.grom,
                    gram: &self.gram,
                };
                self.frame
                    .draw_row(&mut self.stic, graphics, &mut self.picture);
            }
        }
    }
}

impl Bus for Board {
    fn cycle(&mut self, phase: Phase, driven: u16) -> u16 {
        let value = match self.latch.begin(phase, driven) {
            Access::None => self.latch.data,
            Access::Read(address) => {
                let value = self.read(address);
                self.latch.finish(value);
                value
            }
            Access::Write { address, data } => {
                self.write(address, data);
                data
            }
            Access::Vector => {
                let value = if self.reset_vector {
                    RESET_ADDRESS
                } else {
                    INTERRUPT_ADDRESS
                };
                if !core::mem::take(&mut self.reset_vector) {
                    self.frame.acknowledge_interrupt();
                }
                self.latch.finish(value);
                value
            }
        };
        self.advance();
        value
    }
}
