// SPDX-License-Identifier: MPL-2.0
//! Everything on the bus except the processor (lib.rs wiring notes).

use alloc::{boxed::Box, vec};

use top_audio::PsgMixer;
use top_ay::{AyChip, AySnapshot, AyVariant};
use top_cp1610::{Bus, Lines, Phase};
use top_intv::{
    bus::{Access, Latch},
    controller::{self, Contacts},
    ecs::{EcsInput, Region as EcsRegion},
    memory::{
        self, DECLE_MASK, EXECUTIVE_SIZE, EXTENSION_SIZE, FLOATING_BUS, INTERRUPT_ADDRESS,
        RESET_ADDRESS, Ram, Region,
    },
    open_firmware,
    profile::{
        BoardProfile, CRYSTAL_PER_CYCLE, CRYSTAL_PER_PSG_CLOCK, FirmwareRole, LaunchError, Model,
        VideoStandard, identities,
    },
    psg,
};
use top_state::{Pod, StateError};
use top_stic::{
    COLUMNS, GRAM_BYTES, GROM_BYTES,
    compose::{Graphics, WIDTH},
    decode::{self as stic_decode, Target},
    picture::{self, HEIGHT, Picture},
    registers::{BORDER_COLOUR, MODE_SELECT, Registers},
    sequencer::{FrameState, Tick},
    timing::{Timing, Window},
};

use crate::{
    Cartridge,
    ecs::EcsUnit,
    output::{BoardSink, LineKind, RasterLine, Sound, line_kind},
    voice::{Voice, VoiceScalars},
};

/// Sound chip input clocks in a machine cycle.
const SOUND_CLOCKS: u64 = CRYSTAL_PER_CYCLE / CRYSTAL_PER_PSG_CLOCK;

/// The firmware images of a launch. Never part of a saved state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Firmware {
    /// 4096 words.
    pub executive: Box<[u16]>,
    /// 2048 bytes.
    pub grom: Box<[u8]>,
    /// 256 words, on boards that carry the extension ROM.
    pub extension: Option<Box<[u16]>>,
    /// Three 4096-word ECS segments in $2000, $7000, $E000 order.
    pub ecs_rom: Option<Box<[u16]>>,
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
            ecs_rom: profile
                .ecs
                .then(|| crate::ecs::rom_from_images(images))
                .transpose()?,
        })
    }

    /// The boot firmware of this project (`top_intv::open_firmware`), with
    /// the console's own graphics ROM if there is one. The extension ROM of
    /// an Intellivision II stays empty, because the stub does not use it.
    #[must_use]
    pub fn open(model: Model, grom: Option<Box<[u8]>>) -> Self {
        Self {
            executive: open_firmware::EXECUTIVE.as_slice().into(),
            grom: grom.unwrap_or_else(|| open_firmware::GROM.as_slice().into()),
            extension: model
                .has_extension()
                .then(|| [0_u16; EXTENSION_SIZE].as_slice().into()),
            ecs_rom: None,
        }
    }

    /// Whether an open image is in a socket.
    #[must_use]
    pub fn is_open(&self) -> bool {
        *self.executive == open_firmware::EXECUTIVE || *self.grom == open_firmware::GROM
    }
}

const COLUMNS_PER_ROW: u16 = 20;
const _: () = assert!(COLUMNS_PER_ROW as usize == COLUMNS);

/// Index of the left hand controller in [`Board::controllers`].
pub const LEFT: usize = 0;
/// Index of the right hand controller in [`Board::controllers`].
pub const RIGHT: usize = 1;

/// The memories and latches of the board itself.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub(crate) struct BoardScalars {
    /// Machine cycles since power-on.
    #[id(1)]
    pub(crate) cycles: u64,
    #[id(2)]
    ram: Ram,
    #[id(3)]
    pub(crate) gram: [u8; GRAM_BYTES],
    #[id(4)]
    latch: Latch,
    /// The next IAB phase answers with the reset address.
    #[id(5)]
    pub(crate) reset_vector: bool,
}

