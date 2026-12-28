// SPDX-License-Identifier: MPL-2.0
//! Saved state of the `ColecoVision`: launch identity, one scalar instance
//! per unit on the paths of ADR-0045 §3, and their validation.

use sha2::{Digest, Sha256};
use top_audio::PsgMixer;
use top_ay::{AyChip, AySnapshot, AyVariant};
use top_coleco::{
    cart::{ActivisionState, BoardKind, EepromState, MegaCart, MegaCartState, PROGRAM_TICKS},
    controller::{DrivingModule, HandController, Roller, SuperAction},
    sgm::{SgmState, SuperGameModule},
    timing,
};
use top_psg::{Psg, PsgState};
use top_state::{
    MachineIdentity, MemBlock, Pod, Put, StateError, Stateful,
    file::{self, FileMachine, Identity, IdentityField, Medium, Schema, Visitor},
};
use top_time::Time;
use top_vdp::ti::{self, TiVdp};
use top_z80::{Z80, Z80State};

use crate::{
    BEHAVIOUR_EPOCH, Cartridge, Config, ControllerBay, ControllerMode, EepromPart, Expansion,
    MACHINE_TAG, PortDevice, VideoStandard,
    board::{
        BOARD_PATH, Board, CPU_CONFIG, EEPROM_PATH, Latches, MODULE_PATH, SOUND_CONFIG, VIDEO_PATH,
    },
    input::Inputs,
    machine::Machine,
    reset::ResetLine,
    run::{Wires, valid_cut},
};

const CPU_PATH: [u8; 4] = [1, 0, 0, 0];
const SOUND_PATH: [u8; 4] = [3, 0, 0, 0];
const CARTRIDGE_PATH: [u8; 4] = [4, 0, 0, 0];
const MODULE_SOUND_PATH: [u8; 4] = [5, 1, 1, 0];
const CONTROLLER_PATH: [u8; 4] = [6, 0, 0, 0];
const AUDIO_PATH: [u8; 4] = [7, 0, 0, 0];
const INPUT_PATH: [u8; 4] = [8, 0, 0, 0];
const RESET_PATH: [u8; 4] = [9, 0, 0, 0];

const BOARD_CHUNK: [u8; 4] = *b"CLBD";
const BOARD_VERSION: u16 = 1;
/// 3: cartridge serial memory on path 4.1.
const POSITIONAL_REVISION: u16 = 3;
const WIRING: &[u8] = b"ColecoVision Z80A/TMS99x8A/SN76489AN; 1 KiB RAM, two controller connectors, cartridge slot, expansion connector";

/// Launch inputs a state must agree with.
pub struct Parameters {
    config: Config,
    medium: [Medium; 2],
    /// Video standard, expansion unit, cartridge board and EEPROM part.
    geometry: [u8; 4],
    cartridge: Option<BoardKind>,
    eeprom: Option<EepromPart>,
    /// Banks of a `MegaCart`, zero on every other board.
    banks: u8,
    tables: u64,
    fingerprint: [u8; 16],
}

fn medium(bytes: Option<&[u8]>) -> Medium {
    bytes.map_or(
        Medium {
            hash: [0; 32],
            len: 0,
        },
        |bytes| Medium {
            hash: Sha256::digest(bytes).into(),
            len: bytes.len() as u64,
        },
    )
}

impl Parameters {
    pub(crate) fn new(config: Config, firmware: Option<&[u8]>, cartridge: &Cartridge) -> Self {
        let standard = match config.profile.video() {
            VideoStandard::Ntsc => 0,
            VideoStandard::Pal => 1,
        };
        let expansion = match config.expansion {
            Expansion::None => 0,
            Expansion::SuperGameModule => 1,
            Expansion::Module1 => 2,
        };
        let kind = cartridge.kind();
        let slot = kind.map_or(0, |kind| 1 + kind as u8);
        let eeprom = cartridge.eeprom();
        let part = eeprom.map_or(0, |part: EepromPart| 1 + part as u8);
        let geometry = [standard, expansion, slot, part];
        let medium = [medium(firmware), medium(cartridge.rom())];
        let tables = Machine::resource_table().fingerprint();
        let mut params = Self {
            config,
            medium,
            geometry,
            cartridge: kind,
            eeprom,
            banks: match cartridge {
                Cartridge::MegaCart(board) => MegaCart::banks(board),
                _ => 0,
            },
            tables,
            fingerprint: [0; 16],
        };
        params.fingerprint = params.fingerprint_for(BEHAVIOUR_EPOCH);
        params
    }

    pub(crate) const fn firmware(&self) -> &Medium {
        &self.medium[0]
    }

