// SPDX-License-Identifier: MPL-2.0
//! Saved state: launch identity, one scalar instance per unit on the paths
//! of ADR-0050 §3, and their validation (lib.rs note 7).

use sha2::{Digest, Sha256};
use top_audio::PsgMixer;
use top_ay::{AySnapshot, AyVariant};
use top_cp1610::{Activity, Snapshot};
use top_intv::{
    cartridge::JlpConfig,
    controller::Contacts,
    ecs::Ecs,
    jlp::JlpScalars,
    profile::{BoardProfile, Model, VideoStandard},
};
use top_sp0256::Sp0256;
use top_state::{
    Get, MachineIdentity, MemBlock, Pod, Put, StateError, Stateful,
    file::{
        self, FileMachine, FillProfile, Identity, IdentityField, Medium, PowerOn, Schema, Visitor,
    },
};
use top_stic::{registers::Registers, sequencer::FrameState, timing::Timing};
use top_time::Time;

use crate::{
    BEHAVIOUR_EPOCH, Cartridge, Firmware, LEFT, MACHINE_TAG, Machine, RIGHT,
    board::BoardScalars,
    cartridge::{JLP_PATH, JLP_SCHEMA, JLP_WIRING, LatchKind, Latches, SLOT_PATH},
    ecs::{ECS_PATH, ECS_SCHEMA, ECS_WIRING, EcsScalars, EcsUnit, PSG_PATH},
    output::mixer_valid,
    run::valid_cut,
    voice::{
        SPEECH_PATH, SPEECH_SCHEMA, VOICE_PATH, VOICE_SCHEMA, VOICE_WIRING, Voice,
        VoiceModuleScalars, VoiceScalars,
    },
};

const BOARD_PATH: [u8; 4] = [0, 0, 0, 0];
const CPU_PATH: [u8; 4] = [1, 0, 0, 0];
const VIDEO_PATH: [u8; 4] = [2, 0, 0, 0];
const SOUND_PATH: [u8; 4] = [3, 0, 0, 0];
const LEFT_PATH: [u8; 4] = [7, 1, 0, 0];
const RIGHT_PATH: [u8; 4] = [7, 2, 0, 0];
const AUDIO_PATH: [u8; 4] = [8, 0, 0, 0];

const BOARD_CHUNK: [u8; 4] = *b"IVBD";
const BOARD_VERSION: u16 = 1;
const POSITIONAL_REVISION: u16 = 1;
const WIRING: &[u8] =
    b"Intellivision CP1610/AY-3-8900/AY-3-8914; two hand controllers, cartridge slot";

// Preserve the original and speech-only launches. Revision 3 added ECS
// sound and controllers. Revision 4 adds the two ECS keyboards.
const fn epoch(voice: bool, ecs: bool) -> u16 {
    if ecs {
        BEHAVIOUR_EPOCH + 3
    } else if voice {
        BEHAVIOUR_EPOCH + 1
    } else {
        BEHAVIOUR_EPOCH
    }
}

/// Every memory starts at zero (U-4309), whatever the host's fill choice.
const POWER: PowerOn = PowerOn {
    seed: 0,
    profile: FillProfile::Zeros,
};

/// Launch inputs a state must agree with.
#[derive(Clone)]
pub struct Parameters {
    video: VideoStandard,
    latches: LatchKind,
    /// Digest and length of the Executive, the graphics ROM, the Executive
    /// extension, the cartridge image, then the attached speech and ECS ROMs.
    /// The three ECS segments form one image in bus address order.
    media: [([u8; 32], u64); 6],
    media_len: usize,
    voice: bool,
    ecs: bool,
    jlp: JlpConfig,
    /// Model, attached units, cartridge form, then the digest of the
    /// cartridge's memory map.
    geometry: [u8; 35],
    tables: u64,
    fingerprint: [u8; 16],
}

fn words(image: &[u16]) -> ([u8; 32], u64) {
    if image.is_empty() {
        return ([0; 32], 0);
    }
    let mut hash = Sha256::new();
    for word in image {
        hash.update(word.to_be_bytes());
    }
    (hash.finalize().into(), image.len() as u64 * 2)
}

