// SPDX-License-Identifier: MPL-2.0
//! Bus half of the `ColecoVision` assembly: every unit except the processor.
//!
//! See the crate header for what is written and what is not, and the board
//! specification in `top-coleco/src/lib.rs`.

extern crate alloc;

use alloc::sync::Arc;
use core::num::NonZeroU32;

use top_audio::{PsgAyMix, PsgMixer};
use top_ay::{AyChip, AyOutput, AySnapshot, AyVariant};
use top_coleco::{
    cart::{Access, Cartridge, CartridgeError, Eeprom},
    controller::{ControllerBay, Pin9Edge},
    io::{self, ControllerMode, ControllerPort, PortRead, PortWrite},
    memory::{self, Memory, Region},
    profile::{BoardProfile, LaunchError, VideoStandard},
    sgm::{SgmState, SgmWrite, SuperGameModule},
    timing,
};
use top_psg::{Psg, PsgConfig, PsgState, Variant};
use top_state::{MemBlock, MemId, Stateful, file::PowerOn};
use top_time::DomainId;
use top_vdp::ti::{self, PortAccess, TiPart, TiVdp};
use top_z80::{Silicon, Z80Config};

use crate::{debug::Storage, output::BoardSink};

/// Bus master index of the Z80A.
pub const CPU: u8 = 0;

/// Instance paths of ADR-0045 §3.
pub(crate) const BOARD_PATH: [u8; 4] = [0; 4];
pub(crate) const VIDEO_PATH: [u8; 4] = [2, 0, 0, 0];
pub(crate) const MODULE_PATH: [u8; 4] = [5, 1, 0, 0];
const RAM: MemId = MemId {
    path: BOARD_PATH,
    key: 1,
};
pub(crate) const EEPROM_PATH: [u8; 4] = [4, 1, 0, 0];
const EEPROM: MemId = MemId {
    path: EEPROM_PATH,
    key: 1,
};
const MODULE_RAM: MemId = MemId {
    path: MODULE_PATH,
    key: 1,
};

const VIDEO_INPUT: NonZeroU32 = NonZeroU32::new(timing::VIDEO_INPUT_TICKS).unwrap();
const AY_TICKS: u64 = timing::AY_INPUT_TICKS as u64;
// `Psg` divides the shared grid itself; both sides must mean the same clock.
const _: () = assert!(top_psg::MASTER_TICKS_PER_INPUT == timing::PSG_INPUT_TICKS as u64);

/// Time D7 of a connector stays high after a firing edge: 500 us rounded to
/// a tick (`single-source`, U-4009).
pub const ONE_SHOT_TICKS: u64 = 80_540;

/// Length of the interrupt pulse of a firing edge: 11 us rounded to a tick
/// (`single-source`, U-4009).
pub const INT_PULSE_TICKS: u64 = 1_772;

/// What the processor samples when nothing drives the data bus (note 4).
const UNDRIVEN: u8 = 0xff;

/// Processor configuration of this board: NMOS Z80A at a third of the video
/// input, on the shared 161,079,525 Hz grid.
pub const CPU_CONFIG: Z80Config = Z80Config {
    master: CPU,
    domain: DomainId::Md,
    period: NonZeroU32::new(timing::CPU_TICKS).unwrap(),
    silicon: Silicon::Nmos,
    private_ram_halt: false,
};

pub(crate) const SOUND_CONFIG: PsgConfig = PsgConfig {
    variant: Variant::Sn76489A,
};

// Every AY edge is also a PSG input edge (ADR-0045 §2).
const _: () = assert!(AY_TICKS == 2 * top_psg::MASTER_TICKS_PER_INPUT);

// One full AY channel has the peak of one PSG channel (U-4002).
pub(crate) const fn sound_mix(module: bool) -> PsgAyMix {
    if module {
        PsgAyMix {
            psg: 1000,
            ay: 1000,
        }
    } else {
        PsgAyMix::PSG_ONLY
    }
}

fn dots(output: &mut impl BoardSink) -> impl FnMut(ti::Event) {
    |ti::Event::Video(sample)| output.dot(sample)
}

/// Unit on the expansion connector.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Expansion {
    #[default]
    None,
    SuperGameModule,
    /// Selects the external audio and video inputs. Power through
    /// [`crate::em1::ExpansionModule1`], which supplies the other board.
    Module1,
}

