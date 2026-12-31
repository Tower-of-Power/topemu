// SPDX-License-Identifier: MPL-2.0
//! ADR-0035 state paths, immutable identity and atomic restore.

use alloc::{sync::Arc, vec::Vec};
use sha2::{Digest, Sha256};
use top_cart::{
    gamedrive::{GameDrive, State as GameDriveState},
    microwire::{Continuation as EepromState, Part, Timing},
    skunkboard::{Skunkboard, State as SkunkboardState},
};
use top_m68000::M68000;
use top_state::{
    Form, Get, MemBlock, Pod, Put, Scratch, StateError, Stateful,
    file::{
        self, CpuFile, Directory, Error, FileMachine, Identity, IdentityField, LoadReport,
        MediaPolicy, Medium, PowerOn, Schema, Visitor,
    },
};
use top_time::Time;

use super::{
    ExecutionProfile, Jag, JagMachine, JagStandard, JagTimebase, Profile, blitter,
    board::BoardState,
    bus::BusState,
    cart::{self, Cartridge, CartridgeBoard},
    cdunit,
    drive::DriveState,
    firmware::{Console, Firmware, Image},
    gpu, jerry,
    machine::{DSP, EPOCH, GPU, POLICY, cpu_config},
    nvm::{MemoryTrack, NvmState},
    op,
    play::{self, PLAY_EPOCH_BASE},
    ports::Ports,
    sideload::Sideload,
    tom::Tom,
};
use crate::{CdMedia, System};

const BOARD: ([u8; 4], [u8; 4]) = (*b"JAGB", [0; 4]);
const BOARD_VERSION: u16 = 3;
const BUS: ([u8; 4], [u8; 4]) = (*b"JBUS", [1, 0, 0, 0]);
const CPU: ([u8; 4], [u8; 4]) = (*b"JG68", [2, 0, 0, 0]);

/// Reserved Jaguar scalar chunk tags and their zero-padded numeric paths.
/// The expansion adapters activate their chunks only on the CD profile, and
/// the development cartridges theirs only while that board is fitted.
pub const DEVICE_CHUNKS: [([u8; 4], [u8; 4]); 16] = [
    BOARD,
    BUS,
    CPU,
    super::tom::CHUNK,
    gpu::CHUNK,
    super::op::CHUNK,
    super::blitter::CHUNK,
    super::jerry::CHUNK,
    super::jerry::DSP_CHUNK,
    super::ports::CHUNK,
    super::cart::CHUNK,
    super::cdunit::CHUNK,
    super::cdunit::DRIVE_CHUNK,
    super::cdunit::NVM_CHUNK,
    super::cart::SKUNKBOARD,
    super::cart::GAMEDRIVE,
];

/// Canonical audio continuation.
pub const AUDIO_CHUNK: ([u8; 4], [u8; 4]) = super::jerry::AUDIO_CHUNK;

/// Stable File identity field that includes resolved machine options.
pub const STATE_SETTINGS: &str = "board, firmware and grid";
/// Refusal key for a Jaguar File that requires the Exact profile.
pub const STATE_REQUIRES_EXACT: &str = "Jaguar state requires Exact";
/// Refusal key for a Jaguar File that requires the Play profile.
pub const STATE_REQUIRES_PLAY: &str = "Jaguar state requires Play";
/// Refusal key for a Jaguar File that requires an earlier Play build.
pub const STATE_REQUIRES_OLDER_PLAY: &str = "Jaguar state requires an earlier Play build";

// The first published Play File epoch used the same fingerprint recipe.
const FIRST_PLAY_EPOCH: u32 = 19;
// Exact skips the legacy Play epoch and stays below the Play range.
const _: () = assert!(EPOCH != FIRST_PLAY_EPOCH && EPOCH < PLAY_EPOCH_BASE);

pub struct Parameters {
    pub(super) profile: Profile,
    pub(super) grid: JagTimebase,
    pub(super) console: Console,
    pub(super) options: super::JagOptions,
    eeprom: Option<Part>,
    memory_track: Option<MemoryTrack>,
    pub(super) cart_board: CartridgeBoard,
    host_console: bool,
    host_files: bool,
    seed: u64,
    geometry: [u8; 42],
    media: Vec<Medium>,
    sideload: bool,
    pub(super) discs: Arc<[CdMedia]>,
}

impl Parameters {
    /// The SHA-256 and the length of an image that the machine started with:
    /// the console ROM, the wave ROM, the expansion or the cartridge, in this
    /// order. `None` for an image that is not fitted.
    pub(super) fn image_identity(&self, index: usize) -> Option<([u8; 32], u64)> {
        let medium = self.media.get(index).filter(|medium| medium.len != 0)?;
        Some((medium.hash, medium.len))
    }

