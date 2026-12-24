// SPDX-License-Identifier: MPL-2.0
//! Bus half of the `ColecoVision` assembly: every unit except the processor.
//!
//! See the crate header for what is written and what is not, and the board
//! specification in `top-coleco/src/lib.rs`.

extern crate alloc;

use alloc::sync::Arc;
use core::num::NonZeroU32;

use top_ay::{AyChip, AyOutput, AyVariant};
use top_coleco::{
    cart::{Access, Cartridge},
    controller::{ControllerBay, Pin9Edge},
    io::{self, ControllerMode, ControllerPort, PortRead, PortWrite},
    memory::{self, Memory, Region},
    profile::{BoardProfile, LaunchError, VideoStandard},
    sgm::{SgmWrite, SuperGameModule},
    timing,
};
use top_psg::{Psg, PsgConfig, Variant};
use top_state::{MemId, file::PowerOn};
use top_time::DomainId;
use top_vdp::ti::{self, PortAccess, TiPart, TiVdp};
use top_z80::{Silicon, Z80Config};

/// Bus master index of the Z80A.
pub const CPU: u8 = 0;

/// Provisional instance paths; the state identity ticket (M3) fixes them.
const BOARD_PATH: [u8; 4] = [0; 4];
const VIDEO_PATH: [u8; 4] = [2, 0, 0, 0];
const MODULE_PATH: [u8; 4] = [3, 0, 0, 0];
const RAM: MemId = MemId {
    path: BOARD_PATH,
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

/// Unit on the expansion connector.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Expansion {
    #[default]
    None,
    SuperGameModule,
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
pub struct Machine {
    profile: BoardProfile,
    memory: Memory,
    cartridge: Cartridge,
    bay: ControllerBay,
    mode: ControllerMode,
    module: Option<SuperGameModule>,
    vdp: TiVdp,
    psg: Psg,
    ay: Option<AyChip>,
    ay_output: Option<AyOutput>,
    /// Ticks left over below one sound chip clock of the module.
    ay_phase: u64,
    /// Tick up to which both sound chips have run.
    sound_reached: u64,
    /// Tick at which D7 of each connector falls again.
    one_shot_until: [u64; 2],
    /// Tick at which each connector releases the interrupt line.
    int_until: [u64; 2],
}

impl Machine {
    /// Power the console on at tick zero.
    ///
    /// # Errors
    ///
    /// Refuses a missing firmware image and one of the wrong size.
    pub fn new(
        config: Config,
        firmware: Option<Arc<[u8]>>,
        cartridge: Cartridge,
    ) -> Result<Self, LaunchError> {
        let memory = Memory::new(firmware, config.power, RAM)?;
        let part = match config.profile.video() {
            VideoStandard::Ntsc => TiPart::Tms9928a,
            VideoStandard::Pal => TiPart::Tms9929a,
        };
        let vdp = TiVdp::with_block_path(ti::Config::new(part, VIDEO_INPUT), VIDEO_PATH);
        let (module, ay) = match config.expansion {
            Expansion::None => (None, None),
            Expansion::SuperGameModule => (
                Some(SuperGameModule::new(config.power, MODULE_RAM)),
                Some(AyChip::cold(AyVariant::Ay38910)),
            ),
        };
        Ok(Self {
            profile: config.profile,
            memory,
            cartridge,
            bay: config.controllers,
            mode: ControllerMode::default(),
            module,
            vdp,
            psg: Psg::power_on(PsgConfig {
                variant: Variant::Sn76489A,
            }),
            ay,
            ay_output: None,
            ay_phase: 0,
            sound_reached: 0,
            one_shot_until: [0; 2],
            int_until: [0; 2],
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

    #[must_use]
    pub const fn sound(&self) -> &Psg {
        &self.psg
    }

    /// Output of the module's sound chip after its last clock, if fitted
    /// and clocked at least once.
    #[must_use]
    pub const fn module_sound(&self) -> Option<AyOutput> {
        self.ay_output
    }

    /// Memory read cycle at an address.
    pub fn read_memory(&mut self, address: u16) -> u8 {
        let state = self.module.as_ref().map(SuperGameModule::state);
        let driven = match memory::decode(address, state) {
            Region::Firmware(offset) => Some(self.memory.firmware(offset)),
            Region::Ram(offset) => Some(self.memory.read_ram(offset)),
            Region::Expansion(_) => None,
            Region::ModuleRam(address) => {
                self.module.as_ref().map(|module| module.read_ram(address))
            }
            Region::Cartridge(address) => self.cartridge.access(address, Access::Read, true),
        };
        driven.unwrap_or(UNDRIVEN)
    }

    /// Memory write cycle at an address.
    pub fn write_memory(&mut self, address: u16, value: u8) {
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
            }
        }
    }

    /// Port read cycle at a tick. `emit` receives the video chip's output
    /// up to that tick when the port is a video port.
    ///
    /// # Errors
    ///
    /// Passes on the video chip's refusal of a tick already passed or an
    /// unrepresentable deadline.
    pub fn read_port(
        &mut self,
        tick: u64,
        port: u8,
        emit: impl FnMut(ti::Event),
    ) -> Result<u8, ti::Error> {
        let driven = match io::decode_read(port) {
            PortRead::Expansion => {
                if self.ay.is_some() && SuperGameModule::reads_sound_chip(port) {
                    self.advance_sound(tick);
                    self.ay.as_ref().and_then(AyChip::read_data)
                } else {
                    None
                }
            }
            PortRead::Unconnected => None,
            PortRead::VideoData => self.vdp.access(tick, PortAccess::ReadData, emit)?,
            PortRead::VideoStatus => self.vdp.access(tick, PortAccess::ReadStatus, emit)?,
            PortRead::Controller(connector) => {
                let lines = self.bay.lines(connector, self.mode);
                let pulse = tick < self.one_shot_until[connector.index()];
                Some(lines.byte(pulse))
            }
        };
        Ok(driven.unwrap_or(UNDRIVEN))
    }

    /// Port write cycle at a tick. `emit` receives the video chip's output
    /// up to that tick when the port is a video port.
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
        emit: impl FnMut(ti::Event),
    ) -> Result<(), ti::Error> {
        match io::decode_write(port) {
            PortWrite::Expansion => {
                let request = self
                    .module
                    .as_mut()
                    .and_then(|module| module.write_port(port, value));
                match request {
                    Some(SgmWrite::AySelect(byte)) => {
                        self.advance_sound(tick);
                        if let Some(chip) = self.ay.as_mut() {
                            chip.write_select(byte);
                        }
                    }
                    Some(SgmWrite::AyData(byte)) => {
                        self.advance_sound(tick);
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
                self.vdp.access(tick, PortAccess::WriteData(value), emit)?;
            }
            PortWrite::VideoControl => {
                self.vdp
                    .access(tick, PortAccess::WriteControl(value), emit)?;
            }
            PortWrite::Sound => {
                self.advance_sound(tick);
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
        emit: impl FnMut(ti::Event),
    ) -> Result<(), ti::Error> {
        self.vdp.advance_through(tick, emit)
    }

    /// Run both sound chips up to a tick.
    pub fn advance_sound(&mut self, tick: u64) {
        let elapsed = tick.saturating_sub(self.sound_reached);
        if elapsed == 0 {
            return;
        }
        self.psg.advance_master_ticks(elapsed);
        if let Some(chip) = self.ay.as_mut() {
            let total = self.ay_phase + elapsed;
            self.ay_phase = total % AY_TICKS;
            self.ay_output = Some(chip.tick_clock(total / AY_TICKS));
        }
        self.sound_reached = tick;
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
        tick < self.int_until[0] || tick < self.int_until[1]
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
            self.one_shot_until[connector.index()] = tick.saturating_add(ONE_SHOT_TICKS);
            self.int_until[connector.index()] = tick.saturating_add(INT_PULSE_TICKS);
        }
    }
}