/// Cold configuration after profile, firmware and content selection.
#[derive(Clone, Copy, Debug, Default)]
pub struct Config {
    pub profile: BoardProfile,
    pub controllers: ControllerBay,
    pub expansion: Expansion,
    pub power: PowerOn,
}

/// The console without its processor.
pub struct Board {
    profile: BoardProfile,
    memory: Memory,
    cartridge: Cartridge,
    pub(crate) eeprom: Option<Eeprom>,
    bay: ControllerBay,
    mode: ControllerMode,
    module: Option<SuperGameModule>,
    vdp: TiVdp,
    psg: Psg,
    /// Sound since the last frame of the 48 kHz grid.
    mixer: PsgMixer,
    ay: Option<AyChip>,
    /// Tick of the last firing edge on each connector. Both pulse lengths
    /// count from it.
    fired: [Option<u64>; 2],
}

/// Everything of the board that a state saves, apart from memory blocks.
#[derive(Clone, Copy)]
pub(crate) struct Latches {
    pub(crate) mode: ControllerMode,
    pub(crate) fired: [Option<u64>; 2],
    pub(crate) video: ti::Scalars,
    pub(crate) sound: PsgState,
    pub(crate) mixer: PsgMixer,
    pub(crate) bay: ControllerBay,
}

impl Board {
    /// Power the console on at tick zero.
    ///
    /// # Errors
    ///
    /// Refuses missing or wrong-sized firmware and a missing external board.
    pub fn new(
        config: Config,
        firmware: Option<Arc<[u8]>>,
        cartridge: Cartridge,
    ) -> Result<Self, LaunchError> {
        if config.expansion == Expansion::Module1 {
            return Err(LaunchError::MissingExpansionUnit);
        }
        Self::assemble(config, firmware, cartridge)
    }

    pub(crate) fn assemble(
        config: Config,
        firmware: Option<Arc<[u8]>>,
        cartridge: Cartridge,
    ) -> Result<Self, LaunchError> {
        let memory = Memory::new(firmware, config.power, RAM)?;
        let vdp = TiVdp::with_block_path(Self::video_config(config.profile), VIDEO_PATH);
        let (module, ay) = match config.expansion {
            Expansion::None | Expansion::Module1 => (None, None),
            Expansion::SuperGameModule => (
                Some(SuperGameModule::new(config.power, MODULE_RAM)),
                Some(AyChip::cold(AyVariant::Ay38910)),
            ),
        };
        Ok(Self {
            profile: config.profile,
            memory,
            eeprom: cartridge.eeprom().map(|part| Eeprom::new(part, EEPROM)),
            cartridge,
            bay: config.controllers,
            mode: ControllerMode::default(),
            module,
            vdp,
            psg: Psg::power_on(SOUND_CONFIG),
            mixer: PsgMixer::SILENT,
            ay,
            fired: [None; 2],
        })
    }

    #[must_use]
    pub const fn profile(&self) -> BoardProfile {
        self.profile
    }

    #[must_use]
    pub const fn memory(&self) -> &Memory {
        &self.memory
    }

    #[must_use]
    pub const fn cartridge(&self) -> &Cartridge {
        &self.cartridge
    }

    /// Completed page writes only, including the image imported at power-on.
    #[must_use]
    pub fn eeprom_bytes(&self) -> Option<&[u8]> {
        self.eeprom.as_ref().map(|chip| chip.memory.bytes())
    }

    pub(crate) fn import_eeprom(&mut self, bytes: &[u8]) -> Result<(), CartridgeError> {
        let expected = self.eeprom_bytes().map_or(0, <[u8]>::len);
        if let Some(chip) = &mut self.eeprom
            && bytes.len() == expected
        {
            let written = chip.memory.write(0, bytes);
            debug_assert!(written);
            return Ok(());
        }
        Err(CartridgeError::SaveSize {
            actual: bytes.len(),
            expected,
        })
    }

    /// Level on the cartridge data wire after both drivers.
    #[must_use]
    pub(crate) fn eeprom_line(&self) -> bool {
        self.eeprom.as_ref().is_none_or(|chip| chip.device.sda())
    }

    #[must_use]
    pub const fn controllers(&self) -> ControllerBay {
        self.bay
    }

