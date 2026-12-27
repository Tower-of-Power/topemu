// SPDX-License-Identifier: MPL-2.0
//! Saved state: launch identity, one scalar instance per unit on the paths
//! of ADR-0048 section 3, and their validation (note 6 of the crate header).

use sha2::{Digest, Sha256};
use top_audio::a2600::TiaMixer;
use top_i8244::I8244;
use top_mcs48::Mcs48;
use top_odyssey2::{
    MACHINE_TAG,
    cartridge::Board,
    controls::{ExternalRam, Joysticks, Keyboard},
    plus::{PlusBoard, ef934x},
    ports::p1,
    profile::{ConsoleModel, Model, PlusModel},
};
use top_sp0256::Sp0256;
use top_state::{
    Get, MachineIdentity, MemBlock, Pod, Put, StateError, Stateful,
    file::{
        self, FileMachine, FillProfile, Identity, IdentityField, Medium, PowerOn, Schema, Visitor,
    },
};
use top_time::{Odyssey2Timebase, Time};
use top_z80::{Z80, Z80State};

use crate::{
    BEHAVIOUR_EPOCH, Cartridge, CartridgePort, CharacterRom, Firmware, Machine,
    chess::{ChessBoardScalars, ChessScalars, chess_t_due, expected_chess_clock},
    machine::{timebase, video_model},
    output::{SOUND_REVISION, sound_valid, volume},
    plus::{Plus, PlusScalars},
    run::valid_cut,
    voice::{ModuleScalars, VoiceScalars, sample_due},
};

const BOARD_PATH: [u8; 4] = [0, 0, 0, 0];
const CPU_PATH: [u8; 4] = [1, 0, 0, 0];
const VIDEO_PATH: [u8; 4] = [2, 0, 0, 0];
const SLOT_PATH: [u8; 4] = [3, 0, 0, 0];
const CONTROLS_PATH: [u8; 4] = [4, 0, 0, 0];
const AUDIO_PATH: [u8; 4] = [5, 0, 0, 0];
/// The Voice in the slot, its speech processor and the cartridge in it.
const VOICE_PATH: [u8; 4] = [3, 1, 0, 0];
const SPEECH_PATH: [u8; 4] = [3, 1, 1, 0];
const VOICE_SLOT_PATH: [u8; 4] = [3, 1, 2, 0];
/// The C7010 chess module board and its NSC800 processor.
const CHESS_BOARD_PATH: [u8; 4] = [3, 2, 0, 0];
const CHESS_CPU_PATH: [u8; 4] = [3, 2, 1, 0];

const PLUS_PATH: [u8; 4] = [6, 0, 0, 0];
const EF_PATH: [u8; 4] = [6, 1, 0, 0];
const PLUS_SCHEMA: Schema<PlusBoard> = Schema {
    tag: *b"O2PL",
    version: 1,
    previous: None,
};
const EF_SCHEMA: Schema<ef934x::Registers> = Schema {
    tag: ef934x::CHUNK,
    version: ef934x::VERSION,
    previous: None,
};

const VOICE_SCHEMA: Schema<ModuleScalars> = Schema {
    tag: *b"O2VO",
    version: 1,
    previous: None,
};
const SPEECH_SCHEMA: Schema<Sp0256> = Schema {
    tag: Sp0256::CHUNK,
    version: Sp0256::VERSION,
    previous: None,
};
const CHESS_SCHEMA: Schema<ChessBoardScalars> = Schema {
    tag: *b"O2CH",
    version: 1,
    previous: None,
};

const BOARD_CHUNK: [u8; 4] = *b"O2BD";
const BOARD_VERSION: u16 = 1;
const POSITIONAL_REVISION: u16 = 1;
const WIRING: &[u8] = b"Odyssey2/Videopac 8048 + 8244/8245; 128 byte external RAM, 48 key keyboard, two joysticks, cartridge slot";
/// Joins the identity only with the module, whose absence is the older one.
const VOICE_WIRING: &[u8] =
    b"The Voice; SP0256 at 3.12 MHz, 312 clocks per sample, output step 64, revision 1";