    pub(super) fn new(
        firmware: &Firmware,
        cart: Option<&Cartridge>,
        discs: Arc<[CdMedia]>,
        sideload: Option<&Sideload>,
        seed: u64,
        tables: u64,
        options: super::JagOptions,
    ) -> Self {
        let grid = JagTimebase::new(firmware.profile.region, options.clock_scale.ratio())
            .expect("supported Jaguar timebase");
        let medium = |image: Option<&Image>| {
            image.map_or(
                Medium {
                    hash: [0; 32],
                    len: 0,
                },
                |i| Medium {
                    hash: i.medium.hash,
                    len: i.medium.len,
                },
            )
        };
        let mut media = Vec::from([
            medium(Some(&firmware.console)),
            medium(Some(&firmware.wave)),
            medium(firmware.expansion.as_ref()),
            medium(cart.map(|cart| &cart.image)),
        ]);
        if let Some(seed) = &firmware.cd_eeprom_seed {
            media.push(Medium {
                hash: Sha256::digest(seed).into(),
                len: seed.len() as u64,
            });
        }
        let host_console = cart.is_some_and(Cartridge::has_host_console);
        if host_console {
            media.push(Medium {
                hash: Sha256::digest(b"jag-skunkboard-host-console").into(),
                len: 0,
            });
        }
        let host_files = cart.is_some_and(Cartridge::has_host_files);
        if let Some(cart) = cart
            && let Some(files) = cart.host_files()
        {
            media.push(host_files_medium(cart.board(), files, cart.host_input()));
        }
        media.extend(discs.iter().map(disc_medium));
        media.extend(sideload.map(Sideload::medium));
        let cart_profile = cart.map(Cartridge::profile);
        let memory_track = firmware.memory_track;
        let eeprom = cart_profile
            .filter(|_| memory_track.is_none())
            .and_then(|profile| profile.eeprom);
        let mut geometry = [0; 42];
        geometry[0] = firmware.profile.board as u8;
        geometry[1] = u8::from(firmware.profile.region == JagStandard::Pal);
        geometry[2] = firmware.console_class as u8;
        geometry[3] = firmware
            .expansion
            .as_ref()
            .map_or(0, |_| firmware.expansion_class as u8 + 1);
        geometry[4] = if firmware.expansion.is_some() { 2 } else { 0 }; // Butch revision
        geometry[5] = eeprom.map_or(0, |part| part as u8);
        // Stock timing and idle-loop settings leave these option bytes zero.
        geometry[6] = options.cd_speed as u8;
        geometry[7] = if options.idle_loop_skip {
            super::JagOptions::IDLE_RULES
        } else {
            0
        };
        geometry[8..16].copy_from_slice(&grid.ticks_per_second().to_be_bytes());
        geometry[16..24].copy_from_slice(&grid.system_period().get().to_be_bytes());
        geometry[24..32].copy_from_slice(&tables.to_be_bytes());
        geometry[32..40].copy_from_slice(
            &(cart_profile.map_or(0, |profile| profile.rom_bytes) as u64).to_be_bytes(),
        );
        geometry[40] = memory_track.map_or(0, |part| part as u8);
        geometry[41] = u8::from(firmware.cd_eeprom_seed.is_some());
        Self {
            profile: firmware.profile,
            console: firmware.console_class,
            eeprom,
            memory_track,
            cart_board: cart.map(Cartridge::board).unwrap_or_default(),
            host_console,
            host_files,
            grid,
            options,
            seed,
            geometry,
            media,
            sideload: sideload.is_some(),
            discs,
        }
    }

    fn has_cd(&self) -> bool {
        self.profile.board == super::Board::Cd
    }

    fn has_skunkboard(&self) -> bool {
        self.cart_board == CartridgeBoard::Skunkboard
    }

    /// Whether text from the program reaches a connected computer.
    pub(super) fn sends_text(&self) -> bool {
        self.host_console || self.has_gamedrive()
    }

    pub(super) const fn uses_dev_host(&self) -> bool {
        self.host_console || self.host_files
    }

    fn has_gamedrive(&self) -> bool {
        self.cart_board == CartridgeBoard::GameDrive
    }

    pub(super) fn fingerprint(&self) -> [u8; 16] {
        self.fingerprint_for(self.options.execution, play::epoch(self.options.execution))
    }

    fn fingerprint_for(&self, profile: ExecutionProfile, epoch: u32) -> [u8; 16] {
        let mut hash = Sha256::new();
        hash.update(POLICY);
        hash.update(self.seed.to_be_bytes());
        hash.update(self.geometry);
        if profile == ExecutionProfile::Play {
            hash.update(b"jag/play");
            hash.update(epoch.to_be_bytes());
            hash.update(play::SCHEDULE_VERSION.to_be_bytes());
            hash.update(play::TURN_CLOCKS.to_be_bytes());
        }
        for medium in &self.media {
            hash.update(medium.hash);
            hash.update(medium.len.to_be_bytes());
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&hash.finalize()[..16]);
        fingerprint
    }