impl Parameters {
    pub(crate) fn new(
        profile: BoardProfile,
        firmware: &Firmware,
        cartridge: Option<&Cartridge>,
        voice_unit: Option<&Voice>,
    ) -> Self {
        let mut media = [([0; 32], 0); 6];
        media[0] = words(&firmware.executive);
        media[1] = (
            Sha256::digest(&firmware.grom).into(),
            firmware.grom.len() as u64,
        );
        media[2] = words(firmware.extension.as_deref().unwrap_or_default());
        media[3] = words(cartridge.map_or(&[], Cartridge::image));
        let mut media_len = 4;
        let voice = voice_unit.is_some();
        if let Some(unit) = voice_unit {
            media[media_len] = (Sha256::digest(unit.rom()).into(), unit.rom().len() as u64);
            media_len += 1;
        }
        if profile.ecs {
            media[media_len] = words(firmware.ecs_rom.as_deref().expect("validated ECS firmware"));
            media_len += 1;
        }
        let latches = cartridge.map_or(LatchKind::None, Cartridge::latch_kind);
        let jlp = cartridge.map_or(JlpConfig::NONE, Cartridge::jlp_config);
        let mut geometry = [0; 35];
        geometry[0] = match profile.model {
            Model::MasterComponent => 0,
            Model::Sears => 1,
            Model::IntellivisionII => 2,
        };
        geometry[1] = match profile.video {
            VideoStandard::Ntsc => 0,
            VideoStandard::Pal => 1,
        } | u8::from(profile.voice) << 1
            | u8::from(profile.ecs) << 2;
        if let Some(cartridge) = cartridge {
            geometry[2] = 1;
            let mut map = Sha256::new();
            cartridge.describe(|bytes| map.update(bytes));
            geometry[3..].copy_from_slice(&map.finalize());
        }
        let tables = Machine::resource_table().fingerprint();
        let mut hash = Sha256::new();
        hash.update(MACHINE_TAG);
        hash.update(WIRING);
        hash.update(geometry);
        hash.update(tables.to_be_bytes());
        hash.update(profile.video.ticks_per_cycle().to_be_bytes());
        hash.update(epoch(voice, profile.ecs).to_be_bytes());
        hash.update(POSITIONAL_REVISION.to_be_bytes());
        for (digest, len) in &media[..media_len] {
            hash.update(digest);
            hash.update(len.to_be_bytes());
        }
        if voice {
            hash.update(VOICE_WIRING);
        }
        if jlp.enabled() {
            hash.update(JLP_WIRING);
        }
        if profile.ecs {
            hash.update(ECS_WIRING);
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        Self {
            video: profile.video,
            latches,
            media,
            media_len,
            voice,
            ecs: profile.ecs,
            jlp,
            geometry,
            tables,
            fingerprint,
        }
    }

    const fn timing(&self) -> &'static Timing {
        match self.video {
            VideoStandard::Ntsc => &Timing::NTSC,
            VideoStandard::Pal => &Timing::PAL,
        }
    }

    /// Passes the launch identity to the state file codec.
    pub(crate) fn with_file_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        let tables = self.tables.to_be_bytes();
        let mut fields = [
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
                bytes: &tables,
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
        let mut field_len = 3;
        if self.jlp.enabled() {
            fields[field_len] = IdentityField {
                name: "jlp board",
                bytes: JLP_WIRING,
            };
            field_len += 1;
        }
        if self.voice {
            fields[field_len] = IdentityField {
                name: "slot module",
                bytes: VOICE_WIRING,
            };
            field_len += 1;
        }
        if self.ecs {
            fields[field_len] = IdentityField {
                name: "ECS",
                bytes: ECS_WIRING,
            };
            field_len += 1;
        }
        let manifest = self.media.map(|(hash, len)| Medium { hash, len });
        f(&Identity {
            major: 0,
            release: u32::from(epoch(self.voice, self.ecs)),
            power: POWER,
            fields: &fields[..field_len],
            manifest: &manifest[..self.media_len],
        })
    }
}

