// SPDX-License-Identifier: MPL-2.0
//! Canonical traversal in instance-path order (ADR-0033 §6).

use alloc::vec::Vec;

use sha2::{Digest, Sha256};
use top_audio::pce::{OutputPath, PceMixer};
use top_huc6270::{Vdc, vce::Vce};
use top_huc6280::{Cpu, Phase, Snapshot};
use top_hucpsg::{Psg, PsgScalars};
use top_state::{
    Form, Get, MachineIdentity, MemBlock, MemId, Pod, Put, Scratch, StateError, Stateful,
    file::{
        self, Directory, Error, FileMachine, Identity, IdentityField, LoadReport, MediaPolicy,
        Medium, PowerOn, Schema, Visitor,
    },
};
use top_time::{PceTimebase as Grid, Time};

use super::{
    PceController,
    board::{self, MASTER, Machine, Pce, PceError, PceHostInput, QUEUE},
    cd::{
        self, AdpcmView, CdBoard, adpcm,
        board::{BRAM_CHUNK, BRAM_PATH, BramState, SUPER_CHUNK, SUPER_PATH, SUPER_RAM, SuperState},
    },
    debug::cpu_timing,
    expansion::{CdState, Expansion},
    input::{self, PadState, PceButtons, port::PortState},
    mapper::{self, CardState},
    profile::PceProfile,
    sound::{self, SoundState},
    video::{self, Clock, Raster, Saved, VceImage, VdcImage, Video},
};
use crate::System;

const ROOT: [u8; 4] = *b"PCEB";
const CPU_PATH: [u8; 4] = *b"CPU0";
const VERSION: u16 = 1;
/// `PCIO` for every topology but the CORE1 pad.
const PORT_VERSION: u16 = 2;
const EPOCH: u32 = 1;
const CD_EPOCH: u32 = 2;
const CD_POLICY: &[u8] = b"PCE CD data and audio v2";
const SINGLE_POLICY: &[u8] = b"PCE single VDC/VCE v1; master lattice; tie order 1; VCE tap 1";
const LIVE_VIDEO_VERSION: u16 = 2;
// HuC6280 action lock and XXH64 of current continuation digests in form order.
const CPU_BEHAVIOUR: u64 = 0x426c_f053_f184_8316;
const CPU_CONTRACT: u64 = 0xf7d3_bc49_7674_f6e7;

pub struct Parameters {
    pub(super) profile: PceProfile,
    single_video: bool,
    media: Vec<Medium>,
    pub(super) cd: Option<CdBoard>,
    table: [u8; 8],
}

impl Parameters {
    pub(super) fn new(profile: PceProfile, bytes: &[u8], single_video: bool) -> Self {
        Self {
            profile,
            single_video,
            media: alloc::vec![Medium {
                hash: Sha256::digest(bytes).into(),
                len: bytes.len() as u64,
            }],
            cd: None,
            table: board::TABLE.fingerprint().to_be_bytes(),
        }
    }