    fn with_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        self.with_identity_at(play::epoch(self.options.execution), f)
    }

    fn with_identity_at<T>(&self, release: u32, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 0,
            release,
            power: PowerOn {
                seed: self.seed,
                profile: file::FillProfile::Zeros,
            },
            fields: &[
                IdentityField {
                    name: "composition",
                    bytes: POLICY,
                },
                IdentityField {
                    name: STATE_SETTINGS,
                    bytes: &self.geometry,
                },
            ],
            manifest: &self.media,
        })
    }
}

fn disc_medium(disc: &CdMedia) -> Medium {
    let mut hash = Sha256::new();
    hash.update(b"jag-disc");
    hash.update(disc.media_digest());
    hash.update([u8::from(disc.fingerprint().is_some())]);
    if let Some(fingerprint) = disc.fingerprint() {
        hash.update(fingerprint);
    }
    hash.update([u8::try_from(disc.tracks().len()).unwrap_or_default()]);
    for track in disc.tracks() {
        hash.update(track.start.to_be_bytes());
        hash.update(track.index_one.to_be_bytes());
        hash.update([u8::from(track.data)]);
    }
    if let Some(layout) = disc.layout() {
        hash.update([u8::try_from(layout.sessions().len()).unwrap_or_default()]);
        for session in layout.sessions() {
            hash.update([session.first_track, session.last_track]);
            hash.update(session.start.to_be_bytes());
            hash.update(session.lead_out.to_be_bytes());
        }
        for track in layout.tracks() {
            for frame in [
                track.stored_start,
                track.program_end,
                track.raw_program_end,
                track.end,
            ] {
                hash.update(frame.to_be_bytes());
            }
            hash.update([track.stored_pregap as u8, track.virtual_pregap as u8]);
            hash.update((track.indices.len() as u64).to_be_bytes());
            for index in &track.indices {
                hash.update([index.number]);
                hash.update(index.absolute.to_be_bytes());
            }
        }
    } else {
        hash.update([0]);
    }
    Medium {
        hash: hash.finalize().into(),
        len: u64::from(disc.lead_out()),
    }
}

fn host_files_medium(
    board: CartridgeBoard,
    files: &top_cart::host_files::HostFileImage,
    input: &[Vec<u8>],
) -> Medium {
    let mut hash = Sha256::new();
    // v2 supports sub-word Skunkboard reads and growth up to the full
    // virtual card capacity. Only attached hosts need a new replay identity.
    hash.update(b"jag-devcart-host-files-v2");
    hash.update([board as u8]);
    hash.update((files.entries().len() as u64).to_be_bytes());
    let mut total_bytes = 0u64;
    for (name, data) in files.entries() {
        hash.update((name.len() as u64).to_be_bytes());
        hash.update(name.as_bytes());
        hash.update((data.len() as u64).to_be_bytes());
        hash.update(data);
        total_bytes = total_bytes.saturating_add(data.len() as u64);
    }
    hash.update((input.len() as u64).to_be_bytes());
    for line in input {
        hash.update((line.len() as u64).to_be_bytes());
        hash.update(line);
    }
    Medium {
        hash: hash.finalize().into(),
        len: total_bytes,
    }
}

#[derive(Clone, Copy, Pod)]
pub struct JagScalars {
    #[id(1)]
    base: BoardScalars,
    #[id(2)]
    cd: Option<CdScalars>,
    #[id(3)]
    skunkboard: Option<SkunkboardState>,
    #[id(4)]
    gamedrive: Option<GameDriveState>,
}

#[derive(Clone, Copy, Default, Pod)]
struct CdScalars {
    #[id(1)]
    chip: top_butch::Butch,
    #[id(2)]
    drive: DriveState,
    #[id(3)]
    nvm: NvmState,
}

#[derive(Clone, Copy, Pod)]
struct BoardScalars {
    #[id(1)]
    board: BoardState,
    #[id(2)]
    bus: BusState,
    #[id(3)]
    cpu: top_m68000::Scalars,
    #[id(4)]
    tom: Tom,
    #[id(5)]
    gpu: top_jrisc::Continuation,
    #[id(6)]
    ports: Ports,
    #[id(7)]
    jerry: top_jerry::Jerry,
    #[id(8)]
    dsp: top_jrisc::Continuation,
    #[id(9)]
    audio: top_audio::StereoBox,
    #[id(10)]
    blitter: blitter::State,
    #[id(11)]
    op: op::ObjectProcessor,
    #[id(12)]
    cart: EepromState,
}

