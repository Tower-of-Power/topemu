// SPDX-License-Identifier: MPL-2.0
//! Game Boy family savestate layout, validation and portable File tools (ADR-0025 §6).

use top_gb::{
    board::{GbBoardState, GbDmaState, GbProfile},
    boot::{BootClass, BootRole},
    joypad::GbJoypadState,
    ppu_shell::profile_to_ppu_model,
    serial::GbSerialState,
    timer::GbTimerState,
};
use top_gb_apu::{Apu, PsgStems};
use top_gb_ppu::GbPpu;
use top_sm83::{Dormant, Registers, Sm83};
use top_state::{
    Form, MemBlock, Pod, Put, Scratch, StateError, Stateful,
    file::{
        self, Directory, Error, FileMachine, Identity, IdentityField, LoadReport, MediaPolicy,
        PowerOn, Schema, Visitor,
    },
};
use top_time::{GbTimebase, Time};

use super::{
    Gb, Machine, System, apu_div_level, apu_variant,
    cart::{GbCart, GbCartConfig, GbCartScalars},
};

pub(super) const POLICY: &[u8] =
    b"GB/SM83/DMG-MGB-CGB-AGB/tie-v1/frame-cut-3/ppu-v2/cart-tier1-v1/apu-v1/cgb-v1";

pub(super) const BOARD_PATH: [u8; 4] = [0, 0, 0, 0];
pub(super) const CPU_PATH: [u8; 4] = [1, 0, 0, 0];
pub(super) const PPU_PATH: [u8; 4] = [2, 0, 0, 0];
pub(super) const TIMER_PATH: [u8; 4] = [3, 0, 0, 0];
pub(super) const JOY_PATH: [u8; 4] = [4, 0, 0, 0];
pub(super) const SIO_PATH: [u8; 4] = [5, 0, 0, 0];
pub(super) const DMA_PATH: [u8; 4] = [6, 0, 0, 0];
pub(super) const CART_PATH: [u8; 4] = [7, 0, 0, 0];

const APU_PATH: [u8; 4] = [8, 0, 0, 0];
const MIXER_PATH: [u8; 4] = [9, 0, 0, 0];

pub(super) const BOARD_CHUNK: [u8; 4] = *b"GBBD";
pub(super) const CPU_CHUNK: [u8; 4] = Sm83::CHUNK;
pub(super) const PPU_CHUNK: [u8; 4] = GbPpu::CHUNK;
pub(super) const TIMER_CHUNK: [u8; 4] = GbTimerState::CHUNK;
pub(super) const JOY_CHUNK: [u8; 4] = GbJoypadState::CHUNK;
pub(super) const SIO_CHUNK: [u8; 4] = GbSerialState::CHUNK;
pub(super) const DMA_CHUNK: [u8; 4] = GbDmaState::CHUNK;
pub(super) const CART_CHUNK: [u8; 4] = GbCart::CHUNK;

pub(super) const BEHAVIOUR_EPOCH: u32 = 3;
const CHUNK_VERSION: u16 = 1;
const BOARD_VERSION: u16 = 2;
const MIXER_CHUNK: [u8; 4] = *b"GBMX";

/// Immutable machine parameters bound into `Stateful::Config`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GbParameters {
    pub profile: GbProfile,
    pub seed: u64,
    pub boot_role: BootRole,
    pub boot_class: BootClass,
    pub boot_sha1: [u8; 20],
    pub cart: GbCartConfig,
}

impl GbParameters {
    #[must_use]
    pub fn config_bytes(self) -> [u8; 36] {
        let mut bytes = [0u8; 36];
        bytes[0] = self.profile as u8;
        bytes[1] = self.boot_role as u8;
        bytes[2] = self.boot_class as u8;
        bytes[3] = self.cart.mapper as u8;
        bytes[4..6].copy_from_slice(&self.cart.rom_banks.to_be_bytes());
        let ram_bytes = u32::try_from(self.cart.ram_bytes).unwrap_or(u32::MAX);
        bytes[6..10].copy_from_slice(&ram_bytes.to_be_bytes());
        bytes[10] = u8::from(self.cart.battery);
        bytes[11] = self.cart.cgb_flag;
        bytes[12] = self.cart.header_checksum;
        // Policy revisions: tie=1, frame_cut=3, audio=1, input=1.
        bytes[13] = 1;
        bytes[14] = 3;
        bytes[15] = 1;
        bytes[16..36].copy_from_slice(&self.boot_sha1);
        bytes
    }
}

