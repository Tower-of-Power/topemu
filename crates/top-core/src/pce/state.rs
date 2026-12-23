// SPDX-License-Identifier: MPL-2.0
//! Canonical traversal in instance-path order (ADR-0033 §6).

use alloc::vec::Vec;

use sha2::{Digest, Sha256};
use top_audio::pce::{OutputPath, PceMixer};
use top_cart::pce::card::{
    self as mapper, CardState,
    arcade::{self, PceArcadeView},
};
use top_huc6270::{Vdc, vce::Vce, vpc::Vpc};
use top_huc6280::{Cpu, Phase, Snapshot};
use top_hucpsg::{Psg, PsgScalars};
use top_pce::{
    input::{
        self, PadState, PceButtons,
        memory_base::{self, MemoryBaseState},
        port::PortState,
    },
    profile::PceProfile,
    sound::{self, SoundState},
    video::{self, Clock, Raster, Saved, SavedSecondary, VceImage, VdcImage, Video},
};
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
    board::{self, MASTER, Machine, Pce, PceAccessories, PceError, PceHostInput, QUEUE},
    cd::{
        self, AdpcmView, CdBoard, adpcm,
        board::{BRAM_CHUNK, BRAM_PATH, BramState, SUPER_CHUNK, SUPER_PATH, SUPER_RAM, SuperState},
    },
    debug::cpu_timing,
    expansion::{CdState, Expansion},
    ld::{self, PacState},
};
use crate::System;

const ROOT: [u8; 4] = *b"PCEB";
const CPU_PATH: [u8; 4] = *b"CPU0";
const VERSION: u16 = 1;
/// `PCIO` version of a port topology.
const PORT_VERSION: u16 = 2;
const EPOCH: u32 = 1;
const CD_EPOCH: u32 = 2;
const CD_POLICY: &[u8] = b"PCE CD data and audio v2";
// Version 1 states omitted the card DRAM, so they must not load.
const ARCADE_POLICY: &[u8] = b"PCE Arcade Card ports v2";
const SINGLE_POLICY: &[u8] = b"PCE single VDC/VCE v1; master lattice; tie order 1; VCE tap 1";
const SGX_POLICY: &[u8] = b"PCE SuperGrafx v1; master lattice; VDC0 then VDC1; VPC then VCE";
const LIVE_VIDEO_VERSION: u16 = 2;
// HuC6280 action lock and XXH64 of current continuation digests in form order.
const CPU_BEHAVIOUR: u64 = 0x426c_f053_f184_8316;
const CPU_CONTRACT: u64 = 0xf7d3_bc49_7674_f6e7;

pub struct Parameters {
    pub(super) profile: PceProfile,
    single_video: bool,
    media: Vec<Medium>,
    pub(super) cd: Option<CdBoard>,
    pub(super) accessories: PceAccessories,
    ld_pictures: Option<Vec<u32>>,
    ld_card: bool,
    table: [u8; 8],
}

impl Parameters {
    pub(super) fn new(
        profile: PceProfile,
        bytes: &[u8],
        accessories: PceAccessories,
        single_video: bool,
    ) -> Self {
        Self {
            profile,
            single_video,
            media: alloc::vec![Medium {
                hash: Sha256::digest(bytes).into(),
                len: bytes.len() as u64,
            }],
            cd: None,
            ld_pictures: None,
            ld_card: false,
            accessories,
            table: board::TABLE.fingerprint().to_be_bytes(),
        }
    }