impl JagMachine {
    pub(super) fn scalars(&self) -> JagScalars {
        let mut cpu = M68000::scalar_seed(crate::cpu_identity::initial_main(), 0);
        self.cpu.save_scalars(&mut cpu);
        JagScalars {
            cd: self.board.cd.as_ref().map(|cd| CdScalars {
                chip: cd.chip,
                drive: cd.drive.state,
                nvm: cd.nvm.state(),
            }),
            skunkboard: self.board.cart.skunkboard.as_ref().map(Skunkboard::state),
            gamedrive: self.board.cart.gamedrive.as_ref().map(GameDrive::state),
            base: BoardScalars {
                cpu,
                board: self.board.state,
                bus: self.bus.state,
                tom: self.board.tom,
                gpu: self.board.gpu.state().continuation(),
                ports: self.board.ports,
                jerry: self.board.jerry.chip,
                dsp: self.board.jerry.dsp.state().continuation(),
                audio: self.board.jerry.audio,
                blitter: self.board.blitter.state(),
                op: self.board.op,
                cart: self.board.cart.continuation(),
            },
        }
    }
}

fn describe<T: Pod>(w: &mut impl Put, (tag, path): ([u8; 4], [u8; 4]), version: u16) {
    w.put(&path);
    w.put(&tag);
    version.put(w);
    T::describe(w);
}

impl Stateful for JagMachine {
    type Scalars = JagScalars;
    type Config = Parameters;
    const CHUNK: [u8; 4] = BOARD.0;
    const VERSION: u16 = BOARD_VERSION;

    fn config(&self) -> &Parameters {
        &self.params
    }

    fn save_scalars(&self, out: &mut JagScalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, s: &JagScalars) {
        if let (Some(cd), Some(saved)) = (&mut self.board.cd, &s.cd) {
            cd.chip = saved.chip;
            cd.drive.state = saved.drive;
            cd.nvm.restore(saved.nvm);
        }
        if let (Some(board), Some(saved)) = (&mut self.board.cart.skunkboard, s.skunkboard) {
            board.restore(saved);
        }
        if let (Some(board), Some(saved)) = (&mut self.board.cart.gamedrive, s.gamedrive) {
            board.restore(saved);
        }
        let s = &s.base;
        self.board.state = s.board;
        self.bus.restore_state(&s.bus);
        self.cpu.load_scalars(&s.cpu);
        self.board.tom = s.tom;
        self.board.ports = s.ports;
        self.board.op = s.op;
        if let Some(eeprom) = &mut self.board.cart.eeprom {
            eeprom.restore(s.cart);
        }
        self.board.blitter.replace(
            blitter::Blitter::from_state(&s.blitter).expect("validated blitter continuation"),
        );
        self.board.gpu_host_busy = false;
        let mut sram = [0; 2048];
        for (src, dst) in self.board.gpu_ram.bytes().chunks_exact(4).zip(&mut sram) {
            *dst = u32::from_be_bytes([src[0], src[1], src[2], src[3]]);
        }
        *self.board.gpu = top_jrisc::Cpu::from_state(&top_jrisc::State::with_sram(s.gpu, sram))
            .expect("validated GPU continuation");
        self.board.jerry.restore(s.jerry, &s.dsp, s.audio);
    }

    fn describe_instances<W: Put>(w: &mut W) {
        describe::<BoardState>(w, BOARD, BOARD_VERSION);
        describe::<BusState>(w, BUS, 1);
        describe::<top_m68000::Scalars>(w, CPU, 1);
        describe::<Tom>(w, super::tom::CHUNK, super::tom::VERSION);
        describe::<top_jrisc::Continuation>(w, gpu::CHUNK, 1);
        describe::<op::ObjectProcessor>(w, op::CHUNK, op::VERSION);
        describe::<blitter::State>(w, blitter::CHUNK, blitter::VERSION);
        describe::<top_jerry::Jerry>(w, jerry::CHUNK, 1);
        describe::<top_jrisc::Continuation>(w, jerry::DSP_CHUNK, 1);
        describe::<Ports>(w, super::ports::CHUNK, super::ports::VERSION);
        describe::<EepromState>(w, cart::CHUNK, cart::VERSION);
        describe::<top_audio::StereoBox>(w, AUDIO_CHUNK, 1);
    }

    fn describe_positional<W: Put>(&self, w: &mut W) {
        Self::describe_instances(w);
        if self.params.has_skunkboard() {
            describe::<SkunkboardState>(w, cart::SKUNKBOARD, cart::SKUNKBOARD_VERSION);
        }
        if self.params.has_gamedrive() {
            describe::<GameDriveState>(w, cart::GAMEDRIVE, cart::GAMEDRIVE_VERSION);
        }
        if self.params.has_cd() {
            describe::<top_butch::Butch>(w, cdunit::CHUNK, 1);
            describe::<DriveState>(w, cdunit::DRIVE_CHUNK, cdunit::DRIVE_VERSION);
            describe::<NvmState>(w, cdunit::NVM_CHUNK, cdunit::NVM_VERSION);
        }
    }

    fn positional_scalar_len(&self) -> usize {
        BoardScalars::WIRE_LEN
            + usize::from(self.params.has_skunkboard()) * SkunkboardState::WIRE_LEN
            + usize::from(self.params.has_gamedrive()) * GameDriveState::WIRE_LEN
            + usize::from(self.params.has_cd()) * CdScalars::WIRE_LEN
    }