    /// A copy that outlives a mutable borrow of the machine.
    pub(crate) fn detached(&self) -> Self {
        Self {
            medium: self.medium.each_ref().map(|medium| Medium {
                hash: medium.hash,
                len: medium.len,
            }),
            ..*self
        }
    }

    const fn module(&self) -> bool {
        matches!(self.config.expansion, Expansion::SuperGameModule)
    }

    pub(crate) fn fingerprint_for(&self, epoch: u16) -> [u8; 16] {
        let mut hash = Sha256::new();
        hash.update(MACHINE_TAG);
        hash.update(WIRING);
        hash.update(self.geometry);
        hash.update(self.tables.to_be_bytes());
        hash.update(timing::TICKS_PER_SECOND.to_be_bytes());
        hash.update([self.config.power.profile as u8]);
        hash.update(self.config.power.seed.to_be_bytes());
        hash.update(epoch.to_be_bytes());
        hash.update(POSITIONAL_REVISION.to_be_bytes());
        for image in &self.medium {
            hash.update(image.hash);
            hash.update(image.len.to_be_bytes());
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        fingerprint
    }

    /// Pass the launch identity to the state file codec.
    pub fn with_file_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 0,
            release: u32::from(BEHAVIOUR_EPOCH),
            power: self.config.power,
            fields: &[
                IdentityField {
                    name: "composition",
                    bytes: WIRING,
                },
                IdentityField {
                    name: "geometry",
                    bytes: &self.geometry,
                },
                IdentityField {
                    name: "Exact table",
                    bytes: &self.tables.to_be_bytes(),
                },
            ],
            manifest: &self.medium,
        })
    }
}

#[derive(Clone, Copy, Pod)]
struct BoardScalars {
    #[id(1)]
    mode: ControllerMode,
    #[id(2)]
    fired: [Option<u64>; 2],
    #[id(3)]
    wires: Wires,
}

/// Latch of the inserted cartridge; a plain ROM has none.
#[derive(Clone, Copy, Pod)]
struct CartridgeScalars {
    #[id(1)]
    mega: Option<MegaCartState>,
    #[id(2)]
    activision: Option<ActivisionState>,
}

impl CartridgeScalars {
    fn capture(cartridge: &Cartridge) -> Self {
        let (mega, activision) = match cartridge {
            Cartridge::Empty | Cartridge::Standard(_) => (None, None),
            Cartridge::MegaCart(board) => (Some(board.state()), None),
            Cartridge::Activision(board) => (None, Some(board.state())),
        };
        Self { mega, activision }
    }

    fn valid(self, params: &Parameters) -> bool {
        self.mega.is_some() == matches!(params.cartridge, Some(BoardKind::MegaCart))
            && self.activision.is_some() == matches!(params.cartridge, Some(BoardKind::Activision))
            && self.mega.is_none_or(|state| state.bank() < params.banks)
    }

    fn restore(self, cartridge: &mut Cartridge) {
        match (cartridge, self.mega, self.activision) {
            (Cartridge::MegaCart(board), Some(state), _) => {
                board.set_state(state).expect("validated MegaCart bank");
            }
            (Cartridge::Activision(board), _, Some(state)) => board.set_state(state),
            _ => {}
        }
    }
}

/// Mapping latches of the Super Game Module, if one is fitted.
#[derive(Clone, Copy, Pod)]
struct ModuleScalars {
    #[id(1)]
    latches: Option<SgmState>,
}

/// The unit on one connector: at most one of the three is present.
#[derive(Clone, Copy, Pod)]
struct PortScalars {
    #[id(1)]
    hand: Option<HandController>,
    #[id(2)]
    super_action: Option<SuperAction>,
    #[id(3)]
    driving: Option<DrivingModule>,
}

impl PortScalars {
    const EMPTY: Self = Self {
        hand: None,
        super_action: None,
        driving: None,
    };

    const fn capture(device: PortDevice) -> Self {
        let mut port = Self::EMPTY;
        match device {
            PortDevice::Empty => {}
            PortDevice::Hand(unit) => port.hand = Some(unit),
            PortDevice::SuperAction(unit) => port.super_action = Some(unit),
            PortDevice::Driving(unit) => port.driving = Some(unit),
        }
        port
    }

    const fn device(self) -> Option<PortDevice> {
        Some(match (self.hand, self.super_action, self.driving) {
            (None, None, None) => PortDevice::Empty,
            (Some(unit), None, None) => PortDevice::Hand(unit),
            (None, Some(unit), None) => PortDevice::SuperAction(unit),
            (None, None, Some(unit)) => PortDevice::Driving(unit),
            _ => return None,
        })
    }
}

/// Both connectors. A Roller Controller takes them together.
#[derive(Clone, Copy, Pod)]
struct ControllerScalars {
    #[id(1)]
    ports: [PortScalars; 2],
    #[id(2)]
    roller: Option<Roller>,
}