/// Joins the identity only when the cartridge carries its own speech ROM,
/// whose absence keeps older identities unchanged.
const CARTRIDGE_SPEECH_WIRING: &[u8] = b"Cartridge serial speech ROM at $8000";
/// Joins the identity only when the C7010 chess module is present, whose
/// absence keeps older identities unchanged.
const CHESS_WIRING: &[u8] =
    b"C7010 chess module; NSC800 CMOS at 4.433619 MHz, 8 KiB ROM, 2 KiB RAM, two latches";

/// Both RAMs start at zero (note 5), whatever the host's fill choice.
const POWER: PowerOn = PowerOn {
    seed: 0,
    profile: FillProfile::Zeros,
};

/// Launch inputs a state must agree with.
#[derive(Clone)]
pub struct Parameters {
    pub(crate) model: ConsoleModel,
    wiring: &'static [u8],
    /// Board in the slot, if a cartridge is inserted.
    board: Option<Board>,
    /// Digest and length of the firmware, the character ROM and the
    /// cartridge, then (when present) the two ROMs of The Voice, (when
    /// present) the cartridge's own speech ROM, and (when present) the
    /// C7010 chess module's NSC800 ROM, then the optional EF character
    /// ROM. An empty cartridge slot contributes a zero length.
    media: [([u8; 32], u64); 8],
    media_len: usize,
    voice: bool,
    cartridge_speech: bool,
    chess: bool,
    geometry: [u8; 2],
    tables: u64,
    fingerprint: [u8; 16],
}

const fn geometry(model: ConsoleModel, board: Option<Board>) -> [u8; 2] {
    [
        match model {
            ConsoleModel::Base(Model::Odyssey2) => 0,
            ConsoleModel::Base(Model::VideopacG7000) => 1,
            ConsoleModel::Base(Model::PhilipsC52) => 2,
            ConsoleModel::Base(Model::OdysseyBrazil) => 3,
            ConsoleModel::Plus(PlusModel::VideopacG7400) => 4,
            ConsoleModel::Plus(PlusModel::Jopac) => 5,
        },
        match board {
            None => 0,
            Some(Board::Standard) => 1,
            Some(Board::DecodesA10) => 2,
            Some(Board::DecodesA10Padded) => 3,
            Some(Board::DataReadable) => 4,
            Some(Board::Latched) => 5,
        },
    ]
}