/// Canonical PCM grid, partial stem integrals and DC-blocking filter state.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct GbMixer {
    #[id(1)]
    pub(super) at: u64,
    #[id(2)]
    pub(super) next_step: u64,
    #[id(3)]
    pub(super) index: u64,
    #[id(4)]
    areas: [[i64; 2]; 5],
    #[id(5)]
    connected: bool,
    #[id(6)]
    charge: [i64; 2],
    #[id(7)]
    boundary: u64,
    #[id(8)]
    remainder: u16,
}

impl GbMixer {
    pub(super) const COLD: Self = Self {
        at: 0,
        next_step: GbTimebase::APU_TICK,
        index: 0,
        areas: [[0; 2]; 5],
        connected: false,
        charge: [0; 2],
        boundary: 0,
        remainder: 0,
    };

    const FRACTION: i64 = 1 << 16;
    const GAIN: i64 = 64;
    // Q24 pole at 48 kHz, from the DMG crystal-rate pole in R-APU §9.
    const POLE_SCALE: i64 = 1 << 24;
    const POLE: i64 = 16_715_755;
    // Four DACs at 15 × 8 units. The standalone cartridge VIN level is zero.
    const MAX_STEM: i64 = 120;

    const GRID_NUMERATOR: u32 = 131_072;
    const GRID_DENOMINATOR: u32 = 375;

    #[inline]
    pub(super) fn next_pcm_tick(&self) -> u64 {
        let interval = (u32::from(self.remainder) + Self::GRID_NUMERATOR) / Self::GRID_DENOMINATOR;
        self.boundary.saturating_add(u64::from(interval))
    }

    #[inline]
    pub(super) fn hold(
        &mut self,
        to: u64,
        stems: PsgStems,
        clock_held: bool,
        always_connected: bool,
    ) {
        let ticks = to - self.at;
        self.at = to;
        if clock_held {
            self.next_step = self.next_step.saturating_add(ticks);
        }
        self.connected |= always_connected || stems.dac_enabled != 0;
        if !self.connected {
            return;
        }
        let elapsed = i64::try_from(ticks).unwrap_or(0);
        for (area, frame) in self
            .areas
            .iter_mut()
            .zip(stems.channels.into_iter().chain([stems.vin]))
        {
            for ((side, level), volume) in area.iter_mut().zip(frame).zip(stems.volumes) {
                *side += i64::from(level) * i64::from(volume) * elapsed;
            }
        }
    }

    /// Inspect the unfiltered stereo contributions at the next PCM boundary.
    pub(super) fn inspect_sample(&self, digital: [u8; 4]) -> top_bus::av::GbApuSample {
        let elapsed = i64::try_from(self.at - self.boundary).unwrap_or(1).max(1);
        top_bus::av::GbApuSample {
            index: self.index,
            digital,
            input: core::array::from_fn(|channel| {
                self.areas[channel]
                    .map(|area| round_div(area * Self::GAIN * Self::FRACTION, elapsed))
            }),
            connected: self.connected,
        }
    }

    #[inline]
    pub(super) fn sample(&mut self) -> [i16; 2] {
        let elapsed = i64::try_from(self.at - self.boundary).unwrap_or(1);
        let areas = core::mem::take(&mut self.areas);
        self.index += 1;
        self.boundary = self.at;
        let remainder = (u32::from(self.remainder) + Self::GRID_NUMERATOR) % Self::GRID_DENOMINATOR;
        self.remainder = u16::try_from(remainder).unwrap_or(0);
        if !core::mem::take(&mut self.connected) {
            return [0; 2];
        }
        core::array::from_fn(|side| {
            let area: i64 = areas.iter().map(|stem| stem[side]).sum();
            let input = round_div(area * Self::GAIN * Self::FRACTION, elapsed);
            let filtered = input - self.charge[side];
            self.charge[side] = input - round_div(filtered * Self::POLE, Self::POLE_SCALE);
            let pcm = round_div(filtered, Self::FRACTION);
            i16::try_from(pcm).unwrap_or(if pcm < 0 { i16::MIN } else { i16::MAX })
        })
    }