/// The STIC: its registers and its position in the frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
struct VideoScalars {
    #[id(1)]
    registers: Registers,
    #[id(2)]
    frame: FrameState,
}

/// Every scalar of the machine, one instance per unit.
#[derive(Clone, Copy, Pod)]
pub struct Scalars {
    #[id(1)]
    board: BoardScalars,
    #[id(2)]
    cpu: Snapshot,
    #[id(3)]
    video: VideoScalars,
    #[id(4)]
    sound: AySnapshot,
    #[id(5)]
    slot: Latches,
    #[id(6)]
    left: Contacts,
    #[id(7)]
    right: Contacts,
    #[id(8)]
    audio: PsgMixer,
    /// Present exactly when the Intellivoice is attached.
    #[id(9)]
    voice: Option<VoiceScalars>,
    /// Present exactly when the cartridge carries a JLP board.
    #[id(10)]
    jlp: Option<JlpScalars>,
    #[id(11)]
    ecs: Option<EcsScalars>,
}

/// Visits every instance in ADR-0050 §3 path order.
macro_rules! instances {
    ($visit:ident, $jlp:block, $ecs:block, $voice:block) => {
        $visit!(board, BoardScalars, BOARD_PATH, BOARD_CHUNK, BOARD_VERSION);
        $visit!(cpu, Snapshot, CPU_PATH, *b"IVCP", 1_u16);
        $visit!(video, VideoScalars, VIDEO_PATH, *b"IVST", 1_u16);
        $visit!(sound, AySnapshot, SOUND_PATH, *b"AY38", 1_u16);
        $visit!(slot, Latches, SLOT_PATH, *b"IVSL", 1_u16);
        $jlp
        $ecs
        $voice
        $visit!(left, Contacts, LEFT_PATH, *b"IVHC", 1_u16);
        $visit!(right, Contacts, RIGHT_PATH, *b"IVHC", 1_u16);
        $visit!(audio, PsgMixer, AUDIO_PATH, *b"IVAU", 1_u16);
    };
}

/// Every field of [`Scalars`] except optional pass-through modules and JLP.
macro_rules! always_present {
    ($action:ident, $s:ident, $io:ident) => {
        always_present!(@$action $s $io board cpu video sound slot left right audio)
    };
    (@put $s:ident $io:ident $($field:ident)*) => { $($s.$field.put($io);)* };
    (@get $s:ident $io:ident $($field:ident)*) => { $($s.$field.get($io)?;)* };
}

/// Describes every instance in path order, including fitted expansions.
fn describe<W: Put>(w: &mut W, jlp: bool, ecs: bool, voice: bool) {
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
    instances!(
        describe,
        {
            if jlp {
                let Schema { tag, version, .. } = JLP_SCHEMA;
                instance::<JlpScalars, W>(w, JLP_PATH, tag, version);
            }
        },
        {
            if ecs {
                let Schema { tag, version, .. } = ECS_SCHEMA;
                instance::<Ecs, W>(w, ECS_PATH, tag, version);
                instance::<AySnapshot, W>(w, PSG_PATH, *b"AY38", 1);
            }
        },
        {
            if voice {
                let Schema { tag, version, .. } = VOICE_SCHEMA;
                instance::<VoiceModuleScalars, W>(w, VOICE_PATH, tag, version);
                let Schema { tag, version, .. } = SPEECH_SCHEMA;
                instance::<Sp0256, W>(w, SPEECH_PATH, tag, version);
            }
        }
    );
}

