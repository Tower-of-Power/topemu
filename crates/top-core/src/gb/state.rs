// SPDX-License-Identifier: MPL-2.0
//! Game Boy family savestate layout, validation and portable File tools (ADR-0025 §6).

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
    Gb, Machine, System,
    board::{GbBoardState, GbDmaState, GbProfile},
    boot::{BootClass, BootRole},
    cart::{GbCartConfig, GbCartScalars},
    joypad::GbJoypadState,
    ppu_shell::profile_to_ppu_model,
    serial::GbSerialState,
    timer::GbTimerState,
};

pub(super) const POLICY: &[u8] = b"GB/SM83/DMG-MGB/tie-v1/frame-cut-3/ppu-v1/cart-starter-v1";

pub(super) const BOARD_PATH: [u8; 4] = [0, 0, 0, 0];
pub(super) const CPU_PATH: [u8; 4] = [1, 0, 0, 0];
pub(super) const PPU_PATH: [u8; 4] = [2, 0, 0, 0];
pub(super) const TIMER_PATH: [u8; 4] = [3, 0, 0, 0];
pub(super) const JOY_PATH: [u8; 4] = [4, 0, 0, 0];
pub(super) const SIO_PATH: [u8; 4] = [5, 0, 0, 0];
pub(super) const DMA_PATH: [u8; 4] = [6, 0, 0, 0];
pub(super) const CART_PATH: [u8; 4] = [7, 0, 0, 0];

pub(super) const BOARD_CHUNK: [u8; 4] = *b"GBBD";
pub(super) const CPU_CHUNK: [u8; 4] = Sm83::CHUNK;
pub(super) const PPU_CHUNK: [u8; 4] = GbPpu::CHUNK;
pub(super) const TIMER_CHUNK: [u8; 4] = GbTimerState::CHUNK;
pub(super) const JOY_CHUNK: [u8; 4] = GbJoypadState::CHUNK;
pub(super) const SIO_CHUNK: [u8; 4] = GbSerialState::CHUNK;
pub(super) const DMA_CHUNK: [u8; 4] = GbDmaState::CHUNK;
pub(super) const CART_CHUNK: [u8; 4] = GbCartScalars::CHUNK;

pub(super) const BEHAVIOUR_EPOCH: u32 = 1;
const CHUNK_VERSION: u16 = 1;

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
    const VERSION: u16 = CHUNK_VERSION;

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
        self.cart.restore(&src.cart);
    }

    fn describe_instances<W: Put>(w: &mut W) {
        describe::<GbBoardState, _>(w, BOARD_PATH, BOARD_CHUNK);
        describe::<top_sm83::Snapshot, _>(w, CPU_PATH, CPU_CHUNK);
        describe::<GbPpu, _>(w, PPU_PATH, PPU_CHUNK);
        describe::<GbTimerState, _>(w, TIMER_PATH, TIMER_CHUNK);
        describe::<GbJoypadState, _>(w, JOY_PATH, JOY_CHUNK);
        describe::<GbSerialState, _>(w, SIO_PATH, SIO_CHUNK);
        describe::<GbDmaState, _>(w, DMA_PATH, DMA_CHUNK);
        describe::<GbCartScalars, _>(w, CART_PATH, CART_CHUNK);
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
    }

    fn validate(s: &GbScalars, params: &GbParameters) -> Result<(), StateError> {
        Sm83::validate(&s.cpu, &params.profile.sm83_model())?;
        GbPpu::validate(&s.ppu, &profile_to_ppu_model(params.profile))?;
        GbTimerState::validate(&s.timer, &())?;
        GbJoypadState::validate(&s.joypad, &())?;
        GbSerialState::validate(&s.serial, &())?;
        GbDmaState::validate(&s.dma, &())?;
        GbCartScalars::validate(&s.cart, &params.cart.mapper)?;
        s.board.validate_board(params.profile)?;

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

    fn validate_cut(s: &GbScalars, params: &GbParameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, params)?;
        if !GbTimebase.is_live(cut) {
            return Err(StateError::InvalidScalar);
        }
        let at = cut.edge;
        if s.board.frame_start > at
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

        let mut cpu = Sm83::new(params.profile.sm83_model(), Registers::default());
        cpu.restore(&s.cpu)?;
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

fn describe<T: Pod, W: Put>(w: &mut W, path: [u8; 4], tag: [u8; 4]) {
    w.put(&path);
    w.put(&tag);
    CHUNK_VERSION.put(w);
    T::describe(w);
}

fn hash<T: Pod>(f: &mut impl FnMut([u8; 4], [u8; 4], u64), path: [u8; 4], tag: [u8; 4], value: &T) {
    f(path, tag, top_state::scalar_hash(path, tag, value));
}

impl FileMachine for Machine {
    fn visit<V: Visitor>(s: &mut GbScalars, v: &mut V) -> Result<(), Error> {
        visit(v, BOARD_PATH, BOARD_CHUNK, &mut s.board)?;
        visit(v, CPU_PATH, CPU_CHUNK, &mut s.cpu)?;
        visit(v, PPU_PATH, PPU_CHUNK, &mut s.ppu)?;
        visit(v, TIMER_PATH, TIMER_CHUNK, &mut s.timer)?;
        visit(v, JOY_PATH, JOY_CHUNK, &mut s.joypad)?;
        visit(v, SIO_PATH, SIO_CHUNK, &mut s.serial)?;
        visit(v, DMA_PATH, DMA_CHUNK, &mut s.dma)?;
        visit(v, CART_PATH, CART_CHUNK, &mut s.cart)
    }
}

fn visit<T: Pod, V: Visitor>(
    v: &mut V,
    path: [u8; 4],
    tag: [u8; 4],
    value: &mut T,
) -> Result<(), Error> {
    v.instance(
        path,
        &Schema {
            tag,
            version: CHUNK_VERSION,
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