impl ControllerScalars {
    const fn capture(bay: ControllerBay) -> Self {
        match bay {
            ControllerBay::Separate([one, two]) => Self {
                ports: [PortScalars::capture(one), PortScalars::capture(two)],
                roller: None,
            },
            ControllerBay::Roller(unit) => Self {
                ports: [PortScalars::EMPTY; 2],
                roller: Some(unit),
            },
        }
    }

    fn bay(self) -> Option<ControllerBay> {
        let [one, two] = self.ports.map(PortScalars::device);
        match (one?, two?, self.roller) {
            (one, two, None) => Some(ControllerBay::Separate([one, two])),
            (PortDevice::Empty, PortDevice::Empty, Some(unit)) => Some(ControllerBay::Roller(unit)),
            _ => None,
        }
    }
}

/// Every scalar of the machine, one instance per unit.
#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    board: BoardScalars,
    #[id(2)]
    cpu: Z80State,
    #[id(3)]
    video: ti::Scalars,
    #[id(4)]
    sound: PsgState,
    #[id(5)]
    cartridge: CartridgeScalars,
    #[id(6)]
    module: ModuleScalars,
    #[id(7)]
    module_sound: AySnapshot,
    #[id(8)]
    controllers: ControllerScalars,
    #[id(9)]
    audio: PsgMixer,
    #[id(10)]
    inputs: Inputs,
    #[id(11)]
    reset: ResetLine,
    #[id(12)]
    eeprom: EepromState,
}

macro_rules! instances {
    ($visit:ident) => {
        $visit!(board, BoardScalars, BOARD_PATH, BOARD_CHUNK, BOARD_VERSION);
        $visit!(cpu, Z80State, CPU_PATH, Z80::CHUNK, Z80::VERSION);
        $visit!(video, ti::Scalars, VIDEO_PATH, TiVdp::CHUNK, TiVdp::VERSION);
        $visit!(sound, PsgState, SOUND_PATH, Psg::CHUNK, Psg::VERSION);
        $visit!(cartridge, CartridgeScalars, CARTRIDGE_PATH, *b"CLCT", 1_u16);
        $visit!(eeprom, EepromState, EEPROM_PATH, *b"CLEE", 1_u16);
        $visit!(module, ModuleScalars, MODULE_PATH, *b"CLSG", 1_u16);
        $visit!(module_sound, AySnapshot, MODULE_SOUND_PATH, *b"CLAY", 1_u16);
        $visit!(
            controllers,
            ControllerScalars,
            CONTROLLER_PATH,
            *b"CLCN",
            1_u16
        );
        $visit!(audio, PsgMixer, AUDIO_PATH, *b"CLAU", 1_u16);
        $visit!(inputs, Inputs, INPUT_PATH, *b"CLIN", 1_u16);
        $visit!(reset, ResetLine, RESET_PATH, *b"CLRS", 1_u16);
    };
}

/// The sound chip chunk of a console without the module.
fn no_module_sound() -> AySnapshot {
    AyChip::cold(AyVariant::Ay38910).snapshot()
}

impl Machine {
    /// Identity of this launch for the kernel's state envelope.
    #[must_use]
    pub const fn identity(&self) -> MachineIdentity<'static> {
        MachineIdentity {
            fingerprint: self.params.fingerprint,
            behaviour_epoch: BEHAVIOUR_EPOCH as u32,
            tables: self.params.tables,
            continuations: &[],
            host_event_capacity: 0,
        }
    }

    /// Capture every scalar of the machine.
    #[must_use]
    pub fn scalars(&self) -> Scalars {
        let latches = self.board.latches();
        let mut cpu = *self.cpu.state();
        self.cpu.save_scalars(&mut cpu);
        Scalars {
            board: BoardScalars {
                mode: latches.mode,
                fired: latches.fired,
                wires: self.wires,
            },
            cpu,
            video: latches.video,
            sound: latches.sound,
            cartridge: CartridgeScalars::capture(self.board.cartridge()),
            module: ModuleScalars {
                latches: self.board.module().map(SuperGameModule::state),
            },
            module_sound: self
                .board
                .module_chip()
                .map_or_else(no_module_sound, AyChip::snapshot),
            controllers: ControllerScalars::capture(latches.bay),
            audio: latches.mixer,
            inputs: self.inputs,
            reset: self.reset,
            eeprom: self
                .board
                .eeprom
                .as_ref()
                .map_or_else(EepromState::cold, |chip| chip.device.snapshot()),
        }
    }
}

impl Stateful for Machine {
    type Scalars = Scalars;
    type Config = Parameters;