    const fn policy(&self) -> &'static [u8] {
        if self.single_video {
            SINGLE_POLICY
        } else {
            board::POLICY
        }
    }

    pub(super) fn install_cd(
        &mut self,
        board: CdBoard,
        discs: &[crate::CdMedia],
    ) -> Result<(), PceError> {
        if discs.len() > usize::from(u8::MAX) + 1 {
            return Err(PceError::CdMedia);
        }
        for disc in discs {
            self.media
                .push(cd::board::medium(disc).ok_or(PceError::CdMedia)?);
        }
        self.cd = Some(board);
        Ok(())
    }

    pub(super) fn disc_count(&self) -> usize {
        self.media.len() - 1
    }

    /// The configuration's power-on mixer.
    pub(super) fn mixer(&self) -> PceMixer {
        let path = self.cd.map_or(OutputPath::Card, |cd| cd.unit.output());
        PceMixer::power_on(sound::revision(self.profile), path)
    }

    fn has_super_ram(&self) -> bool {
        self.cd.and_then(CdBoard::super_provider).is_some()
    }

    fn parts(&self) -> [u8; 9] {
        let mut parts = self.profile.identity();
        if let Some(cd) = self.cd {
            parts[6] = cd.unit as u8;
            parts[7] = cd.firmware as u8;
        }
        parts
    }

    fn fingerprint(&self) -> [u8; 16] {
        let medium = &self.media[0];
        let mut digest = Sha256::new();
        digest.update(self.policy());
        digest.update(sound::POLICY);
        digest.update(self.table);
        digest.update(CPU_BEHAVIOUR.to_be_bytes());
        digest.update(CPU_CONTRACT.to_be_bytes());
        digest.update(self.parts());
        if !self.profile.controller.is_digital() {
            digest.update(self.profile.controller.slots().map(|device| device as u8));
        }
        digest.update(self.profile.boot_seed.to_be_bytes());
        digest.update(medium.hash);
        digest.update(medium.len.to_be_bytes());
        if self.cd.is_some() {
            digest.update(CD_POLICY);
            for disc in &self.media[1..] {
                digest.update(disc.hash);
                digest.update(disc.len.to_be_bytes());
            }
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&digest.finalize()[..16]);
        fingerprint
    }

    pub(super) fn machine_identity(&self) -> MachineIdentity<'static> {
        let epoch = if self.cd.is_some() { CD_EPOCH } else { EPOCH };
        MachineIdentity {
            fingerprint: self.fingerprint(),
            behaviour_epoch: epoch + u32::from(self.single_video),
            tables: u64::from_be_bytes(self.table),
            continuations: &[CPU_CONTRACT],
            host_event_capacity: QUEUE,
        }
    }

    fn with_file<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 0,
            release: 1,
            power: PowerOn {
                seed: self.profile.boot_seed,
                ..PowerOn::default()
            },
            fields: &[
                IdentityField {
                    name: "composition",
                    bytes: self.policy(),
                },
                IdentityField {
                    name: "parts and decode",
                    bytes: &self.parts(),
                },
                IdentityField {
                    name: "PSG and mixer",
                    bytes: sound::POLICY,
                },
                IdentityField {
                    name: "Exact table",
                    bytes: &self.table,
                },
                IdentityField {
                    name: "HuC6280 behaviour",
                    bytes: &CPU_BEHAVIOUR.to_be_bytes(),
                },
                IdentityField {
                    name: "HuC6280 continuation policy",
                    bytes: &CPU_CONTRACT.to_be_bytes(),
                },
                IdentityField {
                    name: "CD behaviour",
                    bytes: CD_POLICY,
                },
            ][..6 + usize::from(self.cd.is_some())],
            manifest: &self.media,
        })
    }

    fn duplicate(&self) -> Self {
        Self {
            profile: self.profile,
            single_video: self.single_video,
            media: self
                .media
                .iter()
                .map(|m| Medium {
                    hash: m.hash,
                    len: m.len,
                })
                .collect(),
            cd: self.cd,
            table: self.table,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub(super) struct StampedInput {
    #[id(1)]
    pub tick: u64,
    #[id(2)]
    pub ordinal: u64,
    #[id(3)]
    reset: bool,
    #[id(4)]
    buttons: u8,
}

impl StampedInput {
    /// A CORE1 pad level, or a reset when `pad` is absent.
    pub fn new(tick: u64, ordinal: u64, pad: Option<PceButtons>) -> Self {
        Self {
            tick,
            ordinal,
            reset: pad.is_none(),
            buttons: pad.map_or(0, |pressed| pressed.0.to_le_bytes()[0]),
        }
    }

    pub const fn input(self) -> PceHostInput {
        if self.reset {
            PceHostInput::Reset
        } else {
            PceHostInput::Pad(PceButtons(u16::from_le_bytes([self.buttons, 0])))
        }
    }
}

#[derive(Clone, Copy, Debug, Pod)]
pub(super) struct BoardState {
    #[id(1)]
    pub next_master: u64,
    #[id(2)]
    pub cpu_edge: Option<u64>,
    #[id(3)]
    pub request: Option<u64>,
    #[id(4)]
    pub seq: u32,
    #[id(5)]
    pub irq: u8,
    #[id(6)]
    pub irq_since: u64,
    #[id(7)]
    pub pending_reset: bool,
    #[id(8)]
    pub queue_len: u16,
    #[id(9)]
    pub queue: [StampedInput; QUEUE as usize],
    #[id(10)]
    pub ordinal: u64,
    #[id(11)]
    pub accepted_irq: Option<u64>,
}

impl Default for BoardState {
    fn default() -> Self {
        Self {
            next_master: 0,
            cpu_edge: None,
            request: None,
            seq: 0,
            irq: 0,
            irq_since: 0,
            pending_reset: false,
            queue_len: 0,
            queue: [StampedInput::default(); QUEUE as usize],
            ordinal: 0,
            accepted_irq: None,
        }
    }
}

impl BoardState {
    pub const fn queued(&self) -> usize {
        self.queue_len as usize
    }

    pub fn next_host(&self) -> Option<u64> {
        (self.queue_len != 0).then_some(self.queue[0].tick)
    }

    pub fn next_host_ordinal(&self, at: u64) -> Option<u64> {
        (self.next_host() == Some(at)).then_some(self.queue[0].ordinal)
    }

    pub fn take_host(&mut self, at: u64) -> Option<StampedInput> {
        if self.next_host() != Some(at) {
            return None;
        }
        let event = self.queue[0];
        let len = self.queued();
        self.queue.copy_within(1..len, 0);
        self.queue[len - 1] = StampedInput::default();
        self.queue_len -= 1;
        Some(event)
    }

    fn valid_queue(&self, cut: u64) -> bool {
        let Some((live, padding)) = self.queue.split_at_checked(self.queued()) else {
            return false;
        };
        padding.iter().all(|e| *e == StampedInput::default())
            && live.iter().enumerate().all(|(index, event)| {
                event.tick >= cut
                    && Machine::live_cut(event.tick)
                    && Machine::live_cut(event.tick + 1)
                    && event.ordinal < self.ordinal
                    && (!event.reset || event.buttons == 0)
                    && live[..index]
                        .iter()
                        .all(|prior| prior.ordinal != event.ordinal)
            })
            && live
                .windows(2)
                .all(|pair| (pair[0].tick, pair[0].ordinal) < (pair[1].tick, pair[1].ordinal))
    }
}

#[derive(Clone, Copy, Pod)]
struct CoreScalars {
    #[id(1)]
    card: CardState,
    #[id(2)]
    cpu: Snapshot,
    #[id(3)]
    input: PadState,
    #[id(4)]
    mix: SoundState,
    #[id(5)]
    board: BoardState,
    #[id(6)]
    video: Raster,
    #[id(7)]
    cd: Option<CdState>,
    #[id(8)]
    bram: BramState,
    #[id(10)]
    psg: PsgScalars,
    #[id(11)]
    adpcm: AdpcmView,
    #[id(12)]
    super_ram: SuperState,
    #[id(13)]
    port: PortState,
}

/// Whole-board scalar snapshot. Device instances keep their own codecs.
#[derive(Clone, Copy, Pod)]
pub struct PceScalars {
    #[id(1)]
    core: CoreScalars,
    #[id(2)]
    single: Option<Saved>,
}

// Instance-path order. The socket's chunk is `PCIO` v1 for the CORE1 pad and
// v2 for a port topology. Exactly one of the two is present.
macro_rules! instances {
    ($visit:ident, $configured:expr, $super_ram:expr, $digital:expr) => {
        if $configured {
            $visit!(adpcm, AdpcmView, adpcm::PATH, adpcm::CHUNK, VERSION);
            $visit!(bram, BramState, BRAM_PATH, BRAM_CHUNK, VERSION);
        }
        $visit!(
            card,
            CardState,
            mapper::PATH,
            mapper::CHUNK,
            mapper::VERSION
        );
        if $configured {
            $visit!(cd, CdState, cd::PATH, cd::CHUNK, VERSION);
        }
        $visit!(cpu, Snapshot, CPU_PATH, Cpu::CHUNK, Cpu::VERSION);
        if $digital {
            $visit!(input, PadState, input::PATH, input::CHUNK, VERSION);
        } else {
            $visit!(port, PortState, input::PATH, input::CHUNK, PORT_VERSION);
        }
        $visit!(mix, SoundState, sound::PATH, sound::CHUNK, sound::VERSION);
        $visit!(board, BoardState, board::PATH, ROOT, VERSION);
        $visit!(psg, PsgScalars, Psg::PATH, Psg::CHUNK, Psg::VERSION);
        if $super_ram {
            $visit!(super_ram, SuperState, SUPER_PATH, SUPER_CHUNK, VERSION);
        }
    };
}

macro_rules! append_video {
    ($visit:ident, $single:expr) => {
        if $single {
            $visit!(live vce, VceImage, video::VCE_PATH, Vce::CHUNK_ID, Vce::CHUNK_VERSION);
            $visit!(live vdc, VdcImage, video::VDC_PATH, Vdc::CHUNK_ID, Vdc::CHUNK_VERSION);
            $visit!(live clock, Clock, video::PATH, video::CHUNK, LIVE_VIDEO_VERSION);
        } else {
            $visit!(video, Raster, video::PATH, video::CHUNK, VERSION);
        }
    };
}

impl Machine {
    pub(super) fn scalars(&self) -> PceScalars {
        let cd = self.devices.expansion.installed_cd();
        let (input, port) = self.devices.input.save();
        let core = CoreScalars {
            card: self.devices.card.save(),
            cpu: self.cpu.snapshot(),
            input,
            port,
            mix: self.devices.sound.save(),
            board: self.board,
            video: self.devices.video.save(),
            cd: cd.map(super::expansion::CdExpansion::save),
            bram: cd.map_or_else(BramState::default, |cd| cd.gate),
            adpcm: cd.map_or_else(AdpcmView::default, |cd| cd.adpcm.state),
            super_ram: cd
                .and_then(|cd| cd.super_ram.as_ref())
                .map_or_else(SuperState::default, |ram| ram.state),
            psg: self.devices.sound.save_psg(),
        };
        PceScalars {
            core,
            single: self.devices.video.chips().map(video::Single::save),
        }
    }
}

impl Stateful for Machine {
    type Scalars = PceScalars;
    type Config = Parameters;
    const CHUNK: [u8; 4] = ROOT;
    const VERSION: u16 = VERSION;

    fn config(&self) -> &Parameters {
        &self.params
    }

    fn save_scalars(&self, out: &mut PceScalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, s: &PceScalars) {
        let core = &s.core;
        self.devices.card.load(core.card);
        self.cpu.load_scalars(&core.cpu);
        self.devices.input.load(core.input, &core.port);
        self.devices.sound.load(core.mix, &core.psg);
        if let Expansion::Cd(cd) = &mut self.devices.expansion {
            cd.restore(
                core.cd.as_ref().expect("validated CD state"),
                core.bram,
                core.adpcm,
                core.super_ram,
            );
        }
        if let (Some(chips), Some(saved)) = (self.devices.video.chips_mut(), &s.single) {
            chips.load(saved);
        } else {
            self.devices.video = Video::Blank(core.video);
        }
        self.board = core.board;
    }

    fn validate(s: &PceScalars, config: &Parameters) -> Result<(), StateError> {
        let core = &s.core;
        Cpu::validate(&core.cpu, &())?;
        let controller = config.profile.controller;
        let socket = if controller.is_digital() {
            core.input.pins <= 3 && core.port == PortState::default()
        } else {
            // Ticks and ordinals are bounded against the cut in `validate_cut`.
            core.input == PadState::default() && core.port.topology == controller.code()
        };
        core.mix
            .validate(&core.psg, config.profile, config.mixer())?;
        if !core.card.fits(config.profile.mapper)
            || !socket
            || s.single.is_some() != config.single_video
            || core.cd.is_some() != config.cd.is_some()
            || !core.super_ram.valid(config.cd)
        {
            return Err(StateError::InvalidScalar);
        }
        let irq_mask = u8::from(config.cd.is_some()) | (u8::from(config.single_video) << 1);
        if core.board.irq & !irq_mask != 0 || (irq_mask == 0 && core.board.irq_since != 0) {
            return Err(StateError::InvalidScalar);
        }
        if let Some(live) = &s.single {
            if core.video != Raster::default() {
                return Err(StateError::InvalidScalar);
            }
            live.validate(core.board.next_master, core.board.irq)?;
        }
        Ok(())
    }

    fn validate_cut(s: &PceScalars, config: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, config)?;
        let edge = Grid::edge(cut).map_err(|_| StateError::InvalidScalar)?;
        let board = &s.core.board;
        if !Machine::live_cut(edge)
            || Grid::align(edge, MASTER, 0) != Some(board.next_master)
            || board.cpu_edge != board.next_master.checked_sub(Grid::MASTER)
            || (s.single.is_none() && !s.core.video.valid(edge))
            || (edge == 0 && board.irq_since != 0)
            || (edge != 0 && board.irq_since >= edge)
            || !s
                .core
                .mix
                .valid_cut(&s.core.psg, config.profile, config.mixer(), edge)
            || !board.valid_queue(edge)
            || !s.valid_expansion(config, edge)
            || !s.valid_port(config.profile.controller, edge)
            || !s.valid_cpu_cut(edge)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        const _: () = assert!(MemId::ordered(&[
            adpcm::RAM,
            cd::board::BRAM,
            mapper::RAM,
            cd::board::WORK,
            cd::board::STAGED,
            board::WRAM,
            sound::WAVE,
            SUPER_RAM,
            video::PALETTE,
            video::VRAM,
            video::SATB,
        ]));
        if let Expansion::Cd(cd) = &self.devices.expansion {
            f(&cd.adpcm.ram);
            f(&cd.bram);
        }
        if let Some(ram) = self.devices.card.ram() {
            f(ram);
        }
        if let Expansion::Cd(cd) = &self.devices.expansion {
            f(&cd.work);
            f(&cd.drive.staged);
        }
        f(&self.devices.wram);
        self.devices.sound.psg().blocks(&mut f);
        if let Some(ram) = self
            .devices
            .expansion
            .installed_cd()
            .and_then(|cd| cd.super_ram.as_ref())
        {
            f(&ram.ram);
        }
        if let Some(video) = self.devices.video.chips() {
            video.blocks(f);
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        if let Expansion::Cd(cd) = &mut self.devices.expansion {
            f(&mut cd.adpcm.ram);
            f(&mut cd.bram);
        }
        if let Some(ram) = self.devices.card.ram_mut() {
            f(ram);
        }
        if let Expansion::Cd(cd) = &mut self.devices.expansion {
            f(&mut cd.work);
            f(&mut cd.drive.staged);
        }
        f(&mut self.devices.wram);
        self.devices.sound.psg_mut().blocks_mut(&mut f);
        if let Expansion::Cd(cd) = &mut self.devices.expansion
            && let Some(ram) = &mut cd.super_ram
        {
            f(&mut ram.ram);
        }
        if let Some(video) = self.devices.video.chips_mut() {
            video.blocks_mut(f);
        }
    }

    fn validate_block_wire(
        &self,
        id: MemId,
        wire: &[u8],
        s: &PceScalars,
        cut: Time,
    ) -> Result<(), StateError> {
        if id == sound::WAVE {
            self.devices
                .sound
                .psg()
                .validate_block_wire(id, wire, &s.core.psg, cut)
        } else if id == video::PALETTE && !wire.chunks_exact(2).all(|word| word[1] <= 1) {
            Err(StateError::InvalidScalar)
        } else {
            Ok(())
        }
    }

    fn describe_instances<W: Put>(w: &mut W) {
        describe_instances(w, false, false, false, true);
    }

    fn describe_positional<W: Put>(&self, w: &mut W) {
        w.put(b"PCEP");
        describe_instances(
            w,
            self.params.cd.is_some(),
            self.params.has_super_ram(),
            self.params.single_video,
            self.params.profile.controller.is_digital(),
        );
    }

    fn positional_scalar_len(&self) -> usize {
        let mut len = 0;
        macro_rules! count {
            ($($field:ident)+, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                len += <$ty>::WIRE_LEN;
            };
        }
        instances!(
            count,
            self.params.cd.is_some(),
            self.params.has_super_ram(),
            self.params.profile.controller.is_digital()
        );
        append_video!(count, self.params.single_video);
        len
    }

    fn put_positional<W: Put>(&self, s: &PceScalars, w: &mut W) {
        macro_rules! put {
            (cd, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                s.core.cd.as_ref().expect("installed CD state").put(w);
            };
            (live $field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                s.single
                    .as_ref()
                    .expect("installed video state")
                    .$field
                    .put(w);
            };
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                s.core.$field.put(w);
            };
        }
        instances!(
            put,
            self.params.cd.is_some(),
            self.params.has_super_ram(),
            self.params.profile.controller.is_digital()
        );
        append_video!(put, self.params.single_video);
    }

    fn get_positional<R: Get>(&self, s: &mut PceScalars, r: &mut R) -> Result<(), StateError> {
        s.core.cd = self
            .devices
            .expansion
            .installed_cd()
            .map(super::expansion::CdExpansion::save);
        s.single = self.params.single_video.then(Saved::default);
        s.core.video = Raster::default();
        // Only one of the two socket forms is on the wire.
        s.core.input = PadState::default();
        s.core.port = PortState::default();
        macro_rules! get {
            (cd, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                s.core.cd.as_mut().expect("installed CD state").get(r)?;
            };
            (live $field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                s.single
                    .as_mut()
                    .expect("installed video state")
                    .$field
                    .get(r)?;
            };
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                s.core.$field.get(r)?;
            };
        }
        instances!(
            get,
            self.params.cd.is_some(),
            self.params.has_super_ram(),
            self.params.profile.controller.is_digital()
        );
        append_video!(get, self.params.single_video);
        Ok(())
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &PceScalars, mut f: F) {
        macro_rules! hash {
            (cd, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                f(
                    $path,
                    $tag,
                    top_state::scalar_hash(
                        $path,
                        $tag,
                        s.core.cd.as_ref().expect("installed CD state"),
                    ),
                );
            };
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                f(
                    $path,
                    $tag,
                    top_state::scalar_hash($path, $tag, &s.core.$field),
                );
            };
            (live $field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                f(
                    $path,
                    $tag,
                    top_state::scalar_hash(
                        $path,
                        $tag,
                        &s.single.as_ref().expect("installed video state").$field,
                    ),
                );
            };
        }
        instances!(
            hash,
            s.core.cd.is_some(),
            s.core.super_ram.present(),
            s.core.port.topology == 0
        );
        append_video!(hash, s.single.is_some());
    }
}