impl Machine {
    /// Identity of this launch for the kernel's state envelope.
    #[must_use]
    pub const fn identity(&self) -> MachineIdentity<'static> {
        MachineIdentity {
            fingerprint: self.params().fingerprint,
            behaviour_epoch: epoch(self.params().voice, self.params().ecs) as u32,
            tables: self.params().tables,
            continuations: &[],
            host_event_capacity: 0,
        }
    }

    /// Captures every scalar of the machine.
    #[must_use]
    pub fn scalars(&self) -> Scalars {
        let board = self.board();
        Scalars {
            board: board.scalars(),
            cpu: self.cpu().snapshot(),
            video: VideoScalars {
                registers: *board.stic(),
                frame: *board.frame(),
            },
            sound: board.sound().snapshot(),
            slot: board.cartridge().map_or(Latches::COLD, Cartridge::latches),
            left: board.controllers[LEFT],
            right: board.controllers[RIGHT],
            audio: board.mixer(),
            voice: board.voice().map(Voice::scalars),
            jlp: board.cartridge().and_then(Cartridge::jlp),
            ecs: board.ecs().map(EcsUnit::scalars),
        }
    }
}

impl Stateful for Machine {
    type Scalars = Scalars;
    type Config = Parameters;

    const CHUNK: [u8; 4] = BOARD_CHUNK;
    const VERSION: u16 = BOARD_VERSION;

    fn config(&self) -> &Parameters {
        self.params()
    }

    fn save_scalars(&self, out: &mut Scalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, s: &Scalars) {
        self.restore_cpu(&s.cpu).expect("validated processor");
        let board = self.board_mut();
        board
            .restore(
                &s.board,
                &s.video.registers,
                &s.video.frame,
                &s.sound,
                s.audio,
                s.voice,
            )
            .expect("validated sound chip");
        board.controllers[LEFT] = s.left;
        board.controllers[RIGHT] = s.right;
        if let (Some(ecs), Some(saved)) = (board.ecs_mut(), &s.ecs) {
            ecs.unit = saved.unit;
            ecs.sound.restore(&saved.sound).expect("validated ECS PSG");
        }
        if let Some(cartridge) = board.cartridge_mut() {
            cartridge.set_latches(s.slot);
            cartridge.set_jlp(s.jlp);
        }
    }