    fn put_positional<W: Put>(&self, s: &JagScalars, w: &mut W) {
        s.base.put(w);
        if let Some(board) = &s.skunkboard {
            board.put(w);
        }
        if let Some(board) = &s.gamedrive {
            board.put(w);
        }
        if let Some(cd) = &s.cd {
            cd.put(w);
        }
    }

    fn get_positional<R: Get>(&self, s: &mut JagScalars, r: &mut R) -> Result<(), StateError> {
        s.base.get(r)?;
        s.skunkboard = None;
        if self.params.has_skunkboard() {
            let mut board = SkunkboardState::POWER_ON;
            board.get(r)?;
            s.skunkboard = Some(board);
        }
        s.gamedrive = None;
        if self.params.has_gamedrive() {
            let mut board = GameDriveState::RESET;
            board.get(r)?;
            s.gamedrive = Some(board);
        }
        s.cd = None;
        if self.params.has_cd() {
            let mut cd = CdScalars::default();
            cd.get(r)?;
            s.cd = Some(cd);
        }
        Ok(())
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &JagScalars, mut f: F) {
        macro_rules! hash {
            ($id:expr, $value:expr) => {{
                let (tag, path) = $id;
                f(path, tag, top_state::scalar_hash(path, tag, &$value));
            }};
        }
        let cd = s.cd.as_ref();
        let (skunkboard, gamedrive) = (s.skunkboard, s.gamedrive);
        let s = &s.base;
        hash!(BOARD, s.board);
        hash!(BUS, s.bus);
        hash!(CPU, s.cpu);
        hash!(super::tom::CHUNK, s.tom);
        hash!(gpu::CHUNK, s.gpu);
        hash!(op::CHUNK, s.op);
        hash!(blitter::CHUNK, s.blitter);
        hash!(jerry::CHUNK, s.jerry);
        hash!(jerry::DSP_CHUNK, s.dsp);
        hash!(super::ports::CHUNK, s.ports);
        hash!(cart::CHUNK, s.cart);
        if let Some(board) = skunkboard {
            hash!(cart::SKUNKBOARD, board);
        }
        if let Some(board) = gamedrive {
            hash!(cart::GAMEDRIVE, board);
        }
        if let Some(cd) = cd {
            hash!(cdunit::CHUNK, cd.chip);
            hash!(cdunit::DRIVE_CHUNK, cd.drive);
            hash!(cdunit::NVM_CHUNK, cd.nvm);
        }
        hash!(AUDIO_CHUNK, s.audio);
    }