/// Optional hardware attached to the cartridge pass-through bus at launch.
#[derive(Default)]
pub struct Units {
    /// Cartridge plugged into the slot (or into the pass-through unit).
    pub cartridge: Option<Cartridge>,
    /// 2048-byte resident speech ROM, required when `BoardProfile::voice` is set.
    pub speech_rom: Option<Box<[u8]>>,
}

/// The board: latch, memories, video registers, controllers, firmware,
/// pass-through peripherals and cartridge.
pub struct Board {
    profile: BoardProfile,
    timing: Timing,
    latch: Latch,
    ram: Ram,
    stic: Registers,
    frame: FrameState,
    gram: [u8; GRAM_BYTES],
    sound: AyChip,
    mixer: Sound,
    /// Closed contacts of the two hand controllers.
    pub controllers: [Contacts; 2],
    firmware: Firmware,
    ecs: Option<EcsUnit>,
    voice: Option<Voice>,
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
    /// Assembles a board at power-on without pass-through peripherals.
    ///
    /// # Errors
    /// Refuses a profile that cannot run yet and firmware of the wrong size.
    pub fn new(
        profile: BoardProfile,
        firmware: Firmware,
        cartridge: Option<Cartridge>,
    ) -> Result<Self, LaunchError> {
        Self::new_with_units(
            profile,
            firmware,
            Units {
                cartridge,
                speech_rom: None,
            },
        )
    }