    const fn policy(&self) -> &'static [u8] {
        if self.ld_pictures.is_some() {
            b"pce-laseractive-nec-pac-v1"
        } else if self.profile.dual_video() {
            SGX_POLICY
        } else if self.single_video {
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

    pub(super) fn install_ld(&mut self, sides: &[crate::LdSide], card: Option<&[u8]>) {
        self.ld_pictures = Some(
            sides
                .iter()
                .map(|side| side.regions.total().unwrap_or_default())
                .collect(),
        );
        for (medium, side) in self.media[1..].iter_mut().zip(sides) {
            medium.hash = top_laseractive::manifest_digest(core::slice::from_ref(side));
        }
        if let Some(card) = card {
            self.media.push(Medium {
                hash: Sha256::digest(card).into(),
                len: card.len() as u64,
            });
            self.ld_card = true;
        }
    }

    pub(super) fn disc_count(&self) -> usize {
        self.media.len() - 1 - usize::from(self.ld_card)
    }

    /// The configuration's power-on mixer.
    pub(super) fn mixer(&self) -> PceMixer {
        let path = self.cd.map_or(OutputPath::Card, |cd| cd.unit.output());
        PceMixer::power_on(sound::revision(self.profile), path)
    }

    fn has_super_ram(&self) -> bool {
        self.cd.and_then(CdBoard::super_provider).is_some()
    }

    fn has_arcade(&self) -> bool {
        self.cd.is_some_and(CdBoard::has_arcade_card)
    }

    fn parts(&self) -> [u8; 9] {
        let mut parts = self.profile.identity();
        if self.accessories.memory_base {
            parts[8] |= 0x80; // Controller-port accessory, separate from pad selection.
        }
        if self.accessories.tennokoe2 {
            parts[6] = 0xff;
        }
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
        if self.has_arcade() {
            digest.update(ARCADE_POLICY);
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&digest.finalize()[..16]);
        fingerprint
    }

    pub(super) fn machine_identity(&self) -> MachineIdentity<'static> {
        let epoch = if self.cd.is_some() { CD_EPOCH } else { EPOCH };
        MachineIdentity {
            fingerprint: self.fingerprint(),
            behaviour_epoch: epoch
                + u32::from(self.ld_pictures.is_some())
                + u32::from(self.single_video)
                + u32::from(self.profile.dual_video()),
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
                IdentityField {
                    name: "Arcade Card behaviour",
                    bytes: ARCADE_POLICY,
                },
            ][..6 + usize::from(self.cd.is_some()) + usize::from(self.has_arcade())],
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
            ld_pictures: self.ld_pictures.clone(),
            ld_card: self.ld_card,
            accessories: self.accessories,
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
    /// The CORE1 pad's buttons, or `None` for a reset. Port inputs stay in the
    /// port's own queue.
    pub fn new(tick: u64, ordinal: u64, pressed: Option<PceButtons>) -> Self {
        Self {
            tick,
            ordinal,
            reset: pressed.is_none(),
            // The CORE1 pad has only the low byte.
            buttons: pressed.map_or(0, |pressed| pressed.0.to_le_bytes()[0]),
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
    bram: Option<BramState>,
    #[id(10)]
    psg: PsgScalars,
    #[id(11)]
    adpcm: AdpcmView,
    #[id(12)]
    super_ram: SuperState,
    #[id(13)]
    memory_base: Option<MemoryBaseState>,
    #[id(14)]
    arcade: PceArcadeView,
    #[id(15)]
    port: PortState,
    #[id(16)]
    pac: Option<PacState>,
}

#[derive(Clone, Copy)]
enum ExpansionLayout {
    Absent,
    Backup,
    Cd,
    SuperCd,
    LaserActive,
}

impl ExpansionLayout {
    fn new(bram: bool, cd_super_ram: Option<bool>, pac: bool) -> Self {
        match (pac, cd_super_ram, bram) {
            (true, _, _) => Self::LaserActive,
            (_, Some(true), _) => Self::SuperCd,
            (_, Some(false), _) => Self::Cd,
            (_, None, true) => Self::Backup,
            (_, None, false) => Self::Absent,
        }
    }

    fn has_cd(self) -> bool {
        matches!(self, Self::Cd | Self::SuperCd | Self::LaserActive)
    }

    fn has_bram(self) -> bool {
        !matches!(self, Self::Absent)
    }
}

#[derive(Clone, Copy)]
struct Layout {
    expansion: ExpansionLayout,
    memory_base: bool,
    card_version: u16,
    /// The CORE1 pad, as opposed to a port topology.
    digital: bool,
    arcade: bool,
}

impl Layout {
    const BASE: Self = Self {
        expansion: ExpansionLayout::Absent,
        memory_base: false,
        card_version: mapper::VERSION,
        digital: true,
        arcade: false,
    };
}

impl Parameters {
    fn layout(&self) -> Layout {
        Layout {
            expansion: ExpansionLayout::new(
                self.accessories.tennokoe2,
                self.cd.map(|_| self.has_super_ram()),
                self.ld_pictures.is_some(),
            ),
            memory_base: self.accessories.memory_base,
            card_version: mapper::version(self.profile.mapper),
            digital: self.profile.controller.is_digital(),
            arcade: self.has_arcade(),
        }
    }
}

/// Whole-board scalar snapshot. Device instances keep their own codecs.
#[derive(Clone, Copy, Pod)]
pub struct PceScalars {
    #[id(1)]
    core: CoreScalars,
    #[id(2)]
    single: Option<Saved>,
    #[id(3)]
    secondary: Option<SavedSecondary>,
}

macro_rules! instances {
    ($visit:ident, $layout:expr) => {
        let layout = $layout;
        if layout.expansion.has_cd() {
            $visit!(adpcm, AdpcmView, adpcm::PATH, adpcm::CHUNK, VERSION);
        }
        if layout.arcade {
            $visit!(arcade, PceArcadeView, arcade::PATH, arcade::CHUNK, VERSION);
        }
        if layout.expansion.has_bram() {
            $visit!(optional bram, BramState, BRAM_PATH, BRAM_CHUNK, VERSION);
        }
        $visit!(card, CardState, mapper::PATH, mapper::CHUNK, layout.card_version);
        if layout.expansion.has_cd() {
            $visit!(optional cd, CdState, cd::PATH, cd::CHUNK, VERSION);
        }
        $visit!(cpu, Snapshot, CPU_PATH, Cpu::CHUNK, Cpu::VERSION);
        // Both forms use the socket's `PCIO` chunk and exactly one is present.
        if layout.digital {
            $visit!(input, PadState, input::PATH, input::CHUNK, VERSION);
        } else {
            $visit!(port, PortState, input::PATH, input::CHUNK, PORT_VERSION);
        }
        if layout.memory_base {
            $visit!(optional memory_base, MemoryBaseState, memory_base::PATH, memory_base::CHUNK, VERSION);
        }
        if matches!(layout.expansion, ExpansionLayout::LaserActive) {
            $visit!(optional pac, PacState, ld::PATH, ld::TAG, ld::VERSION);
        }
        $visit!(mix, SoundState, sound::PATH, sound::CHUNK, sound::VERSION);
        $visit!(board, BoardState, board::PATH, ROOT, VERSION);
        $visit!(psg, PsgScalars, Psg::PATH, Psg::CHUNK, Psg::VERSION);
        if matches!(layout.expansion, ExpansionLayout::SuperCd | ExpansionLayout::LaserActive) {
            $visit!(super_ram, SuperState, SUPER_PATH, SUPER_CHUNK, VERSION);
        }
    };
}

macro_rules! append_video {
    ($visit:ident, $single:expr, $dual:expr) => {
        if $single {
            $visit!(single vce, VceImage, video::VCE_PATH, Vce::CHUNK_ID, Vce::CHUNK_VERSION);
            $visit!(single vdc, VdcImage, video::VDC_PATH, Vdc::CHUNK_ID, Vdc::CHUNK_VERSION);
            if $dual {
                $visit!(secondary vdc1, VdcImage, video::VDC1_PATH, Vdc::CHUNK_ID, Vdc::CHUNK_VERSION);
            }
            $visit!(single clock, Clock, video::PATH, video::CHUNK, LIVE_VIDEO_VERSION);
            if $dual {
                $visit!(secondary vpc, Vpc, video::VPC_PATH, Vpc::CHUNK_ID, Vpc::CHUNK_VERSION);
            }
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
            memory_base: self.devices.memory_base.as_ref().map(|base| base.state),
            card: self.devices.card.save(),
            cpu: self.cpu.snapshot(),
            input,
            port,
            mix: self.devices.sound.save(),
            board: self.board,
            video: self.devices.video.save(),
            cd: cd.map(super::expansion::CdExpansion::save),
            pac: cd.and_then(|cd| cd.drive.pac.as_ref()).map(|pac| pac.state),
            bram: self.devices.expansion.bram().map(|(_, gate)| gate),
            adpcm: cd.map_or_else(AdpcmView::default, |cd| cd.adpcm.state),
            super_ram: cd
                .and_then(|cd| cd.super_ram.as_ref())
                .map_or_else(SuperState::default, |ram| ram.state),
            arcade: cd
                .and_then(|cd| cd.arcade.as_ref())
                .map_or_else(PceArcadeView::default, |card| card.state),
            psg: self.devices.sound.save_psg(),
        };
        PceScalars {
            core,
            single: self.devices.video.chips().map(video::Fitted::save),
            secondary: self.devices.video.chips().and_then(|chips| {
                chips
                    .secondary
                    .as_ref()
                    .map(video::supergrafx::Secondary::save)
            }),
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
        match &mut self.devices.expansion {
            Expansion::Cd(cd) => {
                cd.restore(
                    core.cd.as_ref().expect("validated CD state"),
                    core.bram.expect("validated CD BRAM state"),
                    core.adpcm,
                    core.super_ram,
                    core.arcade,
                );
                let slot = cd.drive.pac_slot();
                if let Some(pac) = &mut cd.drive.pac {
                    pac.restore(core.pac.as_ref().expect("validated NEC PAC state"), slot);
                    self.devices.sound.restore_ld_audio(pac.audio());
                }
            }
            Expansion::Tennokoe2(backup) => {
                backup.gate = core.bram.expect("validated backup state");
            }
            Expansion::Absent => {}
        }
        if let Some(base) = &mut self.devices.memory_base {
            base.state = core.memory_base.expect("validated Memory Base state");
        }
        if let (Some(chips), Some(saved)) = (self.devices.video.chips_mut(), &s.single) {
            if let (Some(second), Some(saved)) = (&mut chips.secondary, &s.secondary) {
                second.load(saved);
            }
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
            || s.secondary.is_some() != config.profile.dual_video()
            || core.cd.is_some() != config.cd.is_some()
            || core.pac.is_some() != config.ld_pictures.is_some()
            || !core.super_ram.valid(config.cd)
            || !core.arcade.valid(config.has_arcade())
            || core.bram.is_some() != config.layout().expansion.has_bram()
            || core.memory_base.is_some() != config.accessories.memory_base
            || core.memory_base.is_some_and(|base| {
                // The accessory follows the lines of whichever form is fitted.
                !base.valid(if controller.is_digital() {
                    core.input.pins
                } else {
                    core.port.pins
                })
            })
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
            live.validate(core.board.next_master, core.board.irq, s.secondary.as_ref())?;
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
        const _: () = assert!(
            MemId::ordered(&[
                adpcm::RAM,
                arcade::RAM,
                cd::board::BRAM,
                mapper::RAM,
                mapper::TENNOKOE_RAM,
                cd::board::WORK,
                cd::board::STAGED,
                memory_base::RAM,
                board::WRAM,
                sound::WAVE,
                SUPER_RAM,
                video::PALETTE,
                video::VRAM,
                video::SATB,
                video::VRAM1,
                video::SATB1,
            ]),
            "unordered memory block IDs"
        );
        if let Expansion::Cd(cd) = &self.devices.expansion {
            f(&cd.adpcm.ram);
            if let Some(card) = &cd.arcade {
                f(&card.ram);
            }
        }
        if let Some((ram, _)) = self.devices.expansion.bram() {
            f(ram);
        }
        if let Some(ram) = self.devices.card.ram() {
            f(ram);
        }
        if let Expansion::Cd(cd) = &self.devices.expansion {
            f(&cd.work);
            f(&cd.drive.staged);
        }
        if let Some(base) = &self.devices.memory_base {
            f(&base.ram);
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
            if let Some(card) = &mut cd.arcade {
                f(&mut card.ram);
            }
        }
        if let Some((ram, _)) = self.devices.expansion.bram_mut() {
            f(ram);
        }
        if let Some(ram) = self.devices.card.ram_mut() {
            f(ram);
        }
        if let Expansion::Cd(cd) = &mut self.devices.expansion {
            f(&mut cd.work);
            f(&mut cd.drive.staged);
        }
        if let Some(base) = &mut self.devices.memory_base {
            f(&mut base.ram);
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
        describe_instances(w, Layout::BASE, false, false);
    }

    fn describe_positional<W: Put>(&self, w: &mut W) {
        w.put(b"PCEP");
        describe_instances(
            w,
            self.params.layout(),
            self.params.single_video,
            self.params.profile.dual_video(),
        );
    }

    fn positional_scalar_len(&self) -> usize {
        let mut len = 0;
        macro_rules! count {
            ($($prefix:ident)+, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                len += <$ty>::WIRE_LEN;
            };
        }
        instances!(count, self.params.layout());
        append_video!(
            count,
            self.params.single_video,
            self.params.profile.dual_video()
        );
        len
    }

    fn put_positional<W: Put>(&self, s: &PceScalars, w: &mut W) {
        macro_rules! put {
            (optional $field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                s.core
                    .$field
                    .as_ref()
                    .expect("installed device state")
                    .put(w);
            };
            ($group:ident $field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                s.$group
                    .as_ref()
                    .expect("installed video state")
                    .$field
                    .put(w);
            };
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                s.core.$field.put(w);
            };
        }
        instances!(put, self.params.layout());
        append_video!(
            put,
            self.params.single_video,
            self.params.profile.dual_video()
        );
    }

    fn get_positional<R: Get>(&self, s: &mut PceScalars, r: &mut R) -> Result<(), StateError> {
        let layout = self.params.layout();
        s.core.cd = layout.expansion.has_cd().then(CdState::default);
        s.core.pac =
            matches!(layout.expansion, ExpansionLayout::LaserActive).then(PacState::default);
        s.core.bram = layout.expansion.has_bram().then(BramState::default);
        s.core.memory_base = layout.memory_base.then(MemoryBaseState::default);
        // Only one of the two socket forms is on the wire.
        s.core.input = PadState::default();
        s.core.port = PortState::default();
        s.single = self.params.single_video.then(Saved::default);
        s.secondary = self
            .params
            .profile
            .dual_video()
            .then(SavedSecondary::default);
        s.core.video = Raster::default();
        macro_rules! get {
            (optional $field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                s.core
                    .$field
                    .as_mut()
                    .expect("installed device state")
                    .get(r)?;
            };
            ($group:ident $field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                s.$group
                    .as_mut()
                    .expect("installed video state")
                    .$field
                    .get(r)?;
            };
            ($field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                s.core.$field.get(r)?;
            };
        }
        instances!(get, self.params.layout());
        append_video!(
            get,
            self.params.single_video,
            self.params.profile.dual_video()
        );
        Ok(())
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &PceScalars, mut f: F) {
        macro_rules! hash {
            (optional $field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                f(
                    $path,
                    $tag,
                    top_state::scalar_hash(
                        $path,
                        $tag,
                        s.core.$field.as_ref().expect("installed device state"),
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
            ($group:ident $field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
                f(
                    $path,
                    $tag,
                    top_state::scalar_hash(
                        $path,
                        $tag,
                        &s.$group.as_ref().expect("installed video state").$field,
                    ),
                );
            };
        }
        instances!(
            hash,
            Layout {
                expansion: ExpansionLayout::new(
                    s.core.bram.is_some(),
                    s.core.cd.as_ref().map(|_| s.core.super_ram.present()),
                    s.core.pac.is_some()
                ),
                memory_base: s.core.memory_base.is_some(),
                card_version: mapper::VERSION,
                digital: s.core.port.topology == 0,
                arcade: s.core.arcade.present(),
            }
        );
        append_video!(hash, s.single.is_some(), s.secondary.is_some());
    }
}

fn describe_instances<W: Put>(w: &mut W, layout: Layout, single_video: bool, dual_video: bool) {
    macro_rules! describe {
        ($($prefix:ident)+, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
            w.put(&$path);
            w.put(&$tag);
            $version.put(w);
            <$ty>::describe(w);
        };
    }
    instances!(describe, layout);
    append_video!(describe, single_video, dual_video);
}

impl PceScalars {
    fn valid_expansion(&self, config: &Parameters, edge: u64) -> bool {
        let Some(cd) = &self.core.cd else {
            return true;
        };
        let board = &self.core.board;
        self.core.adpcm.valid(edge)
            && self
                .core
                .pac
                .as_ref()
                .zip(config.ld_pictures.as_deref())
                .is_none_or(|(pac, pictures)| pac.valid(edge, pictures))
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
    /// acceptance ordinals it shares with the board and the tray.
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
                && self.core.input == PadState::default()
                && self
                    .core
                    .memory_base
                    .is_none_or(|base| base == MemoryBaseState::default());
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
        visit_instances(s, visitor, Layout::BASE, false, false)
    }

    fn visit_configured<V: Visitor>(
        &self,
        s: &mut PceScalars,
        visitor: &mut V,
    ) -> Result<(), Error> {
        visit_instances(
            s,
            visitor,
            self.params.layout(),
            self.params.single_video,
            self.params.profile.dual_video(),
        )
    }

    fn needs_block_wire(&self, id: MemId) -> bool {
        id == sound::WAVE || id == video::PALETTE
    }
}

fn visit_instances<V: Visitor>(
    s: &mut PceScalars,
    visitor: &mut V,
    layout: Layout,
    single_video: bool,
    dual_video: bool,
) -> Result<(), Error> {
    macro_rules! visit {
        (card, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
            visitor.instance($path, &mapper::file_schema($version), &mut s.core.card)?;
        };
        (optional $field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
            visitor.instance(
                $path,
                &Schema::<$ty> {
                    tag: $tag,
                    version: $version,
                    previous: None,
                },
                s.core
                    .$field
                    .as_mut()
                    .ok_or(Error::Scalar(StateError::InvalidScalar))?,
            )?;
        };
        ($group:ident $field:ident, $ty:ty, $path:expr, $tag:expr, $version:expr) => {
            visitor.instance(
                $path,
                &Schema::<$ty> {
                    tag: $tag,
                    version: $version,
                    previous: None,
                },
                &mut s
                    .$group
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
    instances!(visit, layout);
    append_video!(visit, single_video, dual_video);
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