impl Parameters {
    pub(crate) fn new(
        model: ConsoleModel,
        firmware: &Firmware,
        characters: &CharacterRom,
        port: &CartridgePort,
        plus: Option<&Plus>,
    ) -> Self {
        let cartridge = port.cartridge.as_ref();
        let voice_module = port.voice.as_ref();
        let speech = cartridge.and_then(Cartridge::speech);
        let chess_rom = cartridge.and_then(Cartridge::chess_rom);
        let medium = |bytes: &[u8]| (Sha256::digest(bytes).into(), bytes.len() as u64);
        let mut media = [([0; 32], 0); 8];
        media[0] = medium(firmware);
        media[1] = medium(&characters.0);
        media[2] = cartridge.map_or(([0; 32], 0), |cartridge| medium(cartridge.dump()));
        let mut media_len = 3;
        if let Some(voice) = voice_module {
            media[media_len] = medium(&voice.internal[..]);
            media[media_len + 1] = medium(&voice.rom[..]);
            media_len += 2;
        }
        if let Some(speech) = speech {
            media[media_len] = medium(speech);
            media_len += 1;
        }
        if let Some(chess_rom) = chess_rom {
            media[media_len] = medium(&chess_rom[..]);
            media_len += 1;
        }
        let board = cartridge.map(Cartridge::board);
        let geometry = geometry(model, board);
        let wiring: &[u8] = if let Some(plus) = plus {
            media[media_len] = medium(&plus.rom.0);
            media_len += 1;
            if plus.pin_b {
                b"Videopac+ 8048 + 8245 + EF9340/1 + 8243, pin B high, revision 1"
            } else {
                b"Videopac+ 8048 + 8245 + EF9340/1 + 8243, pin B low, revision 1"
            }
        } else {
            WIRING
        };
        let tables = Machine::resource_table().fingerprint();
        let (numerator, denominator) = timebase(model).rate();
        let mut hash = Sha256::new();
        hash.update(MACHINE_TAG);
        hash.update(wiring);
        hash.update(geometry);
        hash.update(tables.to_be_bytes());
        hash.update(numerator.to_be_bytes());
        hash.update(denominator.to_be_bytes());
        hash.update(BEHAVIOUR_EPOCH.to_be_bytes());
        hash.update(POSITIONAL_REVISION.to_be_bytes());
        hash.update(SOUND_REVISION.to_be_bytes());
        let voice = voice_module.is_some();
        let cartridge_speech = speech.is_some();
        let chess = chess_rom.is_some();
        for (digest, len) in &media[..media_len] {
            hash.update(digest);
            hash.update(len.to_be_bytes());
        }
        if voice {
            hash.update(VOICE_WIRING);
        }
        if cartridge_speech {
            hash.update(CARTRIDGE_SPEECH_WIRING);
        }
        if chess {
            hash.update(CHESS_WIRING);
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        Self {
            model,
            wiring,
            board,
            media,
            media_len,
            voice,
            cartridge_speech,
            chess,
            geometry,
            tables,
            fingerprint,
        }
    }

    const fn has_plus(&self) -> bool {
        matches!(self.model, ConsoleModel::Plus(_))
    }

    const fn timebase(&self) -> Odyssey2Timebase {
        timebase(self.model)
    }

    /// Pass the launch identity to the state file codec.
    pub(crate) fn with_file_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        let tables = self.tables.to_be_bytes();
        let sound = SOUND_REVISION.to_be_bytes();
        let mut fields = [
            IdentityField {
                name: "composition",
                bytes: self.wiring,
            },
            IdentityField {
                name: "geometry",
                bytes: &self.geometry,
            },
            IdentityField {
                name: "Exact table",
                bytes: &tables,
            },
            IdentityField {
                name: "sound projection",
                bytes: &sound,
            },
            IdentityField {
                name: "",
                bytes: &[],
            },
            IdentityField {
                name: "",
                bytes: &[],
            },
            IdentityField {
                name: "",
                bytes: &[],
            },
        ];
        let mut field_len = 4;
        if self.voice {
            fields[field_len] = IdentityField {
                name: "slot module",
                bytes: VOICE_WIRING,
            };
            field_len += 1;
        }
        if self.cartridge_speech {
            fields[field_len] = IdentityField {
                name: "cartridge speech",
                bytes: CARTRIDGE_SPEECH_WIRING,
            };
            field_len += 1;
        }
        if self.chess {
            fields[field_len] = IdentityField {
                name: "chess module",
                bytes: CHESS_WIRING,
            };
            field_len += 1;
        }
        let manifest = self.media.map(|(hash, len)| Medium { hash, len });
        f(&Identity {
            major: 0,
            release: u32::from(BEHAVIOUR_EPOCH),
            power: POWER,
            fields: &fields[..field_len],
            manifest: &manifest[..self.media_len],
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct BoardScalars {
    /// Tick at which the next machine cycle begins: the cut.
    #[id(1)]
    cycle: u64,
    #[id(2)]
    ram: ExternalRam,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct SlotScalars {
    /// Bank latch of the latched board, zero on every other.
    #[id(1)]
    bank_latch: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct ControlScalars {
    #[id(1)]
    keyboard: Keyboard,
    #[id(2)]
    joysticks: Joysticks,
}

/// Every scalar of the machine, one instance per unit.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct Scalars {
    #[id(1)]
    board: BoardScalars,
    #[id(2)]
    cpu: top_mcs48::Registers,
    #[id(3)]
    video: top_i8244::Registers,
    #[id(4)]
    slot: SlotScalars,
    #[id(5)]
    controls: ControlScalars,
    /// The sound path: held level, open frame and its partial area.
    #[id(6)]
    audio: TiaMixer,
    /// Present exactly when the module is.
    #[id(7)]
    voice: Option<VoiceScalars>,
    /// Present exactly when the C7010 chess module is plugged in.
    #[id(8)]
    chess: Option<ChessScalars>,
    #[id(9)]
    plus: Option<PlusScalars>,
}

/// Visits every instance in path order. The slot has another path behind The
/// Voice, whose own instances come right before it. The C7010 chess module's
/// instances follow the slot.
macro_rules! instances {
    ($visit:ident, $slot:expr, $voice:block, $chess:block, $plus:block) => {
        $visit!(board, BoardScalars, BOARD_PATH, BOARD_CHUNK, BOARD_VERSION);
        $visit!(
            cpu,
            top_mcs48::Registers,
            CPU_PATH,
            Mcs48::CHUNK,
            Mcs48::VERSION
        );
        $visit!(
            video,
            top_i8244::Registers,
            VIDEO_PATH,
            I8244::CHUNK,
            I8244::VERSION
        );
        $voice
        $visit!(slot, SlotScalars, $slot, *b"O2SL", 1_u16);
        $chess
        $visit!(controls, ControlScalars, CONTROLS_PATH, *b"O2CN", 1_u16);
        $visit!(audio, TiaMixer, AUDIO_PATH, *b"O2AU", 1_u16);
        $plus
    };
}

/// Every field of [`Scalars`] common to every configuration.
macro_rules! always_present {
    ($action:ident, $s:ident, $io:ident) => {
        always_present!(@$action $s $io board cpu video slot controls audio)
    };
    (@put $s:ident $io:ident $($field:ident)*) => { $($s.$field.put($io);)* };
    (@get $s:ident $io:ident $($field:ident)*) => { $($s.$field.get($io)?;)* };
}

impl Scalars {
    const fn slot_path(&self) -> [u8; 4] {
        if self.voice.is_some() {
            VOICE_SLOT_PATH
        } else {
            SLOT_PATH
        }
    }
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
        let console = &self.console;
        Scalars {
            board: BoardScalars {
                cycle: console.cycle,
                ram: console.ram,
            },
            cpu: self.cpu.snapshot(),
            video: *console.video.registers(),
            slot: SlotScalars {
                bank_latch: console.bank_latch,
            },
            controls: ControlScalars {
                keyboard: console.keyboard,
                joysticks: console.joysticks,
            },
            audio: console.mixer,
            voice: console.voice.as_ref().map(|voice| voice.scalars),
            chess: console.chess.as_ref().map(crate::chess::Chess::scalars),
            plus: console.plus.as_deref().map(Plus::scalars),
        }
    }
}

/// Describes every instance in path order. Without a launch, describe
/// just the units common to all machines.
fn describe<W: Put>(w: &mut W, params: Option<&Parameters>) {
    fn instance<T: Pod, W: Put>(w: &mut W, path: [u8; 4], tag: [u8; 4], version: u16) {
        w.put(&path);
        w.put(&tag);
        version.put(w);
        T::describe(w);
    }
    macro_rules! describe {
        ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
            instance::<$ty, W>(w, $path, $tag, $version);
        };
    }
    let voice = params.is_some_and(|p| p.voice);
    let slot = if voice { VOICE_SLOT_PATH } else { SLOT_PATH };
    instances!(
        describe,
        slot,
        {
            if voice {
                let Schema { tag, version, .. } = VOICE_SCHEMA;
                instance::<ModuleScalars, W>(w, VOICE_PATH, tag, version);
                let Schema { tag, version, .. } = SPEECH_SCHEMA;
                instance::<Sp0256, W>(w, SPEECH_PATH, tag, version);
            }
        },
        {
            if params.is_some_and(|p| p.chess) {
                let Schema { tag, version, .. } = CHESS_SCHEMA;
                instance::<ChessBoardScalars, W>(w, CHESS_BOARD_PATH, tag, version);
                instance::<Z80State, W>(w, CHESS_CPU_PATH, Z80::CHUNK, Z80::VERSION);
            }
        },
        {
            if params.is_some_and(Parameters::has_plus) {
                let Schema { tag, version, .. } = PLUS_SCHEMA;
                instance::<PlusBoard, W>(w, PLUS_PATH, tag, version);
                let Schema { tag, version, .. } = EF_SCHEMA;
                instance::<ef934x::Registers, W>(w, EF_PATH, tag, version);
            }
        }
    );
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
        let console = &mut self.console;
        console.video.load_scalars(&s.video);
        console.ram = s.board.ram;
        console.keyboard = s.controls.keyboard;
        console.joysticks = s.controls.joysticks;
        console.bank_latch = s.slot.bank_latch;
        // The rest follows from these at the end of a machine cycle: the
        // board sees the processor's port latches, and the video chip has
        // reached the cut.
        console.port1 = s.cpu.p1;
        console.port2 = s.cpu.p2;
        console.cycle = s.board.cycle;
        console.next_half_dot = s
            .board
            .cycle
            .next_multiple_of(self.params.timebase().half_dot());
        if let (Some(plus), Some(scalars)) = (&mut console.plus, &s.plus) {
            plus.load_scalars(scalars);
        }
        let signals = console.video.signals();
        console.vblank = signals.vblank;
        console.sound = signals.sound;
        console.mixer = s.audio;
        if let (Some(voice), Some(scalars)) = (&mut console.voice, &s.voice) {
            voice.scalars = *scalars;
            console.next_sample = sample_due(timebase(self.params.model), s.board.cycle);
        }
        if let (Some(chess), Some(scalars)) = (&mut console.chess, &s.chess) {
            chess.load_scalars(scalars);
            console.next_chess = chess_t_due(timebase(self.params.model), scalars.board.clock);
        }
    }

    fn validate(s: &Scalars, params: &Parameters) -> Result<(), StateError> {
        Mcs48::validate(&s.cpu, &top_mcs48::Model::I8048)?;
        I8244::validate(&s.video, &video_model(params.model))?;
        if let Some(voice) = &s.voice {
            voice.validate()?;
        }
        if let Some(chess) = &s.chess {
            chess.validate()?;
            if chess.board.board.reset_held() != (s.cpu.p1 & p1::BANK1 == 0) {
                return Err(StateError::InvalidScalar);
            }
        }
        if let Some(plus) = &s.plus {
            plus.validate()?;
        } else if s.video.status & top_i8244::status::EXTERNAL_OVERLAP != 0 {
            return Err(StateError::InvalidScalar);
        }
        // The Voice does not pass the write to the latch on.
        let latched = matches!(params.board, Some(Board::Latched)) && !params.voice;
        if s.voice.is_some() != params.voice
            || s.chess.is_some() != params.chess
            || s.plus.is_some() != params.has_plus()
            || (!latched && s.slot.bank_latch != 0)
            || !s.controls.keyboard.is_valid()
            || !s.controls.joysticks.is_valid()
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_cut(s: &Scalars, params: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, params)?;
        let grid = params.timebase();
        let model = video_model(params.model);
        let output = volume(s.video.sound_level(), s.voice.as_ref());
        // The beam starts at half dot 0 of line 0 and never stops.
        let line = u64::from(model.half_dots());
        let beam = cut.edge.div_ceil(grid.half_dot()) % (line * u64::from(model.lines()));
        if !valid_cut(cut)
            || cut.edge % grid.machine_cycle() != 0
            || s.board.cycle != cut.edge
            || beam != u64::from(s.video.line) * line + u64::from(s.video.half_dot)
            || !sound_valid(&s.audio, grid, cut.edge, output)
        {
            return Err(StateError::InvalidScalar);
        }
        if let Some(chess) = &s.chess {
            if chess.board.clock != expected_chess_clock(grid, cut.edge) {
                return Err(StateError::InvalidScalar);
            }
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        if let Some(chess) = &self.console.chess {
            f(&chess.ram);
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        if let Some(chess) = &mut self.console.chess {
            f(&mut chess.ram);
        }
    }

    fn describe_instances<W: Put>(w: &mut W) {
        describe(w, None);
    }

    fn describe_positional<W: Put>(&self, w: &mut W) {
        w.put(&MACHINE_TAG);
        POSITIONAL_REVISION.put(w);
        describe(w, Some(&self.params));
    }

    fn positional_scalar_len(&self) -> usize {
        let voice = if self.params.voice {
            VoiceScalars::WIRE_LEN
        } else {
            0
        };
        let chess = if self.params.chess {
            ChessScalars::WIRE_LEN
        } else {
            0
        };
        let plus = if self.params.has_plus() {
            PlusScalars::WIRE_LEN
        } else {
            0
        };
        Scalars::WIRE_LEN
            - <Option<VoiceScalars>>::WIRE_LEN
            - <Option<ChessScalars>>::WIRE_LEN
            - <Option<PlusScalars>>::WIRE_LEN
            + voice
            + chess
            + plus
    }

    fn put_positional<W: Put>(&self, s: &Scalars, w: &mut W) {
        always_present!(put, s, w);
        if let Some(voice) = &s.voice {
            voice.put(w);
        }
        if let Some(chess) = &s.chess {
            chess.put(w);
        }
        if let Some(plus) = &s.plus {
            plus.put(w);
        }
    }

    fn get_positional<R: Get>(&self, s: &mut Scalars, r: &mut R) -> Result<(), StateError> {
        always_present!(get, s, r);
        s.voice = self.console.voice.as_ref().map(|voice| voice.scalars);
        if let Some(voice) = &mut s.voice {
            voice.get(r)?;
        }
        s.chess = self
            .console
            .chess
            .as_ref()
            .map(crate::chess::Chess::scalars);
        if let Some(chess) = &mut s.chess {
            chess.get(r)?;
        }
        s.plus = self.console.plus.as_deref().map(Plus::scalars);
        if let Some(plus) = &mut s.plus {
            plus.get(r)?;
        }
        Ok(())
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &Scalars, mut f: F) {
        macro_rules! hash {
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                f($path, $tag, top_state::scalar_hash($path, $tag, &s.$field));
            };
        }
        instances!(
            hash,
            s.slot_path(),
            {
                if let Some(voice) = &s.voice {
                    let (path, tag) = (VOICE_PATH, VOICE_SCHEMA.tag);
                    f(path, tag, top_state::scalar_hash(path, tag, &voice.module));
                    let (path, tag) = (SPEECH_PATH, SPEECH_SCHEMA.tag);
                    f(path, tag, top_state::scalar_hash(path, tag, &voice.speech));
                }
            },
            {
                if let Some(chess) = &s.chess {
                    let (path, tag) = (CHESS_BOARD_PATH, CHESS_SCHEMA.tag);
                    f(path, tag, top_state::scalar_hash(path, tag, &chess.board));
                    let (path, tag) = (CHESS_CPU_PATH, Z80::CHUNK);
                    f(path, tag, top_state::scalar_hash(path, tag, &chess.cpu));
                }
            },
            {
                if let Some(plus) = &s.plus {
                    let (path, tag) = (PLUS_PATH, PLUS_SCHEMA.tag);
                    f(path, tag, top_state::scalar_hash(path, tag, &plus.board));
                    let (path, tag) = (EF_PATH, EF_SCHEMA.tag);
                    f(path, tag, top_state::scalar_hash(path, tag, &plus.chip));
                }
            }
        );
    }
}

impl FileMachine for Machine {
    fn visit<V: Visitor>(s: &mut Scalars, visitor: &mut V) -> Result<(), file::Error> {
        macro_rules! visit {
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
        instances!(
            visit,
            s.slot_path(),
            {
                if let Some(voice) = &mut s.voice {
                    visitor.instance(VOICE_PATH, &VOICE_SCHEMA, &mut voice.module)?;
                    visitor.instance(SPEECH_PATH, &SPEECH_SCHEMA, &mut voice.speech)?;
                }
            },
            {
                if let Some(chess) = &mut s.chess {
                    visitor.instance(CHESS_BOARD_PATH, &CHESS_SCHEMA, &mut chess.board)?;
                    chess.cpu.visit_file(CHESS_CPU_PATH, visitor)?;
                }
            },
            {
                if let Some(plus) = &mut s.plus {
                    visitor.instance(PLUS_PATH, &PLUS_SCHEMA, &mut plus.board)?;
                    visitor.instance(EF_PATH, &EF_SCHEMA, &mut plus.chip)?;
                }
            }
        );
        Ok(())
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