    fn native_valid(mut self) -> bool {
        let distance = self.next_step.checked_sub(self.at);
        if self.at == GbTimebase::HORIZON
            || distance.is_none_or(|distance| distance > GbTimebase::APU_TICK)
        {
            return false;
        }
        self.at = 0;
        self.next_step = GbTimebase::APU_TICK;
        self == Self::COLD
    }

    fn valid(&self) -> bool {
        let start = top_audio::grid_tick(self.index, GbTimebase::TICKS_PER_SECOND);
        let remainder = u128::from(self.index) * u128::from(Self::GRID_NUMERATOR)
            % u128::from(Self::GRID_DENOMINATOR);
        if self.boundary != start || u128::from(self.remainder) != remainder {
            return false;
        }
        let limit = (4 * Self::MAX_STEM * Self::GAIN * Self::FRACTION).unsigned_abs();
        let Some(elapsed) = self.at.checked_sub(start) else {
            return false;
        };
        self.at < GbTimebase::HORIZON
            && self.at <= self.next_pcm_tick()
            && self
                .next_step
                .checked_sub(self.at)
                .is_some_and(|distance| distance <= 8)
            && (elapsed != 0 || !self.connected)
            && self.areas[4] == [0; 2]
            && self.areas.iter().flatten().all(|area| {
                area.unsigned_abs() <= Self::MAX_STEM.unsigned_abs() * elapsed
                    && (self.connected || *area == 0)
            })
            && self
                .charge
                .iter()
                .all(|charge| charge.unsigned_abs() <= limit)
    }
}

fn round_div(value: i64, divisor: i64) -> i64 {
    (value + divisor / 2).div_euclid(divisor)
}

/// Complete scalar snapshot of a standalone Game Boy machine (ADR-0025 §6).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Pod)]
pub struct GbScalars {
    #[id(1)]
    pub board: GbBoardState,
    #[id(2)]
    pub cpu: top_sm83::Snapshot,
    #[id(3)]
    pub ppu: GbPpu,
    #[id(4)]
    pub timer: GbTimerState,
    #[id(5)]
    pub joypad: GbJoypadState,
    #[id(6)]
    pub serial: GbSerialState,
    #[id(7)]
    pub dma: GbDmaState,
    #[id(8)]
    pub cart: GbCartScalars,
    #[id(9)]
    pub apu: Apu,
    #[id(10)]
    pub mixer: GbMixer,
}

impl Default for GbScalars {
    fn default() -> Self {
        Self {
            board: GbBoardState::cold(0, GbProfile::Sgb),
            cpu: Sm83::new(top_sm83::Model::Sgb, Registers::ZERO).snapshot(),
            ppu: GbPpu::cold(top_gb_ppu::PpuModel::Sgb, 0, 0),
            timer: GbTimerState::cold(),
            joypad: GbJoypadState::cold(),
            serial: GbSerialState::cold(),
            dma: GbDmaState::cold(GbProfile::Sgb),
            cart: GbCartScalars::cold(super::MapperKind::RomOnly),
            apu: Apu::power_on(top_gb_apu::Variant::Dmg, [0; 16]),
            mixer: GbMixer::COLD,
        }
    }
}

impl Machine {
    #[must_use]
    pub(super) fn scalars(&self) -> GbScalars {
        GbScalars {
            board: self.board,
            cpu: self.cpu.snapshot(),
            ppu: self.ppu,
            timer: self.timer,
            joypad: self.joypad,
            serial: self.serial,
            dma: self.dma,
            cart: self.cart.scalars(),
            apu: self.apu,
            mixer: self.mixer,
        }
    }

    fn medium(&self) -> file::Medium {
        file::Medium {
            hash: self.medium.hash,
            len: self.medium.len,
        }
    }
}