    fn validate(s: &JagScalars, config: &Parameters) -> Result<(), StateError> {
        if s.cd.is_some() != config.has_cd()
            || s.skunkboard.is_some() != config.has_skunkboard()
            || s.gamedrive.is_some() != config.has_gamedrive()
            || s.skunkboard.is_some_and(|board| {
                board.host_attached() != config.host_console
                    || board.host_files_attached() != config.host_files
            })
            || s.gamedrive
                .is_some_and(|board| board.host_files_attached() != config.host_files)
        {
            return Err(StateError::InvalidScalar);
        }
        let s = &s.base;
        M68000::validate(&s.cpu, &cpu_config(config.grid))?;
        s.gpu.validate()?;
        s.dsp.validate()?;
        if s.gpu.variant() != top_jrisc::Variant::Gpu
            || s.dsp.variant() != top_jrisc::Variant::Dsp
            || !s.ports.valid()
            || !s.tom.valid(config.profile.region, config.grid)
            || !s.op.engine.valid()
            || blitter::Blitter::from_state(&s.blitter).is_none()
            || !matches!(s.board.ipl.level, 0 | 2)
            || s.board.dint != s.jerry.dint()
            || (s.board.sideloaded && (!config.sideload || !s.board.overlay_done))
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_cut(s: &JagScalars, config: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, config)?;
        let rate = config.grid.ticks_per_second();
        if s.skunkboard
            .is_some_and(|board| !board.valid_at(cut.edge, rate))
            || s.gamedrive
                .is_some_and(|board| !board.valid_at(cut.edge, rate))
        {
            return Err(StateError::InvalidScalar);
        }
        if let Some(cd) = &s.cd {
            let turn = config.grid.ticks_per_second() / 1000;
            if !cd.drive.valid_at(
                &config.discs,
                config.grid,
                cut.edge,
                cd.chip.mechanism_reset(),
            ) || !cd.chip.valid_at(cut.edge, turn, cd.drive.seeking())
                || !cd.nvm.valid_at(
                    config.memory_track,
                    cut.edge,
                    config.grid.ticks_per_second(),
                )
            {
                return Err(StateError::InvalidScalar);
            }
        }
        let s = &s.base;
        let period = config.grid.system_period().get();
        let next = cut.edge.div_ceil(period).saturating_mul(period);
        let play_lead = if config.options.execution == ExecutionProfile::Play {
            play::MAX_RISC_LEAD
        } else {
            0
        };
        let latest_risc = cut.edge.div_ceil(period).saturating_add(play_lead);
        if !config.grid.is_live(cut)
            || s.board.next_system != next
            || s.board
                .reset
                .is_some_and(|at| !(cut.edge..u64::MAX).contains(&at))
            || s.board.ipl.since > cut.edge
            || s.gpu.now() > latest_risc
            || s.dsp.now() > latest_risc
            || !s.cart.valid_at(
                config.eeprom,
                cut.edge,
                Timing::from_ticks_per_second(config.grid.ticks_per_second()).bulk,
            )
            || !s.bus.valid_at(cut)
            || !s.bus.matches_risc(GPU, s.gpu.pending())
            || !s.bus.matches_risc(DSP, s.dsp.pending())
            || !s.jerry.valid_at(cut.edge, period)
            || !s.audio.valid_at(cut.edge, config.grid.audio_48k_period())
            || !s.op.valid_at(&s.bus, &s.tom.raster, cut.edge, period)
            || !blitter::Blitter::from_state(&s.blitter)
                .is_some_and(|b| b.valid_at(&s.bus, cut.edge, period, play_lead != 0))
        {
            return Err(StateError::InvalidScalar);
        }
        s.bus.validate_cpu(&s.cpu, cpu_config(config.grid))?;
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.board.dram);
        f(&self.board.gpu_ram);
        f(&self.board.jerry.ram);
        if let Some(eeprom) = &self.board.cart.eeprom {
            f(&eeprom.memory);
        }
        if let Some(board) = &self.board.cart.skunkboard {
            f(&board.flash);
            f(&board.ram);
            if let Some(files) = &board.files {
                f(&files.memory);
            }
        }
        if let Some(board) = &self.board.cart.gamedrive {
            f(&board.memory);
            if let Some(files) = &board.files {
                f(&files.memory);
            }
        }
        if let Some(cd) = &self.board.cd {
            f(&cd.drive.sector);
            f(&cd.nvm.eeprom.memory);
            if let Some(flash) = cd.nvm.flash_memory() {
                f(flash);
            }
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.board.dram);
        f(&mut self.board.gpu_ram);
        f(&mut self.board.jerry.ram);
        if let Some(eeprom) = &mut self.board.cart.eeprom {
            f(&mut eeprom.memory);
        }
        if let Some(board) = &mut self.board.cart.skunkboard {
            f(&mut board.flash);
            f(&mut board.ram);
            if let Some(files) = &mut board.files {
                f(&mut files.memory);
            }
        }
        if let Some(board) = &mut self.board.cart.gamedrive {
            f(&mut board.memory);
            if let Some(files) = &mut board.files {
                f(&mut files.memory);
            }
        }
        if let Some(cd) = &mut self.board.cd {
            f(&mut cd.drive.sector);
            f(&mut cd.nvm.eeprom.memory);
            if let Some(flash) = cd.nvm.flash_memory_mut() {
                f(flash);
            }
        }
    }
}

fn visit<T: Pod>(
    v: &mut impl Visitor,
    (tag, path): ([u8; 4], [u8; 4]),
    version: u16,
    value: &mut T,
) -> Result<(), Error> {
    v.instance(
        path,
        &Schema {
            tag,
            version,
            previous: None,
        },
        value,
    )
}

impl FileMachine for JagMachine {
    fn visit<V: Visitor>(s: &mut JagScalars, v: &mut V) -> Result<(), Error> {
        let s = &mut s.base;
        visit(v, BOARD, BOARD_VERSION, &mut s.board)?;
        visit(v, BUS, 1, &mut s.bus)?;
        s.cpu.visit_cpu(
            CPU.1,
            &Schema {
                tag: CPU.0,
                version: 1,
                previous: None,
            },
            v,
        )?;
        visit(v, super::tom::CHUNK, super::tom::VERSION, &mut s.tom)?;
        visit(v, gpu::CHUNK, 1, &mut s.gpu)?;
        visit(v, op::CHUNK, op::VERSION, &mut s.op)?;
        visit(v, blitter::CHUNK, blitter::VERSION, &mut s.blitter)?;
        visit(v, jerry::CHUNK, 1, &mut s.jerry)?;
        visit(v, jerry::DSP_CHUNK, 1, &mut s.dsp)?;
        visit(v, super::ports::CHUNK, super::ports::VERSION, &mut s.ports)?;
        visit(v, cart::CHUNK, cart::VERSION, &mut s.cart)?;
        visit(v, AUDIO_CHUNK, 1, &mut s.audio)
    }