    /// Assembles a board at power-on with optional pass-through peripherals.
    ///
    /// # Errors
    /// Refuses a profile that cannot run yet and firmware of the wrong size.
    pub fn new_with_units(
        profile: BoardProfile,
        firmware: Firmware,
        units: Units,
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
        let ecs = profile
            .ecs
            .then(|| EcsUnit::new(firmware.ecs_rom.as_deref()))
            .transpose()?;
        let voice = if profile.voice {
            let rom = units
                .speech_rom
                .ok_or(LaunchError::MissingFirmware(FirmwareRole::SpeechRom))?;
            Some(Voice::new(rom, profile.video)?)
        } else {
            None
        };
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
            sound: AyChip::cold(AyVariant::Ay38914),
            mixer: Sound::COLD,
            controllers: [Contacts::RELEASED; 2],
            firmware,
            ecs,
            voice,
            cartridge: units.cartridge,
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

    /// The constants of the frame sequence.
    #[must_use]
    pub const fn timing(&self) -> &Timing {
        &self.timing
    }

    /// The character memories.
    #[must_use]
    pub fn graphics(&self) -> Graphics<'_> {
        Graphics {
            grom: &self.firmware.grom,
            gram: &self.gram,
        }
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

    /// The sound chip.
    #[must_use]
    pub const fn sound(&self) -> &AyChip {
        &self.sound
    }

    /// The second sound chip, present when the ECS is attached.
    #[must_use]
    pub fn ecs_sound(&self) -> Option<&AyChip> {
        self.ecs.as_ref().map(|ecs| &ecs.sound)
    }

    /// The 2 KiB ECS RAM when the ECS is attached.
    #[must_use]
    pub fn ecs_ram(&self) -> Option<&[u8]> {
        self.ecs.as_ref().map(|ecs| ecs.ram.bytes())
    }

    pub(crate) const fn ecs(&self) -> Option<&EcsUnit> {
        self.ecs.as_ref()
    }

    pub(crate) const fn ecs_mut(&mut self) -> Option<&mut EcsUnit> {
        self.ecs.as_mut()
    }

    /// Attachment and held keys on the optional ECS.
    #[must_use]
    pub fn ecs_input(&self) -> Option<(EcsInput, u64)> {
        let unit = &self.ecs.as_ref()?.unit;
        Some((unit.input, unit.keys))
    }

    /// Closed contacts by host port, console first, then ECS in controller mode.
    #[must_use]
    pub fn controller(&self, port: usize) -> Option<Contacts> {
        if port < 2 {
            self.controllers.as_slice().get(port).copied()
        } else {
            let unit = &self.ecs.as_ref()?.unit;
            (unit.input == EcsInput::Controllers)
                .then_some(&unit.controllers[..])?
                .get(port - 2)
                .copied()
        }
    }

    pub(crate) fn controller_mut(&mut self, port: usize) -> Option<&mut Contacts> {
        if port < 2 {
            self.controllers.get_mut(port)
        } else {
            let unit = &mut self.ecs.as_mut()?.unit;
            (unit.input == EcsInput::Controllers)
                .then_some(&mut unit.controllers[..])?
                .get_mut(port - 2)
        }
    }

    /// The attached Intellivoice unit, if any.
    #[must_use]
    pub const fn voice(&self) -> Option<&Voice> {
        self.voice.as_ref()
    }

    /// The address latch and the last bus cycle.
    pub(crate) const fn latch(&self) -> &Latch {
        &self.latch
    }

    /// The word a device holds at `address`, without the effects of a read
    /// and whether or not the access windows of the STIC are open. An address
    /// nobody answers has the floating bus.
    #[must_use]
    pub fn peek(&self, address: u16) -> u16 {
        let byte = |bytes: &[u8], offset: u16| {
            bytes
                .get(usize::from(offset))
                .map_or(FLOATING_BUS, |byte| u16::from(*byte))
        };
        match stic_decode::read(address) {
            Some(Target::Register(index)) => return self.stic.peek(index),
            Some(Target::Grom(offset)) => return byte(&self.firmware.grom, offset),
            Some(Target::Gram(offset)) => return byte(&self.gram, offset),
            Some(Target::ModeStrobe) | None => {}
        }
        match self.region(address) {
            // A copy, because a read moves the select latch of the chip.
            Some(Region::Psg(offset)) => read_sound(
                &mut { self.sound },
                controller::pins(self.controllers),
                offset,
            ),
            Some(region) => self.read_memory(region),
            None => self
                .voice
                .as_ref()
                .and_then(|voice| voice.read(address))
                .or_else(|| {
                    self.ecs
                        .as_ref()?
                        .peek(address, self.firmware.ecs_rom.as_deref())
                })
                .unwrap_or_else(|| self.read_cartridge(address)),
        }
    }

    /// Position in the cartridge image of the word that answers at `address`
    /// now. `None` where the image does not answer.
    #[must_use]
    pub fn cartridge_offset(&self, address: u16) -> Option<usize> {
        if stic_decode::read(address).is_some_and(|target| target != Target::ModeStrobe)
            || self.region(address).is_some()
            || self.ecs_region(address).is_some()
            || self
                .voice
                .as_ref()
                .is_some_and(|voice| voice.read(address).is_some())
        {
            return None;
        }
        self.cartridge.as_ref()?.image_offset(address)
    }

    /// Bit width of writable CPU RAM at `address` (scratch, system, ECS, or
    /// cartridge/JLP RAM). Excludes STIC registers, GRAM, GROM, PSG,
    /// Intellivoice, Executive/ECS/cartridge ROM and unmapped addresses.
    #[must_use]
    pub fn ram_width(&self, address: u16) -> Option<u8> {
        if matches!(
            stic_decode::read(address),
            Some(Target::Register(_) | Target::Grom(_) | Target::Gram(_))
        ) {
            return None;
        }
        if let Some(region) = self.region(address) {
            return match region {
                Region::ScratchRam(_) => Some(8),
                Region::SystemRam(_) => Some(16),
                Region::Psg(_) | Region::ExecutiveExtension(_) | Region::Executive(_) => None,
            };
        }
        if self
            .voice
            .as_ref()
            .is_some_and(|voice| voice.read(address).is_some())
        {
            return None;
        }
        if let Some(region) = self.ecs_region(address) {
            return matches!(region, EcsRegion::Ram(_)).then_some(8);
        }
        self.cartridge
            .as_ref()
            .and_then(|cartridge| cartridge.ram_width(address))
    }

    /// Whether [`Self::poke`] stores at `address`.
    pub(crate) fn is_ram(&self, address: u16) -> bool {
        match stic_decode::read(address) {
            Some(Target::Gram(_)) => return true,
            Some(Target::Register(_) | Target::Grom(_)) => return false,
            Some(Target::ModeStrobe) | None => {}
        }
        if let Some(region) = self.region(address) {
            return matches!(region, Region::ScratchRam(_) | Region::SystemRam(_));
        }
        if let Some(region) = self.ecs_region(address) {
            return matches!(region, EcsRegion::Ram(_));
        }
        if self
            .voice
            .as_ref()
            .is_some_and(|voice| voice.read(address).is_some())
        {
            return false;
        }
        self.cartridge
            .as_ref()
            .is_some_and(|cartridge| cartridge.is_ram(address))
    }

    /// Stores a word in RAM without a bus access. Other addresses keep what
    /// they have.
    pub(crate) fn poke(&mut self, address: u16, data: u16) {
        if !self.is_ram(address) {
            return;
        }
        if let Some(Target::Gram(offset)) = stic_decode::read(address) {
            if let Some(byte) = self.gram.get_mut(usize::from(offset)) {
                *byte = data.to_le_bytes()[0];
            }
            return;
        }
        match self.region(address) {
            Some(Region::ScratchRam(offset)) => self.ram.write_scratch(offset, data),
            Some(Region::SystemRam(offset)) => self.ram.write_system(offset, data),
            Some(_) => {}
            None => {
                if let Some(ecs) = &mut self.ecs
                    && let Some(EcsRegion::Ram(offset)) = ecs.unit.region(address)
                {
                    ecs.store(offset, data.to_le_bytes()[0]);
                } else if let Some(cartridge) = &mut self.cartridge {
                    cartridge.store(address, data);
                }
            }
        }
    }

    pub(crate) const fn mixer(&self) -> PsgMixer {
        self.mixer.mixer()
    }

    /// Board model and television standard.
    #[must_use]
    pub const fn profile(&self) -> BoardProfile {
        self.profile
    }

    /// The images in the firmware sockets.
    #[must_use]
    pub const fn firmware(&self) -> &Firmware {
        &self.firmware
    }

    /// The plugged-in cartridge, if any.
    #[must_use]
    pub const fn cartridge(&self) -> Option<&Cartridge> {
        self.cartridge.as_ref()
    }

    pub(crate) const fn cartridge_mut(&mut self) -> Option<&mut Cartridge> {
        self.cartridge.as_mut()
    }

    pub(crate) const fn scalars(&self) -> BoardScalars {
        BoardScalars {
            cycles: self.cycles,
            ram: self.ram,
            gram: self.gram,
            latch: self.latch,
            reset_vector: self.reset_vector,
        }
    }

    /// Takes over a validated state. The picture is output of the past and
    /// keeps what it shows.
    pub(crate) fn restore(
        &mut self,
        own: &BoardScalars,
        stic: &Registers,
        frame: &FrameState,
        sound: &AySnapshot,
        mixer: PsgMixer,
        voice: Option<VoiceScalars>,
    ) -> Result<(), StateError> {
        self.sound.restore(sound)?;
        let video = self.profile.video;
        self.mixer = Sound::new(mixer, video.ticks_per_second());
        self.cycles = own.cycles;
        self.ram = own.ram;
        self.gram = own.gram;
        self.latch = own.latch;
        self.reset_vector = own.reset_vector;
        self.stic = *stic;
        self.frame = *frame;
        if let (Some(unit), Some(scalars)) = (&mut self.voice, voice) {
            unit.restore(scalars, own.cycles * video.ticks_per_cycle());
        }
        Ok(())
    }

    /// Arms the reset address for the next IAB phase and resets volatile JLP
    /// cartridge registers while keeping non-volatile flash intact.
    pub fn arm_reset(&mut self) {
        self.reset_vector = true;
        if let Some(ecs) = &mut self.ecs {
            ecs.unit.reset();
        }
        if let Some(cartridge) = &mut self.cartridge {
            cartridge.reset();
        }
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
                return match self.gram.as_slice().get(usize::from(offset)) {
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
        match self.region(address) {
            Some(Region::Psg(offset)) => {
                read_sound(&mut self.sound, controller::pins(self.controllers), offset)
            }
            Some(region) => self.read_memory(region),
            None => self
                .voice
                .as_ref()
                .and_then(|voice| voice.read(address))
                .or_else(|| {
                    self.ecs
                        .as_mut()?
                        .read(address, self.firmware.ecs_rom.as_deref())
                })
                .unwrap_or_else(|| self.bus_read_cartridge(address)),
        }
    }

    const fn region(&self, address: u16) -> Option<Region> {
        memory::region(address, self.profile.model.has_extension())
    }

    fn ecs_region(&self, address: u16) -> Option<EcsRegion> {
        self.ecs.as_ref()?.unit.region(address)
    }

    fn read_cartridge(&self, address: u16) -> u16 {
        self.cartridge
            .as_ref()
            .and_then(|cartridge| cartridge.read(address))
            .unwrap_or(FLOATING_BUS)
    }

    fn bus_read_cartridge(&mut self, address: u16) -> u16 {
        self.cartridge
            .as_mut()
            .and_then(|cartridge| cartridge.bus_read(address))
            .unwrap_or(FLOATING_BUS)
    }

    /// What a memory of the console holds. The sound chip is not one.
    fn read_memory(&self, region: Region) -> u16 {
        match region {
            Region::ScratchRam(offset) => self.ram.read_scratch(offset),
            Region::Psg(_) => FLOATING_BUS,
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
                if let Some(register) = psg::REGISTER_ORDER.as_slice().get(usize::from(offset)) {
                    self.sound.write_register(*register, low);
                }
            }
            Some(Region::SystemRam(offset)) => self.ram.write_system(offset, data),
            Some(Region::ExecutiveExtension(_) | Region::Executive(_)) | None => {}
        }
        if let Some(ecs) = &mut self.ecs {
            ecs.write(address, data);
        }
        if let Some(voice) = &mut self.voice {
            voice.write(address, data);
        }
        if let Some(cartridge) = &mut self.cartridge {
            cartridge.write(address, data);
        }
    }

    /// Moves the sound chip, the Intellivoice and the STIC to the start of the
    /// next machine cycle, with the background copy when the STIC asks for it
    /// (`top-stic` notes 1 and 4). This is step 1 of the next cycle
    /// (ADR-0050 §4). The output of the cycle that ends goes to `output`.
    fn advance(&mut self, output: &mut impl BoardSink) {
        self.end_line(output);
        self.cycles = self.cycles.wrapping_add(1);
        let video = self.profile.video;
        let tick = self.cycles * video.ticks_per_cycle();
        let rate = video.ticks_per_second();
        // The AY holds throughout a cycle. The speech converter can change
        // between its ends, so split the mix at that crystal's edge.
        // The mixer divides by three. With the ECS fitted average both
        // held channel sums first, including across speech edges (U-4316).
        let mut mix = self.sound.output().mix;
        if let Some(ecs) = &mut self.ecs {
            mix = u32::midpoint(mix, ecs.sound.output().mix);
            ecs.sound.tick_clock(SOUND_CLOCKS);
        }
        let delta = if let Some(voice) = &mut self.voice {
            if let Some((edge, previous)) = voice.advance_to(tick) {
                self.mixer.hold_until(edge, mix, previous, rate, output);
            }
            voice.output_delta()
        } else {
            0
        };
        self.mixer.hold_until(tick, mix, delta, rate, output);
        self.sound.tick_clock(SOUND_CLOCKS);
        match self.frame.tick(&self.timing, &mut self.stic) {
            Tick::Idle | Tick::FrameStart { .. } => {}
            Tick::DrawRow { copy } => {
                if let Some(row) = copy {
                    let start = u16::from(row) * COLUMNS_PER_ROW;
                    for (word, offset) in self.frame.row_buffer.iter_mut().zip(start..) {
                        *word = self.ram.read_system(offset);
                    }
                }
                let graphics = Graphics {
                    grom: &self.firmware.grom,
                    gram: &self.gram,
                };
                let lines = self
                    .frame
                    .draw_row(&mut self.stic, graphics, &mut self.picture);
                for line in lines {
                    self.emit_active(line, output);
                }
            }
        }
    }

    fn border(&self) -> u8 {
        self.stic.raw[usize::from(BORDER_COLOUR)].to_le_bytes()[0]
    }

    /// Delivers the line that ends with this cycle, unless a card row
    /// delivers it (lib.rs note 9).
    fn end_line(&mut self, output: &mut impl BoardSink) {
        let line_cycles = u32::from(self.timing.cycles_per_line);
        if self.frame.cycle % line_cycles != line_cycles - 1 {
            return;
        }
        let Ok(line) = u16::try_from(self.frame.cycle / line_cycles) else {
            return;
        };
        match line_kind(line, self.timing.lines) {
            LineKind::Active(line) if !self.frame.enabled => {
                let line = usize::from(line);
                picture::blank(&self.stic, &mut self.picture[line..=line]);
                self.emit_active(line, output);
            }
            LineKind::Border => output.line(RasterLine {
                cycle: self.cycles + 1 - u64::from(line_cycles),
                shown: None,
                border: self.border(),
            }),
            LineKind::Active(_) | LineKind::Blank => {}
        }
    }

    /// Delivers a line of the displayed area. The last one ends with the
    /// frame.
    fn emit_active(&self, line: usize, output: &mut impl BoardSink) {
        let line_cycles = u64::from(self.timing.cycles_per_line);
        let frame = self.cycles - u64::from(self.frame.cycle);
        let first = u64::from(self.timing.cycles_per_frame()) - HEIGHT as u64 * line_cycles;
        output.line(RasterLine {
            cycle: frame + first + line as u64 * line_cycles,
            shown: Some(&self.picture[line]),
            border: self.border(),
        });
    }

    /// One bus cycle of the processor.
    pub(crate) fn phase(&mut self, phase: Phase, driven: u16, output: &mut impl BoardSink) -> u16 {
        if phase == Phase::Intak {
            self.frame.acknowledge_interrupt();
        }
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
                self.reset_vector = false;
                self.latch.finish(value);
                value
            }
        };
        self.advance(output);
        value
    }
}

/// Reads a sound chip register with the board's current pin levels.
pub(crate) fn read_sound(sound: &mut AyChip, [a, b]: [u8; 2], offset: u16) -> u16 {
    let Some(register) = psg::REGISTER_ORDER.as_slice().get(usize::from(offset)) else {
        return FLOATING_BUS;
    };
    sound.write_select(*register);
    sound
        .read_data_with_ports(a, b)
        .map_or(FLOATING_BUS, u16::from)
}

/// The board with somewhere to put its output, as the processor drives it.
pub(crate) struct Wired<'a, S> {
    pub(crate) board: &'a mut Board,
    pub(crate) output: &'a mut S,
}

impl<S: BoardSink> Bus for Wired<'_, S> {
    fn bus_granted(&mut self) {
        self.board.bus_granted();
    }

    fn cycle(&mut self, phase: Phase, driven: u16) -> u16 {
        self.board.phase(phase, driven, self.output)
    }
}

impl Bus for Board {
    fn bus_granted(&mut self) {
        self.frame.grant_bus(&self.timing);
    }

    fn cycle(&mut self, phase: Phase, driven: u16) -> u16 {
        self.phase(phase, driven, &mut ())
    }
}