fn with_identity<T>(
    params: GbParameters,
    medium: file::Medium,
    f: impl FnOnce(&Identity<'_>) -> T,
) -> T {
    let config = params.config_bytes();
    let fields = [
        IdentityField {
            name: "composition",
            bytes: POLICY,
        },
        IdentityField {
            name: "gb board and firmware configuration",
            bytes: &config,
        },
    ];
    f(&Identity {
        major: 0,
        release: BEHAVIOUR_EPOCH,
        power: PowerOn {
            seed: params.seed,
            ..PowerOn::default()
        },
        fields: &fields,
        manifest: &[medium],
    })
}

impl Stateful for Machine {
    type Scalars = GbScalars;
    type Config = GbParameters;
    const CHUNK: [u8; 4] = BOARD_CHUNK;
    const VERSION: u16 = BOARD_VERSION;

    fn config(&self) -> &GbParameters {
        &self.parameters
    }

    fn save_scalars(&self, out: &mut GbScalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, src: &GbScalars) {
        self.board = src.board;
        self.cpu.load_scalars(&src.cpu);
        self.ppu = src.ppu;
        self.timer = src.timer;
        self.joypad = src.joypad;
        self.serial = src.serial;
        self.dma = src.dma;
        self.cart.load_scalars(&src.cart);
        self.apu.load_scalars(&src.apu);
        self.mixer = src.mixer;
    }

    fn describe_instances<W: Put>(w: &mut W) {
        describe::<GbBoardState, _>(w, BOARD_PATH, BOARD_CHUNK, BOARD_VERSION);
        describe::<top_sm83::Snapshot, _>(w, CPU_PATH, CPU_CHUNK, Sm83::VERSION);
        describe::<GbPpu, _>(w, PPU_PATH, PPU_CHUNK, GbPpu::VERSION);
        describe::<GbTimerState, _>(w, TIMER_PATH, TIMER_CHUNK, GbTimerState::VERSION);
        describe::<GbJoypadState, _>(w, JOY_PATH, JOY_CHUNK, GbJoypadState::VERSION);
        describe::<GbSerialState, _>(w, SIO_PATH, SIO_CHUNK, GbSerialState::VERSION);
        describe::<GbDmaState, _>(w, DMA_PATH, DMA_CHUNK, GbDmaState::VERSION);
        describe::<GbCartScalars, _>(w, CART_PATH, CART_CHUNK, GbCart::VERSION);
        top_state::describe_instance::<Apu, _>(APU_PATH, w);
        describe::<GbMixer, _>(w, MIXER_PATH, MIXER_CHUNK, CHUNK_VERSION);
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &GbScalars, mut f: F) {
        hash(&mut f, BOARD_PATH, BOARD_CHUNK, &s.board);
        hash(&mut f, CPU_PATH, CPU_CHUNK, &s.cpu);
        hash(&mut f, PPU_PATH, PPU_CHUNK, &s.ppu);
        hash(&mut f, TIMER_PATH, TIMER_CHUNK, &s.timer);
        hash(&mut f, JOY_PATH, JOY_CHUNK, &s.joypad);
        hash(&mut f, SIO_PATH, SIO_CHUNK, &s.serial);
        hash(&mut f, DMA_PATH, DMA_CHUNK, &s.dma);
        hash(&mut f, CART_PATH, CART_CHUNK, &s.cart);
        hash(&mut f, APU_PATH, Apu::CHUNK, &s.apu);
        hash(&mut f, MIXER_PATH, MIXER_CHUNK, &s.mixer);
    }

    fn validate(s: &GbScalars, params: &GbParameters) -> Result<(), StateError> {
        Self::validate_components(s, params, false)
    }

    fn validate_cut(s: &GbScalars, params: &GbParameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, params)?;
        Self::validate_timing(s, params, cut)
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.wram);
        f(&self.hram);
        f(&self.vram);
        f(&self.oam);
        if let Some(ram) = self.cart.ram_block() {
            f(ram);
        }
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.wram);
        f(&mut self.hram);
        f(&mut self.vram);
        f(&mut self.oam);
        if let Some(ram) = self.cart.ram_block_mut() {
            f(ram);
        }
    }
}