    /// Controllers, for host input. Report every encoder step that returns
    /// an edge through [`Self::encoder_edge`].
    pub const fn controllers_mut(&mut self) -> &mut ControllerBay {
        &mut self.bay
    }

    #[must_use]
    pub const fn controller_mode(&self) -> ControllerMode {
        self.mode
    }

    #[must_use]
    pub const fn module(&self) -> Option<&SuperGameModule> {
        self.module.as_ref()
    }

    #[must_use]
    pub const fn video(&self) -> &TiVdp {
        &self.vdp
    }

    /// Configuration of the fitted video chip.
    #[must_use]
    pub const fn video_config(profile: BoardProfile) -> ti::Config {
        let part = match profile.video() {
            VideoStandard::Ntsc => TiPart::Tms9928a,
            VideoStandard::Pal => TiPart::Tms9929a,
        };
        ti::Config::new(part, VIDEO_INPUT)
    }

    #[must_use]
    pub const fn sound(&self) -> &Psg {
        &self.psg
    }

    /// Present output of the module's sound chip, if fitted.
    #[must_use]
    pub fn module_sound(&self) -> Option<AyOutput> {
        self.ay.as_ref().map(AyChip::output)
    }

    pub(crate) const fn module_chip(&self) -> Option<&AyChip> {
        self.ay.as_ref()
    }

    pub(crate) fn latches(&self) -> Latches {
        Latches {
            mode: self.mode,
            fired: self.fired,
            video: self.vdp.scalars(),
            sound: *self.psg.state(),
            mixer: self.mixer,
            bay: self.bay,
        }
    }

    /// Install latches a state validated. The module goes separately.
    pub(crate) fn restore_latches(&mut self, saved: &Latches) {
        self.mode = saved.mode;
        self.fired = saved.fired;
        self.vdp.load_scalars(&saved.video);
        self.psg.load_scalars(&saved.sound);
        self.mixer = saved.mixer;
        self.bay = saved.bay;
    }

    pub(crate) fn restore_module(&mut self, state: SgmState, chip: &AySnapshot) {
        if let (Some(module), Some(ay)) = (self.module.as_mut(), self.ay.as_mut()) {
            module.set_state(state);
            ay.restore(chip).expect("validated module sound chip");
        }
    }

    /// The reset signal on the expansion connector went active: the module
    /// maps as after power-on and its sound chip is silent. Its RAM stays
    /// (U-4005).
    pub(crate) fn reset_module(&mut self, tick: u64, output: &mut impl BoardSink) {
        if self.module.is_none() {
            return;
        }
        self.advance_sound(tick, output);
        if let (Some(module), Some(ay)) = (self.module.as_mut(), self.ay.as_mut()) {
            module.set_state(SgmState::POWER_ON);
            ay.reset_hardware();
        }
    }

    /// Store a RAM byte for a debugger. The caller has checked the place.
    pub(crate) fn poke_ram(&mut self, storage: Storage, offset: usize, value: u8) {
        let ram = match storage {
            Storage::Ram => Some(self.memory.ram_mut()),
            Storage::ModuleRam => self.module.as_mut().map(SuperGameModule::ram_mut),
            Storage::Video | Storage::Cartridge => None,
        };
        let written = ram.is_some_and(|ram| ram.set(offset, value));
        debug_assert!(written, "checked RAM offset");
    }

    pub(crate) const fn cartridge_mut(&mut self) -> &mut Cartridge {
        &mut self.cartridge
    }

    pub(crate) fn blocks(&self, f: &mut impl FnMut(&MemBlock)) {
        f(self.memory.ram());
        self.vdp.blocks(&mut *f);
        if let Some(chip) = &self.eeprom {
            f(&chip.memory);
        }
        if let Some(module) = &self.module {
            f(module.ram());
        }
    }

    pub(crate) fn blocks_mut(&mut self, f: &mut impl FnMut(&mut MemBlock)) {
        f(self.memory.ram_mut());
        self.vdp.blocks_mut(&mut *f);
        if let Some(chip) = &mut self.eeprom {
            f(&mut chip.memory);
        }
        if let Some(module) = &mut self.module {
            f(module.ram_mut());
        }
    }

    /// Memory read cycle at an address.
    pub fn read_memory(&mut self, address: u16) -> u8 {
        self.drive_memory(address).unwrap_or(UNDRIVEN)
    }