fn describe_instances<W: Put>(
    w: &mut W,
    cd: bool,
    super_ram: bool,
    single_video: bool,
    digital: bool,
) {
    macro_rules! describe {
        ($($field:ident)+, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
            w.put(&$path);
            w.put(&$tag);
            $version.put(w);
            <$ty>::describe(w);
        };
    }
    instances!(describe, cd, super_ram, digital);
    append_video!(describe, single_video);
}

impl PceScalars {
    fn valid_expansion(&self, config: &Parameters, edge: u64) -> bool {
        let Some(cd) = &self.core.cd else {
            return true;
        };
        let board = &self.core.board;
        self.core.adpcm.valid(edge)
            && cd.valid(edge, config.disc_count(), board.ordinal)
            && cd.queued().len() + board.queued() <= usize::from(QUEUE)
            && cd.queued().iter().all(|e| {
                board.queue[..board.queued()]
                    .iter()
                    .all(|p| p.ordinal != e.ordinal)
            })
            && (if edge == 0 {
                board.irq == 0 && board.irq_since == 0
            } else {
                board.irq_since < edge
            })
    }

    /// The port against its topology, and against the queue bounds and
    /// acceptance ordinals it shares with the board and the disc tray.
    fn valid_port(&self, controller: PceController, cut: u64) -> bool {
        if controller.is_digital() {
            return true;
        }
        let board = &self.core.board;
        let queued = &board.queue[..board.queued()];
        let tray = self.core.cd.as_ref().map_or(&[][..], |cd| cd.queued());
        self.core.port.valid(controller, cut, board.ordinal)
            && (cut != 0 || self.core.port.pristine(controller))
            && board.queued() + tray.len() + self.core.port.queued() <= usize::from(QUEUE)
            && self.core.port.events().iter().all(|event| {
                Machine::live_cut(event.tick)
                    && Machine::live_cut(event.tick + 1)
                    && queued.iter().all(|other| other.ordinal != event.ordinal)
                    && tray.iter().all(|other| other.ordinal != event.ordinal)
            })
    }