impl Machine {
    pub(super) fn validate_components(
        s: &GbScalars,
        params: &GbParameters,
        native_audio: bool,
    ) -> Result<(), StateError> {
        Sm83::validate(&s.cpu, &params.profile.sm83_model())?;
        GbPpu::validate(&s.ppu, &profile_to_ppu_model(params.profile))?;
        GbTimerState::validate(&s.timer, &())?;
        GbJoypadState::validate(&s.joypad, &())?;
        GbSerialState::validate(&s.serial, &())?;
        GbDmaState::validate(&s.dma, &())?;
        GbCart::validate(&s.cart, &params.cart)?;
        s.board.validate_board(params.profile)?;
        Apu::validate(&s.apu, &apu_variant(params.profile))?;
        let tap = apu_div_level(s.timer.div_counter, s.board.double_speed);
        let mixer_valid = if native_audio {
            s.mixer.native_valid()
        } else {
            s.mixer.valid()
        };
        if !mixer_valid
            || !s
                .apu
                .host_signals_match(tap, s.board.double_speed, s.timer.stopped)
        {
            return Err(StateError::InvalidScalar);
        }

        if s.board.double_speed != s.ppu.cgb.double_speed
            || (params.profile.is_color() && s.board.boot_overlay == s.ppu.cgb.boot_locked)
            || (params.profile.is_monochrome() && s.dma.vram.is_active())
        {
            return Err(StateError::InvalidScalar);
        }
        if matches!(params.boot_class, BootClass::DeterministicHandover) && s.board.boot_overlay {
            return Err(StateError::InvalidScalar);
        }
        if s.ppu.lcd_enabled() != s.board.lcd_off_at.is_none() {
            return Err(StateError::InvalidScalar);
        }
        if (s.joypad.settling_ticks == 0) != (s.board.joypad_settle_at == u64::MAX) {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    pub(super) fn validate_timing(
        s: &GbScalars,
        params: &GbParameters,
        cut: Time,
    ) -> Result<(), StateError> {
        if !GbTimebase.is_live(cut) {
            return Err(StateError::InvalidScalar);
        }
        let at = cut.edge;
        if s.mixer.at != at
            || s.board.frame_start > at
            || at > s.board.frame_deadline
            || s.board.events[0].at.is_some_and(|tick| tick < at)
            || s.board.lcd_off_at.is_some_and(|off_at| off_at > at)
            || s.board.last_boundary.is_some_and(|b| b.at > at)
            || (s.ppu.lcd_enabled() && s.ppu.next_dot_at < at)
            || (!s.timer.stopped && s.board.next_div_tick_at < at)
            || s.board.joypad_settle_at < at
        {
            return Err(StateError::InvalidScalar);
        }

        let mut cpu = Sm83::new(params.profile.sm83_model(), Registers::ZERO);
        cpu.restore(&s.cpu)?;
        if s.dma.vram.holding_cpu()
            && (s.dma.vram.next_tick_at < at
                || s.dma.vram.next_tick_at == GbTimebase::HORIZON
                || cpu.granted().is_some()
                || s.board.cpu_next_at != u64::MAX)
        {
            return Err(StateError::InvalidScalar);
        }
        if s.board.speed_switch_until != 0 && at < s.board.speed_switch_until {
            let div_resume = s
                .board
                .speed_switch_until
                .saturating_sub(s.board.cpu_t_ticks());
            let expected_div = if at <= div_resume {
                div_resume
            } else {
                s.board.speed_switch_until
            };
            if cpu.granted().is_some()
                || s.board.cpu_next_at != s.board.speed_switch_until
                || s.board.next_div_tick_at != expected_div
            {
                return Err(StateError::InvalidScalar);
            }
        }
        if let Some((timing, effect_taken)) = cpu.granted() {
            if at < timing.start || at > timing.end || s.board.cpu_next_at != timing.end {
                return Err(StateError::InvalidScalar);
            }
            if let Some(eff) = timing.effect {
                if (at > eff && !effect_taken) || (at < eff && effect_taken) {
                    return Err(StateError::InvalidScalar);
                }
            }
        } else {
            match cpu.dormant() {
                None => {
                    if s.board.cpu_next_at < at {
                        return Err(StateError::InvalidScalar);
                    }
                }
                Some(Dormant::Halted) => {
                    if s.board.cpu_next_at < at || s.board.halt_sample_at < at {
                        return Err(StateError::InvalidScalar);
                    }
                }
                Some(Dormant::Stopped | Dormant::Locked) => {}
            }
        }
        Ok(())
    }
}

fn describe<T: Pod, W: Put>(w: &mut W, path: [u8; 4], tag: [u8; 4], version: u16) {
    w.put(&path);
    w.put(&tag);
    version.put(w);
    T::describe(w);
}

fn hash<T: Pod>(f: &mut impl FnMut([u8; 4], [u8; 4], u64), path: [u8; 4], tag: [u8; 4], value: &T) {
    f(path, tag, top_state::scalar_hash(path, tag, value));
}

impl FileMachine for Machine {
    fn visit<V: Visitor>(s: &mut GbScalars, v: &mut V) -> Result<(), Error> {
        visit(v, BOARD_PATH, BOARD_CHUNK, BOARD_VERSION, &mut s.board)?;
        visit(v, CPU_PATH, CPU_CHUNK, Sm83::VERSION, &mut s.cpu)?;
        visit(v, PPU_PATH, PPU_CHUNK, GbPpu::VERSION, &mut s.ppu)?;
        visit(
            v,
            TIMER_PATH,
            TIMER_CHUNK,
            GbTimerState::VERSION,
            &mut s.timer,
        )?;
        visit(
            v,
            JOY_PATH,
            JOY_CHUNK,
            GbJoypadState::VERSION,
            &mut s.joypad,
        )?;
        visit(
            v,
            SIO_PATH,
            SIO_CHUNK,
            GbSerialState::VERSION,
            &mut s.serial,
        )?;
        visit(v, DMA_PATH, DMA_CHUNK, GbDmaState::VERSION, &mut s.dma)?;
        visit(v, CART_PATH, CART_CHUNK, GbCart::VERSION, &mut s.cart)?;
        visit(v, APU_PATH, Apu::CHUNK, Apu::VERSION, &mut s.apu)?;
        visit(v, MIXER_PATH, MIXER_CHUNK, CHUNK_VERSION, &mut s.mixer)
    }
}

fn visit<T: Pod, V: Visitor>(
    v: &mut V,
    path: [u8; 4],
    tag: [u8; 4],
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

/// Reusable File staging and directory for a standalone Game Boy console.
pub struct GbFileTools {
    scratch: Scratch<Machine>,
    directory: Directory,
    bound: usize,
}

impl GbFileTools {
    #[must_use]
    pub const fn size_bound(&self) -> usize {
        self.bound
    }
}

impl System<Gb> {
    /// Allocate reusable File staging tools for this Game Boy console.
    ///
    /// # Errors
    /// Refuses unrepresentable state buffer sizes.
    pub fn gb_file_tools(&self) -> Result<GbFileTools, Error> {
        let mut scratch = self.state_scratch();
        let (bound, chunks) = with_identity(
            self.machine.sys.parameters,
            self.machine.sys.medium(),
            |id| file::buffer_requirements(&self.machine, id, &mut scratch),
        )?;
        Ok(GbFileTools {
            scratch,
            directory: Directory::try_new(chunks)?,
            bound,
        })
    }

    /// Encode a portable File snapshot at the current canonical cut.
    ///
    /// # Errors
    /// Refuses provisional cuts, unregistered schemas or short buffers.
    pub fn gb_save_file(&self, out: &mut [u8], tools: &mut GbFileTools) -> Result<usize, Error> {
        with_identity(
            self.machine.sys.parameters,
            self.machine.sys.medium(),
            |id| file::encode(&self.machine, id, out, &mut tools.scratch),
        )
    }

    /// Validate and atomically install a portable File snapshot.
    ///
    /// # Errors
    /// Refuses incompatible or malformed images without altering live state.
    pub fn gb_load_file(
        &mut self,
        bytes: &[u8],
        tools: &mut GbFileTools,
    ) -> Result<LoadReport, Error> {
        let params = self.machine.sys.parameters;
        let medium = self.machine.sys.medium();
        let report = with_identity(params, medium, |id| {
            file::decode(
                &mut self.machine,
                id,
                bytes,
                &mut tools.scratch,
                &mut tools.directory,
                MediaPolicy::Require,
            )
        })?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(report)
    }

    /// Exact byte length of a Positional snapshot for this console.
    #[must_use]
    pub const fn gb_positional_len(&self) -> usize {
        top_state::size_bound(&self.machine)
    }

    /// Encode a Positional snapshot at the current canonical cut.
    ///
    /// # Errors
    /// Refuses a provisional cut or short buffer.
    pub fn gb_encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        top_state::encode(&self.machine, Form::Positional, out, scratch)
    }

    /// Validate and atomically install a Positional snapshot.
    ///
    /// # Errors
    /// Refuses incompatible or malformed images without altering live state.
    pub fn gb_decode(
        &mut self,
        bytes: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        if bytes.len() != self.gb_positional_len() {
            return Err(StateError::Layout);
        }
        top_state::decode_checked(
            &mut self.machine,
            Form::Positional,
            bytes,
            scratch,
            Machine::validate_cut,
        )?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }
}