    /// Byte a device drives for a memory read, if any device answers.
    pub(crate) fn drive_memory(&mut self, address: u16) -> Option<u8> {
        let state = self.module.as_ref().map(SuperGameModule::state);
        match memory::decode(address, state) {
            Region::Firmware(offset) => Some(self.memory.firmware(offset)),
            Region::Ram(offset) => Some(self.memory.read_ram(offset)),
            Region::Expansion(_) => None,
            Region::ModuleRam(address) => {
                self.module.as_ref().map(|module| module.read_ram(address))
            }
            Region::Cartridge(address) => {
                let sda = self.eeprom_line();
                self.cartridge.access(address, Access::Read, sda)
            }
        }
    }

    /// Memory write cycle at an address.
    pub fn write_memory(&mut self, address: u16, value: u8) {
        self.write_memory_at(self.psg.state().reached(), address, value);
    }

    pub(crate) fn write_memory_at(&mut self, tick: u64, address: u16, value: u8) {
        let state = self.module.as_ref().map(SuperGameModule::state);
        match memory::decode(address, state) {
            Region::Firmware(_) | Region::Expansion(_) => {}
            Region::Ram(offset) => self.memory.write_ram(offset, value),
            Region::ModuleRam(address) => {
                if let Some(module) = self.module.as_mut() {
                    module.write_ram(address, value);
                }
            }
            Region::Cartridge(address) => {
                let _ = self.cartridge.access(address, Access::Write(value), true);
                if let (Some(chip), Cartridge::Activision(board)) =
                    (&mut self.eeprom, &self.cartridge)
                {
                    chip.drive(tick, board.state().lines());
                }
            }
        }
    }

    /// Port read cycle at a tick. `output` receives what the
    /// addressed chip produced up to that tick.
    ///
    /// # Errors
    ///
    /// Passes on the video chip's refusal of a tick already passed or an
    /// unrepresentable deadline.
    pub fn read_port(
        &mut self,
        tick: u64,
        port: u8,
        output: &mut impl BoardSink,
    ) -> Result<u8, ti::Error> {
        self.drive_port(tick, port, output)
            .map(|driven| driven.unwrap_or(UNDRIVEN))
    }

    /// Byte a device drives for a port read, if any device answers.
    pub(crate) fn drive_port(
        &mut self,
        tick: u64,
        port: u8,
        output: &mut impl BoardSink,
    ) -> Result<Option<u8>, ti::Error> {
        Ok(match io::decode_read(port) {
            PortRead::Expansion => {
                if self.ay.is_some() && SuperGameModule::reads_sound_chip(port) {
                    self.advance_sound(tick, output);
                    self.ay.as_ref().and_then(AyChip::read_data)
                } else {
                    None
                }
            }
            PortRead::Unconnected => None,
            PortRead::VideoData => self.vdp.access(tick, PortAccess::ReadData, dots(output))?,
            PortRead::VideoStatus => self
                .vdp
                .access(tick, PortAccess::ReadStatus, dots(output))?,
            PortRead::Controller(connector) => {
                let lines = self.bay.lines(connector, self.mode);
                let pulse = self.fired[connector.index()]
                    .is_some_and(|fired| tick < fired.saturating_add(ONE_SHOT_TICKS));
                Some(lines.byte(pulse))
            }
        })
    }

    /// Port write cycle at a tick. `output` receives what the
    /// addressed chip produced up to that tick.
    ///
    /// # Errors
    ///
    /// Passes on the video chip's refusal of a tick already passed or an
    /// unrepresentable deadline.
    pub fn write_port(
        &mut self,
        tick: u64,
        port: u8,
        value: u8,
        output: &mut impl BoardSink,
    ) -> Result<(), ti::Error> {
        match io::decode_write(port) {
            PortWrite::Expansion => {
                let request = self
                    .module
                    .as_mut()
                    .and_then(|module| module.write_port(port, value));
                match request {
                    Some(SgmWrite::AySelect(byte)) => {
                        self.advance_sound(tick, output);
                        if let Some(chip) = self.ay.as_mut() {
                            chip.write_select(byte);
                        }
                    }
                    Some(SgmWrite::AyData(byte)) => {
                        self.advance_sound(tick, output);
                        if let Some(chip) = self.ay.as_mut() {
                            chip.write_data(byte);
                        }
                    }
                    Some(SgmWrite::Mapping) | None => {}
                }
            }
            PortWrite::KeypadStrobe => self.mode = ControllerMode::Keypad,
            PortWrite::JoystickStrobe => self.mode = ControllerMode::Joystick,
            PortWrite::VideoData => {
                self.vdp
                    .access(tick, PortAccess::WriteData(value), dots(output))?;
            }
            PortWrite::VideoControl => {
                self.vdp
                    .access(tick, PortAccess::WriteControl(value), dots(output))?;
            }
            PortWrite::Sound => {
                self.advance_sound(tick, output);
                self.psg.write(value);
            }
        }
        Ok(())
    }