    fn valid_cpu_cut(&self, cut: u64) -> bool {
        let board = &self.core.board;
        if cut == 0 {
            return self.core.cpu == Snapshot::default()
                && board.request.is_none()
                && board.seq == 0
                && !board.pending_reset
                && board.accepted_irq.is_none()
                && self.core.card.latch == 0
                && self.core.input == PadState::default();
        }
        let mut cpu = Cpu::default();
        cpu.load_scalars(&self.core.cpu);
        let Some(last) = board.cpu_edge else {
            return false;
        };
        if !matches!(
            cpu.phase(),
            Phase::Nominal | Phase::ReadWait | Phase::WriteWait | Phase::Contention
        ) || board.pending_reset && cut <= last + 1
        {
            return false;
        }
        let (remaining, post_wait, interrupt) = cpu_timing(&self.core.cpu);
        let request_ok = match (board.request, cpu.pending_access()) {
            (Some(start), Some(access)) if start <= last && start % Grid::MASTER == 0 => {
                let elapsed = (last - start) / Grid::MASTER;
                let clocks = elapsed + u64::from(remaining);
                let nominal = u64::from(cpu.speed().ticks());
                match cpu.phase() {
                    Phase::Nominal => clocks == nominal,
                    Phase::ReadWait => {
                        let wait = u64::from(access.video_wait(cpu.speed()));
                        wait != 0 && clocks == nominal + wait
                    }
                    Phase::Contention => {
                        let wait = u64::from(access.video_wait(cpu.speed()));
                        let initial = nominal
                            + if matches!(access.direction, top_huc6280::Direction::Read) {
                                wait
                            } else {
                                0
                            };
                        self.single.is_some()
                            && wait != 0
                            && (1..=3).contains(&remaining)
                            && clocks
                                .checked_sub(initial)
                                .is_some_and(|retry| retry != 0 && retry % 3 == 0)
                    }
                    _ => false,
                }
            }
            (None, None) => true,
            _ => false,
        };
        let deferred_wait = cpu
            .pending_access()
            .filter(|access| {
                cpu.phase() == Phase::Contention
                    && matches!(access.direction, top_huc6280::Direction::Write(_))
            })
            .map_or(0, |access| access.video_wait(cpu.speed()));
        request_ok
            && remaining <= u32::from(cpu.speed().ticks())
            && post_wait == deferred_wait
            && board.accepted_irq.is_some() == interrupt
            && board
                .accepted_irq
                .is_none_or(|at| at <= last && at % Grid::MASTER == 0)
    }
}