    fn visit_configured<V: Visitor>(&self, s: &mut JagScalars, v: &mut V) -> Result<(), Error> {
        Self::visit(s, v)?;
        if self.params.has_gamedrive() {
            let board = s.gamedrive.get_or_insert(GameDriveState::RESET);
            visit(v, cart::GAMEDRIVE, cart::GAMEDRIVE_VERSION, board)?;
        } else {
            s.gamedrive = None;
        }
        if self.params.has_skunkboard() {
            let board = s.skunkboard.get_or_insert(SkunkboardState::POWER_ON);
            visit(v, cart::SKUNKBOARD, cart::SKUNKBOARD_VERSION, board)?;
        } else {
            s.skunkboard = None;
        }
        if self.params.has_cd() {
            let cd = s.cd.get_or_insert_with(CdScalars::default);
            visit(v, cdunit::CHUNK, 1, &mut cd.chip)?;
            visit(v, cdunit::DRIVE_CHUNK, cdunit::DRIVE_VERSION, &mut cd.drive)?;
            visit(v, cdunit::NVM_CHUNK, cdunit::NVM_VERSION, &mut cd.nvm)?;
        } else {
            s.cd = None;
        }
        Ok(())
    }
}

pub struct JagFileTools {
    scratch: Scratch<JagMachine>,
    directory: Directory,
    pub bound: usize,
}

impl System<Jag> {
    #[must_use]
    pub fn jag_state_identity(&self) -> ([u8; 16], u32, u64) {
        (
            self.machine.identity_fingerprint(),
            self.machine.behaviour_epoch(),
            self.machine.schema_digest(),
        )
    }

    #[must_use]
    pub const fn jag_positional_len(&self) -> usize {
        top_state::fixed_size_bound(&self.machine)
    }