    /// Run the video chip through a tick, before the processor samples its
    /// interrupt inputs or at the end of a field.
    ///
    /// # Errors
    ///
    /// Passes on the video chip's refusal of a tick already passed or an
    /// unrepresentable deadline.
    pub fn advance_video(
        &mut self,
        tick: u64,
        output: &mut impl BoardSink,
    ) -> Result<(), ti::Error> {
        self.vdp.advance_through(tick, dots(output))
    }

    /// Integrate both chips before advancing them at each input edge.
    /// A frame ending at the write tick contains the old level (note 9).
    pub fn advance_sound(&mut self, tick: u64, output: &mut impl BoardSink) {
        let hz = timing::TICKS_PER_SECOND;
        let mix = sound_mix(self.ay.is_some());
        while self.mixer.at() < tick {
            let sample = self.mixer.next_tick(hz);
            let at = self.mixer.at();
            let elapsed = (sample.min(tick) - at).min(self.psg.ticks_until_input());
            let end = at + elapsed;
            let ay = self.ay.as_ref().map_or(0, |chip| chip.output().mix);
            self.mixer
                .hold_until(end, mix.levels(self.psg.output_milli(), ay));
            self.psg.advance_master_ticks(elapsed);
            if let Some(chip) = &mut self.ay
                && end / AY_TICKS != at / AY_TICKS
            {
                chip.tick_clock(1);
            }
            if end == sample {
                output.frame(
                    self.mixer.index(),
                    self.mixer.sample_with_full_scale(hz, mix.level_limit()),
                );
            }
        }
    }

    /// Level of the processor's non-maskable interrupt input (crate note 2).
    #[must_use]
    pub const fn nmi_asserted(&self) -> bool {
        self.vdp.irq_asserted()
    }

    /// Level of the processor's maskable interrupt input at a tick (crate
    /// note 3).
    #[must_use]
    pub const fn int_asserted(&self, tick: u64) -> bool {
        match self.int_release() {
            Some(release) => tick < release,
            None => false,
        }
    }

    /// Tick at which the last interrupt pulse ends, if one ever started.
    #[must_use]
    pub const fn int_release(&self) -> Option<u64> {
        int_release(self.fired)
    }

    /// Tick of the last firing edge on a connector.
    pub(crate) const fn fired(&self, connector: ControllerPort) -> Option<u64> {
        self.fired[connector.index()]
    }

    /// Turn the encoder on one connector by one quadrature step at a tick.
    /// A connector whose unit has no encoder ignores it.
    pub const fn turn(&mut self, connector: ControllerPort, forward: bool, tick: u64) {
        if let Some(encoder) = self.bay.encoder_mut(connector) {
            let edge = encoder.step(forward);
            self.encoder_edge(connector, edge, tick);
        }
    }

    /// Report an encoder edge on one connector at a tick. A falling edge
    /// fires that connector's one-shot; an edge while it runs restarts it.
    pub const fn encoder_edge(&mut self, connector: ControllerPort, edge: Pin9Edge, tick: u64) {
        if matches!(edge, Pin9Edge::Falling) {
            self.fired[connector.index()] = Some(tick);
        }
    }
}

/// End of the last pulse of either connector on the shared interrupt line.
pub(crate) const fn int_release(fired: [Option<u64>; 2]) -> Option<u64> {
    let last = match fired {
        [None, None] => return None,
        [Some(only), None] | [None, Some(only)] => only,
        [Some(one), Some(two)] => {
            if one > two {
                one
            } else {
                two
            }
        }
    };
    Some(last.saturating_add(INT_PULSE_TICKS))
}