impl FileMachine for Machine {
    fn visit<V: Visitor>(s: &mut PceScalars, visitor: &mut V) -> Result<(), Error> {
        visit_instances(s, visitor, false, false, false)
    }

    fn visit_configured<V: Visitor>(
        &self,
        s: &mut PceScalars,
        visitor: &mut V,
    ) -> Result<(), Error> {
        visit_instances(
            s,
            visitor,
            self.params.cd.is_some(),
            self.params.has_super_ram(),
            self.params.single_video,
        )
    }

    fn needs_block_wire(&self, id: MemId) -> bool {
        id == sound::WAVE || id == video::PALETTE
    }
}

fn visit_instances<V: Visitor>(
    s: &mut PceScalars,
    visitor: &mut V,
    configured: bool,
    super_ram: bool,
    single_video: bool,
) -> Result<(), Error> {
    macro_rules! visit {
        (card, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
            visitor.instance($path, &mapper::file_schema(), &mut s.core.card)?;
        };
        (cd, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
            visitor.instance(
                $path,
                &Schema::<$ty> {
                    tag: $tag,
                    version: $version,
                    previous: None,
                },
                s.core
                    .cd
                    .as_mut()
                    .ok_or(Error::Scalar(StateError::InvalidScalar))?,
            )?;
        };
        (live $field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
            visitor.instance(
                $path,
                &Schema::<$ty> {
                    tag: $tag,
                    version: $version,
                    previous: None,
                },
                &mut s
                    .single
                    .as_mut()
                    .ok_or(Error::Scalar(StateError::InvalidScalar))?
                    .$field,
            )?;
        };
        ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
            visitor.instance(
                $path,
                &Schema::<$ty> {
                    tag: $tag,
                    version: $version,
                    previous: None,
                },
                &mut s.core.$field,
            )?;
        };
    }
    instances!(visit, configured, super_ram, s.core.port.topology == 0);
    append_video!(visit, single_video);
    Ok(())
}