    /// # Errors
    /// The cut is provisional or the output is too short.
    pub fn jag_encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<JagMachine>,
    ) -> Result<(), StateError> {
        top_state::encode(&self.machine, Form::Positional, out, scratch)
    }

    /// # Errors
    /// The input is malformed, incompatible, or has invalid continuations.
    pub fn jag_decode(
        &mut self,
        bytes: &[u8],
        scratch: &mut Scratch<JagMachine>,
    ) -> Result<(), StateError> {
        self.jag_decode_checked(bytes, scratch, |_| Ok(()))
    }

    /// Decode Positional state with a host cut check before committing.
    ///
    /// # Errors
    /// The image or host continuation was refused.
    pub fn jag_decode_checked(
        &mut self,
        bytes: &[u8],
        scratch: &mut Scratch<JagMachine>,
        check_cut: impl FnOnce(Time) -> Result<(), StateError>,
    ) -> Result<(), StateError> {
        top_state::decode_checked(
            &mut self.machine,
            Form::Positional,
            bytes,
            scratch,
            |scalars, config, cut| {
                JagMachine::validate_cut(scalars, config, cut)?;
                check_cut(cut)
            },
        )?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    /// # Errors
    /// The state schema or output bounds cannot be represented.
    pub fn jag_file_tools(&self) -> Result<JagFileTools, Error> {
        let mut scratch = self.state_scratch();
        let (bound, count) = self
            .machine
            .sys
            .params
            .with_identity(|id| file::buffer_requirements(&self.machine, id, &mut scratch))?;
        Ok(JagFileTools {
            bound,
            scratch,
            directory: Directory::try_new(count.checked_add(3).ok_or(Error::Capacity)?)?,
        })
    }

    /// # Errors
    /// The schema, cut, or output buffer is invalid.
    pub fn jag_save_file(&self, out: &mut [u8], tools: &mut JagFileTools) -> Result<usize, Error> {
        self.jag_save_file_with_session(out, tools, &[])
    }

    /// # Errors
    /// The schema, cut, output buffer or session chunk keys are invalid.
    pub fn jag_save_file_with_session(
        &self,
        out: &mut [u8],
        tools: &mut JagFileTools,
        chunks: &[file::SessionChunk<'_>],
    ) -> Result<usize, Error> {
        self.machine.sys.params.with_identity(|id| {
            file::encode_with_session(&self.machine, id, out, &mut tools.scratch, chunks)
        })
    }

    /// # Errors
    /// The file is malformed, incompatible, or has invalid continuations.
    pub fn jag_load_file(
        &mut self,
        bytes: &[u8],
        tools: &mut JagFileTools,
    ) -> Result<LoadReport, Error> {
        self.jag_load_file_checked(bytes, tools, |_| Ok(()))
    }

    /// Decode a File with a host cut check before committing.
    ///
    /// # Errors
    /// The image or host continuation was refused.
    pub fn jag_load_file_checked(
        &mut self,
        bytes: &[u8],
        tools: &mut JagFileTools,
        check_cut: impl FnOnce(Time) -> Result<(), StateError>,
    ) -> Result<LoadReport, Error> {
        let src = &self.machine.sys.params;
        let params = Parameters {
            profile: src.profile,
            grid: src.grid,
            console: src.console,
            options: src.options,
            eeprom: src.eeprom,
            memory_track: src.memory_track,
            cart_board: src.cart_board,
            host_console: src.host_console,
            host_files: src.host_files,
            seed: src.seed,
            geometry: src.geometry,
            media: src
                .media
                .iter()
                .map(|m| Medium {
                    hash: m.hash,
                    len: m.len,
                })
                .collect(),
            sideload: src.sideload,
            discs: src.discs.clone(),
        };
        let incoming_epoch = file::image_epoch(bytes)?;
        let file_profile =
            if incoming_epoch == FIRST_PLAY_EPOCH || incoming_epoch >= PLAY_EPOCH_BASE {
                ExecutionProfile::Play
            } else {
                ExecutionProfile::Exact
            };
        if incoming_epoch > play::epoch(file_profile) {
            return Err(Error::Newer);
        }
        let older_play =
            file_profile == ExecutionProfile::Play && incoming_epoch < play::epoch(file_profile);
        if older_play || file_profile != src.options.execution {
            let fingerprint = params.fingerprint_for(file_profile, incoming_epoch);
            params.with_identity_at(incoming_epoch, |id| {
                file::validate_identity(bytes, id, fingerprint, &mut tools.directory)
            })?;
            let required = match file_profile {
                ExecutionProfile::Exact => STATE_REQUIRES_EXACT,
                ExecutionProfile::Play if older_play => STATE_REQUIRES_OLDER_PLAY,
                ExecutionProfile::Play => STATE_REQUIRES_PLAY,
            };
            return Err(StateError::IncompatibleOption(required).into());
        }
        let report = params.with_identity(|id| {
            file::decode_checked(
                &mut self.machine,
                id,
                bytes,
                &mut tools.scratch,
                &mut tools.directory,
                MediaPolicy::Require,
                |cut| check_cut(cut).map_err(Error::from),
            )
        })?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(report)
    }
}

#[cfg(test)]
pub(super) fn file_at_epoch(system: System<Jag>, epoch: u32) -> Vec<u8> {
    use core::num::NonZeroU64;
    use top_state::{MachineIdentity, Synced};

    use crate::{TableKind, exec::Composition};

    let mut tools = system.jag_file_tools().unwrap();
    let mut bytes = alloc::vec![0; tools.bound];
    let cut = system.cut();
    let machine = system.machine.sys;
    let params = &machine.params;
    let fingerprint = params.fingerprint_for(params.options.execution, epoch);
    let mut historical = Synced::new(
        machine,
        NonZeroU64::MIN,
        &MachineIdentity {
            fingerprint,
            behaviour_epoch: epoch,
            tables: Jag::table(TableKind::Fast).fingerprint(),
            continuations: &crate::cpu_identity::continuation_identity(),
            host_event_capacity: 1,
        },
    )
    .unwrap();
    historical.set_cut(cut);
    let len = historical
        .sys
        .params
        .with_identity_at(epoch, |id| {
            file::encode(&historical, id, &mut bytes, &mut tools.scratch)
        })
        .unwrap();
    bytes.truncate(len);
    bytes
}

#[cfg(test)]
#[test]
fn registered_file_layouts_match_descriptors() {
    use file::{CpuImage, assert_locked_layout, layout};
    for (tag, digest) in [
        (BUS.0, layout::<BusState>()),
        (CPU.0, layout::<CpuImage<top_m68000::Scalars>>()),
        (gpu::CHUNK.0, layout::<top_jrisc::Continuation>()),
        (jerry::CHUNK.0, layout::<top_jerry::Jerry>()),
        (AUDIO_CHUNK.0, layout::<top_audio::StereoBox>()),
        (cdunit::CHUNK.0, layout::<top_butch::Butch>()),
        (cdunit::NVM_CHUNK.0, layout::<NvmState>()),
    ] {
        assert_locked_layout(tag, 1, digest);
    }
    assert_locked_layout(BOARD.0, BOARD_VERSION, layout::<BoardState>());
    assert_locked_layout(
        cdunit::DRIVE_CHUNK.0,
        cdunit::DRIVE_VERSION,
        layout::<DriveState>(),
    );
    assert_locked_layout(
        super::ports::CHUNK.0,
        super::ports::VERSION,
        layout::<Ports>(),
    );
    assert_locked_layout(op::CHUNK.0, op::VERSION, layout::<op::ObjectProcessor>());
    assert_locked_layout(cart::CHUNK.0, cart::VERSION, layout::<EepromState>());
    assert_locked_layout(
        cart::SKUNKBOARD.0,
        cart::SKUNKBOARD_VERSION,
        layout::<SkunkboardState>(),
    );
    assert_locked_layout(
        cart::GAMEDRIVE.0,
        cart::GAMEDRIVE_VERSION,
        layout::<GameDriveState>(),
    );
    assert_locked_layout(super::tom::CHUNK.0, super::tom::VERSION, layout::<Tom>());
    assert_locked_layout(
        blitter::CHUNK.0,
        blitter::VERSION,
        layout::<blitter::State>(),
    );
}