    fn validate(s: &Scalars, params: &Parameters) -> Result<(), StateError> {
        s.cpu.validate()?;
        s.video.registers.validate()?;
        s.video.frame.validate(params.timing())?;
        s.sound.validate_for(AyVariant::Ay38914)?;
        if let Some(ecs) = &s.ecs {
            ecs.sound.validate_for(AyVariant::Ay38914)?;
            if !ecs.unit.is_valid() || ecs.sound.prescaler != s.sound.prescaler {
                return Err(StateError::InvalidScalar);
            }
        }
        if let Some(voice) = &s.voice {
            voice.validate()?;
        }
        if let Some(jlp) = &s.jlp {
            jlp.validate(params.jlp)?;
        }
        // The board waits for the reset address up to the second cycle of the
        // reset sequence, and at no other time.
        let micro = s.cpu.micro;
        let vector_due = micro.activity == Activity::Reset && micro.step <= 1;
        if s.voice.is_some() != params.voice
            || s.ecs.is_some() != params.ecs
            || s.jlp.is_some() != params.jlp.enabled()
            || s.board.reset_vector != vector_due
            || !params.latches.allows(&s.slot)
            || !s.left.is_valid()
            || !s.right.is_valid()
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_cut(s: &Scalars, params: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, params)?;
        let video = params.video;
        let ticks_per_cycle = video.ticks_per_cycle();
        let cycles = cut.edge / ticks_per_cycle;
        // Neither a reset nor anything else stops the STIC, and the prescaler
        // of the sound chip has counted two clocks a cycle since power-on.
        let frame = cycles % u64::from(params.timing().cycles_per_frame());
        if !valid_cut(video, cut)
            || cut.edge % ticks_per_cycle != 0
            || s.board.cycles != cycles
            || u64::from(s.video.frame.cycle) != frame
            || u64::from(s.sound.prescaler) != cycles * 2 % 16
            || !mixer_valid(&s.audio, cut.edge, video.ticks_per_second())
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        if let Some(cartridge) = self.board().cartridge() {
            cartridge.visit_blocks(&mut f);
        }
        if let Some(ecs) = self.board().ecs() {
            f(&ecs.ram);
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        if let Some(cartridge) = self.board_mut().cartridge_mut() {
            cartridge.visit_blocks_mut(&mut f);
        }
        if let Some(ecs) = self.board_mut().ecs_mut() {
            f(&mut ecs.ram);
        }
    }

    fn describe_instances<W: Put>(w: &mut W) {
        describe(w, false, false, false);
    }

    fn describe_positional<W: Put>(&self, w: &mut W) {
        w.put(&MACHINE_TAG);
        POSITIONAL_REVISION.put(w);
        let p = self.params();
        describe(w, p.jlp.enabled(), p.ecs, p.voice);
    }

    fn positional_scalar_len(&self) -> usize {
        let fitted_voice = if self.params().voice {
            VoiceScalars::WIRE_LEN
        } else {
            0
        };
        let fitted_jlp = if self.params().jlp.enabled() {
            JlpScalars::WIRE_LEN
        } else {
            0
        };
        let fitted_ecs = if self.params().ecs {
            EcsScalars::WIRE_LEN
        } else {
            0
        };
        Scalars::WIRE_LEN
            - <Option<VoiceScalars>>::WIRE_LEN
            - <Option<JlpScalars>>::WIRE_LEN
            - <Option<EcsScalars>>::WIRE_LEN
            + fitted_voice
            + fitted_jlp
            + fitted_ecs
    }

    fn put_positional<W: Put>(&self, s: &Scalars, w: &mut W) {
        always_present!(put, s, w);
        if let Some(jlp) = &s.jlp {
            jlp.put(w);
        }
        if let Some(voice) = &s.voice {
            voice.put(w);
        }
        if let Some(ecs) = &s.ecs {
            ecs.put(w);
        }
    }

    fn get_positional<R: Get>(&self, s: &mut Scalars, r: &mut R) -> Result<(), StateError> {
        always_present!(get, s, r);
        s.jlp = self.board().cartridge().and_then(Cartridge::jlp);
        if let Some(jlp) = &mut s.jlp {
            jlp.get(r)?;
        }
        s.voice = self.board().voice().map(Voice::scalars);
        if let Some(voice) = &mut s.voice {
            voice.get(r)?;
        }
        s.ecs = self.board().ecs().map(EcsUnit::scalars);
        if let Some(ecs) = &mut s.ecs {
            ecs.get(r)?;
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
            {
                if let Some(jlp) = &s.jlp {
                    let (path, tag) = (JLP_PATH, JLP_SCHEMA.tag);
                    f(path, tag, top_state::scalar_hash(path, tag, jlp));
                }
            },
            {
                if let Some(ecs) = &s.ecs {
                    let (path, tag) = (ECS_PATH, ECS_SCHEMA.tag);
                    f(path, tag, top_state::scalar_hash(path, tag, &ecs.unit));
                    let (path, tag) = (PSG_PATH, *b"AY38");
                    f(path, tag, top_state::scalar_hash(path, tag, &ecs.sound));
                }
            },
            {
                if let Some(voice) = &s.voice {
                    let (path, tag) = (VOICE_PATH, VOICE_SCHEMA.tag);
                    f(path, tag, top_state::scalar_hash(path, tag, &voice.module));
                    let (path, tag) = (SPEECH_PATH, SPEECH_SCHEMA.tag);
                    f(path, tag, top_state::scalar_hash(path, tag, &voice.speech));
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
            {
                if let Some(jlp) = &mut s.jlp {
                    visitor.instance(JLP_PATH, &JLP_SCHEMA, jlp)?;
                }
            },
            {
                if let Some(ecs) = &mut s.ecs {
                    visitor.instance(ECS_PATH, &ECS_SCHEMA, &mut ecs.unit)?;
                    visitor.instance(
                        PSG_PATH,
                        &Schema {
                            tag: *b"AY38",
                            version: 1,
                            previous: None,
                        },
                        &mut ecs.sound,
                    )?;
                }
            },
            {
                if let Some(voice) = &mut s.voice {
                    visitor.instance(VOICE_PATH, &VOICE_SCHEMA, &mut voice.module)?;
                    visitor.instance(SPEECH_PATH, &SPEECH_SCHEMA, &mut voice.speech)?;
                }
            }
        );
        Ok(())
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