/// Reusable File serializer and decode staging area for one profile.
pub struct PceFileTools {
    scratch: Scratch<Machine>,
    directory: Directory,
    pub bound: usize,
}

impl System<Pce> {
    #[must_use]
    pub const fn pce_positional_len(&self) -> usize {
        top_state::size_bound(&self.machine)
    }

    #[must_use]
    pub const fn pce_fingerprint(&self) -> [u8; 16] {
        self.machine.identity_fingerprint()
    }

    #[must_use]
    pub const fn pce_schema_digest(&self) -> u64 {
        self.machine.schema_digest()
    }

    /// # Errors
    /// Refuses a provisional cut or short output buffer.
    pub fn pce_encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        top_state::encode(&self.machine, Form::Positional, out, scratch)
    }

    /// # Errors
    /// Rejects an incompatible or malformed state before applying it.
    pub fn pce_decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        top_state::decode(&mut self.machine, Form::Positional, input, scratch)?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    /// # Errors
    /// Refuses unregistered schemas or unrepresentable state buffer sizes.
    pub fn pce_file_tools(&self) -> Result<PceFileTools, Error> {
        let mut scratch = self.state_scratch();
        let (bound, chunks) = self
            .machine
            .sys
            .params
            .with_file(|id| file::buffer_requirements(&self.machine, id, &mut scratch))?;
        Ok(PceFileTools {
            scratch,
            directory: Directory::try_new(chunks)?,
            bound,
        })
    }

    /// # Errors
    /// Refuses a provisional cut, unregistered schemas or a short output buffer.
    pub fn pce_save_file(&self, out: &mut [u8], tools: &mut PceFileTools) -> Result<usize, Error> {
        self.machine
            .sys
            .params
            .with_file(|id| file::encode(&self.machine, id, out, &mut tools.scratch))
    }

    /// # Errors
    /// Rejects an incompatible or malformed state before applying it.
    pub fn pce_load_file(
        &mut self,
        input: &[u8],
        tools: &mut PceFileTools,
    ) -> Result<LoadReport, Error> {
        let params = self.machine.sys.params.duplicate();
        let report = params.with_file(|id| {
            file::decode(
                &mut self.machine,
                id,
                input,
                &mut tools.scratch,
                &mut tools.directory,
                MediaPolicy::Require,
            )
        })?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(report)
    }
}