    const CHUNK: [u8; 4] = BOARD_CHUNK;
    const VERSION: u16 = BOARD_VERSION;

    fn config(&self) -> &Parameters {
        &self.params
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, s: &Scalars) {
        self.cpu.load_scalars(&s.cpu);
        self.wires = s.board.wires;
        self.inputs = s.inputs;
        self.reset = s.reset;
        self.board.restore_latches(&Latches {
            mode: s.board.mode,
            fired: s.board.fired,
            video: s.video,
            sound: s.sound,
            mixer: s.audio,
            bay: s.controllers.bay().expect("validated controllers"),
        });
        s.cartridge.restore(self.board.cartridge_mut());
        if let Some(chip) = &mut self.board.eeprom {
            chip.device.restore(s.eeprom).expect("validated EEPROM");
        }
        if let Some(latches) = s.module.latches {
            self.board.restore_module(latches, &s.module_sound);
        }
    }

    fn validate(s: &Scalars, params: &Parameters) -> Result<(), StateError> {
        Z80::validate(&s.cpu, &CPU_CONFIG)?;
        TiVdp::validate(&s.video, &Board::video_config(params.config.profile))?;
        Psg::validate(&s.sound, &SOUND_CONFIG)?;
        AyChip::cold(AyVariant::Ay38910).restore(&s.module_sound)?;
        let valid_eeprom = match params.eeprom {
            Some(part) => s
                .cartridge
                .activision
                .is_some_and(|board| part.valid(&s.eeprom, board.lines())),
            None => s.eeprom == EepromState::cold(),
        };
        if !valid_eeprom
            || !s.cartridge.valid(params)
            || s.controllers.bay().is_none()
            || s.module.latches.is_some() != params.module()
            || (!params.module() && s.module_sound != no_module_sound())
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_cut(s: &Scalars, params: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, params)?;
        let at = cut.edge;
        let mut sound = Psg::power_on(SOUND_CONFIG);
        sound.load_scalars(&s.sound);
        let clock = u64::from(timing::PSG_INPUT_TICKS);
        // An interrupt pulse that ends at the cut still has its release due.
        let int = crate::board::int_release(s.board.fired).is_some_and(|release| at <= release);
        if !valid_cut(cut)
            || !s
                .video
                .valid_at_cut(at, Board::video_config(params.config.profile))
            || s.sound.reached() != at
            || s.audio.at() != at
            || (s.audio.index() == 0) != (at == 0)
            || !s.audio.valid_with_level_limit(
                timing::TICKS_PER_SECOND,
                crate::board::sound_mix(params.module()).level_limit(),
            )
            || s.eeprom
                .deadline()
                .is_some_and(|end| end < at || end - at >= PROGRAM_TICKS)
            || sound.ticks_until_input() != clock - at % clock
            || s.board.fired.into_iter().flatten().any(|fired| fired > at)
            || !s
                .controllers
                .bay()
                .is_some_and(|bay| s.inputs.valid_at(bay, at))
        {
            return Err(StateError::InvalidScalar);
        }
        s.board
            .wires
            .validate(&s.cpu, &s.reset, at, s.video.irq_asserted(), int)
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        self.board.blocks(&mut f);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        self.board.blocks_mut(&mut f);
    }

    fn describe_instances<W: Put>(w: &mut W) {
        macro_rules! describe {
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                w.put(&$path);
                w.put(&$tag);
                $version.put(w);
                <$ty>::describe(w);
            };
        }
        instances!(describe);
    }

    fn describe_positional<W: Put>(&self, w: &mut W) {
        w.put(&MACHINE_TAG);
        POSITIONAL_REVISION.put(w);
        Self::describe_instances(w);
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &Scalars, mut f: F) {
        macro_rules! hash {
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                f($path, $tag, top_state::scalar_hash($path, $tag, &s.$field));
            };
        }
        instances!(hash);
    }
}

impl FileMachine for Machine {
    // The previous mixer stored the same unscaled area and grid phase.
    fn prior_file_fingerprint(&self, epoch: u32) -> Option<[u8; 16]> {
        (epoch == 2).then(|| self.params.fingerprint_for(2))
    }

    fn visit<V: Visitor>(s: &mut Scalars, visitor: &mut V) -> Result<(), file::Error> {
        // The processor's File form replaces its micro-operation indices with
        // a stable address, so it goes through the chip's own visitor.
        macro_rules! visit {
            (cpu, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                s.cpu.visit_file($path, visitor)?;
            };
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                visitor.instance(
                    $path,
                    &Schema::<$ty> {
                        tag: $tag,
                        version: $version,
                        previous: None,
                    },
                    &mut s.$field,
                )?;
            };
        }
        instances!(visit);
        Ok(())
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
