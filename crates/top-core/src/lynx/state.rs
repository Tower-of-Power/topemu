// SPDX-License-Identifier: MPL-2.0
use sha2::{Digest, Sha256};

use top_6502::{Cpu, Lines, M65sc02, M65sc02BitOps, Profile, Registers, Snapshot, Timing};
use top_cart::lynx::cart::{self, CART_PATH, CartState};
use top_cart::lynx::{BankKind, BootMode, Eeprom, Resolved};
use top_lynx::audio::{self, LynxMixer};
use top_mikey::{
    Audio, LCD_CHUNK, LCD_VERSION, Lcd, Mikey, MikeyState, UART_CHUNK, UART_VERSION, Uart,
};
use top_state::{
    Form, MemBlock, Pod, Put, Scratch, StateError, Stateful,
    file::{
        self, Directory, Error, FileMachine, Identity, IdentityField, LoadReport, MediaPolicy,
        Medium, PowerOn, Schema, Visitor,
    },
};
use top_suzy::Suzy;
use top_time::{DomainId, Time};

use super::{
    Lynx, LynxBoot, LynxConfig, LynxModel, Machine,
    board::{LynxBoard, MAX_CYCLE, MainCpu, POLICY},
};
use crate::System;

const BOARD: [u8; 4] = *b"LXBD";
const CPU: [u8; 4] = *b"65SC";
const BOARD_PATH: [u8; 4] = [0; 4];
const CPU_PATH: [u8; 4] = [1, 0, 0, 0];
const MIKEY_PATH: [u8; 4] = [2, 0, 0, 0];
const SUZY_PATH: [u8; 4] = [3, 0, 0, 0];
const LCD_PATH: [u8; 4] = [5, 0, 0, 0];
const AUDIO_PATH: [u8; 4] = [6, 0, 0, 0];
const MIXER_PATH: [u8; 4] = [7, 0, 0, 0];
const UART_PATH: [u8; 4] = [8, 0, 0, 0];

const fn bank_kind_tag(kind: BankKind) -> u8 {
    match kind {
        BankKind::Unused => 0,
        BankKind::Rom => 1,
        BankKind::Ram => 2,
        BankKind::PersistentRam => 3,
    }
}

pub struct Parameters {
    pub(super) config: LynxConfig,
    pub(super) eeprom: Eeprom,
    pub(super) bll_active: bool,
    media: [Medium; 2],
    geometry: [u8; 45],
}

impl Clone for Parameters {
    fn clone(&self) -> Self {
        Self {
            config: self.config,
            eeprom: self.eeprom,
            bll_active: self.bll_active,
            media: self.media(),
            geometry: self.geometry,
        }
    }
}

pub(super) const fn seat_path(path: [u8; 4], seat: u8) -> [u8; 4] {
    if seat == 0 {
        path
    } else {
        [seat, path[0], path[1], path[2]]
    }
}

impl Parameters {
    pub(super) fn new(config: LynxConfig, boot: Option<&LynxBoot>, cart: &Resolved<'_>) -> Self {
        let profile = cart.board();
        let (boot_kind, bll_active, bll_load_addr, bll_payload_len, boot_medium) =
            match cart.boot_mode() {
                BootMode::BllDirectLoad {
                    load_addr,
                    payload_len,
                } => (
                    2u8,
                    true,
                    load_addr,
                    payload_len,
                    Medium {
                        hash: [0; 32],
                        len: 0,
                    },
                ),
                BootMode::StockBootRom => {
                    let boot = boot.expect("stock Lynx boot requires firmware");
                    (
                        u8::from(boot.stock),
                        false,
                        0,
                        0,
                        Medium {
                            hash: Sha256::digest(boot.bytes).into(),
                            len: 512,
                        },
                    )
                }
            };
        let mut geometry = [0; 45];
        geometry[0] = config.model as u8;
        geometry[1] = boot_kind;
        geometry[2] = u8::from(config.bll_direct_load);
        geometry[3] = match profile.eeprom {
            Eeprom::None => 0,
            Eeprom::Microwire(chip, org) => chip.lnx_code() | org.lnx_code(),
        };
        geometry[4..6].copy_from_slice(&bll_load_addr.to_le_bytes());
        geometry[6..8].copy_from_slice(&bll_payload_len.to_le_bytes());
        geometry[8] = cart.nvram_blank_fill();
        for ((bytes, bank), offset) in geometry[9..]
            .chunks_exact_mut(9)
            .zip(profile.geometry.banks)
            .zip(cart.rom_offsets())
        {
            bytes[0] = bank_kind_tag(bank.kind);
            bytes[1..3].copy_from_slice(&bank.page_size.to_le_bytes());
            bytes[3..5].copy_from_slice(&bank.blocks.to_le_bytes());
            let offset = u32::try_from(offset).expect("checked Lynx ROM offset");
            bytes[5..].copy_from_slice(&offset.to_le_bytes());
        }
        Self {
            config,
            eeprom: profile.eeprom,
            bll_active,
            media: [
                boot_medium,
                Medium {
                    hash: cart.payload_sha256(),
                    len: cart.payload().len() as u64,
                },
            ],
            geometry,
        }
    }

    pub(super) fn fingerprint(&self) -> [u8; 16] {
        let mut digest = Sha256::new();
        digest.update(POLICY);
        digest.update(self.config.seed.to_le_bytes());
        digest.update(self.geometry);
        for medium in &self.media {
            digest.update(medium.hash);
            digest.update(medium.len.to_le_bytes());
        }
        let mut fingerprint = [0; 16];
        fingerprint.copy_from_slice(&digest.finalize()[..16]);
        fingerprint
    }

    pub(super) fn media(&self) -> [Medium; 2] {
        self.media.each_ref().map(|medium| Medium {
            hash: medium.hash,
            len: medium.len,
        })
    }

    fn with_identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 0,
            release: 1,
            power: PowerOn {
                seed: self.config.seed,
                ..PowerOn::default()
            },
            fields: &[
                IdentityField {
                    name: "composition",
                    bytes: POLICY,
                },
                IdentityField {
                    name: "model, boot and cartridge geometry",
                    bytes: &self.geometry,
                },
            ],
            manifest: &self.media,
        })
    }
}

#[derive(Clone, Copy, Pod)]
pub struct LynxScalars {
    #[id(1)]
    board: LynxBoard,
    #[id(2)]
    cpu: Snapshot,
    #[id(3)]
    mikey: MikeyState,
    #[id(4)]
    suzy: Suzy,
    #[id(5)]
    cart: CartState,
    #[id(6)]
    lcd: Lcd,
    #[id(7)]
    audio: top_mikey::Audio,
    #[id(8)]
    mixer: LynxMixer,
    #[id(9)]
    uart: Uart,
}

impl Machine {
    pub(super) fn scalars(&self) -> LynxScalars {
        let (mikey, lcd, uart) = self.bus.mikey.scalars();
        LynxScalars {
            board: self.bus.board,
            cpu: match &self.cpu {
                MainCpu::I(cpu) => cpu.snapshot(),
                MainCpu::II(cpu) => cpu.snapshot(),
            },
            mikey,
            suzy: self.bus.suzy,
            cart: self.bus.cart.state(),
            lcd,
            audio: self.bus.audio,
            mixer: self.bus.mixer,
            uart,
        }
    }
}

impl Stateful for Machine {
    type Scalars = LynxScalars;
    type Config = Parameters;
    const CHUNK: [u8; 4] = BOARD;
    const VERSION: u16 = 1;

    fn config(&self) -> &Parameters {
        &self.parameters
    }

    fn save_scalars(&self, out: &mut LynxScalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, s: &LynxScalars) {
        match &mut self.cpu {
            MainCpu::I(cpu) => cpu.load_scalars(&s.cpu),
            MainCpu::II(cpu) => cpu.load_scalars(&s.cpu),
        }
        self.bus.board = s.board;
        self.bus.mikey = Mikey::from_scalars(s.mikey, s.lcd, s.uart);
        self.bus.suzy = s.suzy;
        self.bus.cart.load_state(s.cart);
        self.bus.audio = s.audio;
        self.bus.mixer = s.mixer;
        self.bus.pcm.sync_edge(&s.mixer);
    }

    fn describe_instances<W: Put>(w: &mut W) {
        LynxScalars::describe_scoped(w, 0);
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &LynxScalars, f: F) {
        s.hash_scoped(0, f);
    }

    fn validate(s: &LynxScalars, parameters: &Parameters) -> Result<(), StateError> {
        match parameters.config.model {
            LynxModel::LynxI => Cpu::<M65sc02>::validate(&s.cpu, &())?,
            LynxModel::LynxII => Cpu::<M65sc02BitOps>::validate(&s.cpu, &())?,
        }
        let lynx_ii = parameters.config.model.lynx_ii();
        let mikey = Mikey::from_scalars(s.mikey, s.lcd, s.uart);
        let pins = mikey.cart_pins();
        if !mikey.valid(lynx_ii)
            || !s.audio.valid(lynx_ii, mikey.timer7_period())
            || !s.mixer.valid(s.audio.stems(), s.audio.active_weights())
            || !s.suzy.valid()
            || !s.cart.valid(pins.strobe, pins.audin, parameters.eeprom)
            || (mikey.sleeping() && (!s.suzy.eligible() || mikey.done_pending()))
            || (!s.board.map_written && s.board.map != 0)
            || s.board.row.is_some_and(|row| row & 15 != 0)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_cut(s: &LynxScalars, parameters: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, parameters)?;
        if cut.domain != DomainId::Lynx || cut.edge == u64::MAX || !s.mixer.valid_cut(cut.edge) {
            return Err(StateError::InvalidScalar);
        }
        let mut last = Some(cut.edge);
        for edge in s.board.inputs {
            if let Some(edge) = edge {
                if !edge.valid(cut.edge) || last.is_none_or(|prior| prior > edge.tick) {
                    return Err(StateError::InvalidScalar);
                }
                last = Some(edge.tick);
            } else {
                last = None;
            }
        }
        match parameters.config.model {
            LynxModel::LynxI => validate_cpu_cut::<M65sc02>(s, cut.edge),
            LynxModel::LynxII => validate_cpu_cut::<M65sc02BitOps>(s, cut.edge),
        }
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.bus.dram);
        self.bus.cart.blocks(f);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.bus.dram);
        self.bus.cart.blocks_mut(f);
    }
}

impl LynxScalars {
    pub(super) const fn tx_drive(&self) -> bool {
        Mikey::from_scalars(self.mikey, self.lcd, self.uart).tx_pin_drive()
    }

    pub(super) const fn pcm_index(&self) -> u64 {
        self.mixer.index()
    }

    pub(super) fn describe_scoped(w: &mut impl Put, seat: u8) {
        describe::<LynxBoard>(w, seat_path(BOARD_PATH, seat), BOARD, Machine::VERSION);
        describe::<Snapshot>(w, seat_path(CPU_PATH, seat), CPU, 1);
        describe::<MikeyState>(
            w,
            seat_path(MIKEY_PATH, seat),
            top_mikey::CHUNK,
            top_mikey::VERSION,
        );
        describe::<Suzy>(
            w,
            seat_path(SUZY_PATH, seat),
            top_suzy::CHUNK,
            top_suzy::VERSION,
        );
        describe::<CartState>(w, seat_path(CART_PATH, seat), cart::CHUNK, cart::VERSION);
        describe::<Lcd>(w, seat_path(LCD_PATH, seat), LCD_CHUNK, LCD_VERSION);
        describe::<Audio>(
            w,
            seat_path(AUDIO_PATH, seat),
            top_mikey::AUDIO_CHUNK,
            top_mikey::AUDIO_VERSION,
        );
        describe::<LynxMixer>(
            w,
            seat_path(MIXER_PATH, seat),
            audio::MIXER_CHUNK,
            audio::MIXER_VERSION,
        );
        describe::<Uart>(w, seat_path(UART_PATH, seat), UART_CHUNK, UART_VERSION);
    }

    pub(super) fn hash_scoped(&self, seat: u8, mut f: impl FnMut([u8; 4], [u8; 4], u64)) {
        hash(&mut f, seat_path(BOARD_PATH, seat), BOARD, &self.board);
        hash(&mut f, seat_path(CPU_PATH, seat), CPU, &self.cpu);
        hash(
            &mut f,
            seat_path(MIKEY_PATH, seat),
            top_mikey::CHUNK,
            &self.mikey,
        );
        hash(
            &mut f,
            seat_path(SUZY_PATH, seat),
            top_suzy::CHUNK,
            &self.suzy,
        );
        hash(&mut f, seat_path(CART_PATH, seat), cart::CHUNK, &self.cart);
        hash(&mut f, seat_path(LCD_PATH, seat), LCD_CHUNK, &self.lcd);
        hash(
            &mut f,
            seat_path(AUDIO_PATH, seat),
            top_mikey::AUDIO_CHUNK,
            &self.audio,
        );
        hash(
            &mut f,
            seat_path(MIXER_PATH, seat),
            audio::MIXER_CHUNK,
            &self.mixer,
        );
        hash(&mut f, seat_path(UART_PATH, seat), UART_CHUNK, &self.uart);
    }
}

fn validate_cpu_cut<P: Profile>(s: &LynxScalars, cut: u64) -> Result<(), StateError> {
    let bad = StateError::InvalidScalar;
    let mikey = Mikey::from_scalars(s.mikey, s.lcd, s.uart);
    let mut cpu = Cpu::<P>::new(Registers::ZERO);
    cpu.load_scalars(&s.cpu);
    let Some((proposal, grant, timing)) = cpu.in_flight() else {
        return match s.board.request {
            Some(request) if request < cut && cpu.was_held() && cpu.proposal().is_some() => Ok(()),
            None if (cut == 0 || !mikey.powered())
                && !cpu.was_held()
                && cpu.proposal().is_some() =>
            {
                Ok(())
            }
            _ => Err(bad),
        };
    };
    if grant >= cut
        || s.board
            .request
            .is_none_or(|request| request > grant || (request < grant) != cpu.was_held())
    {
        return Err(bad);
    }
    let Some(end) = timing.end else {
        return if grant > u64::MAX - MAX_CYCLE && timing == Timing::default() {
            Ok(())
        } else {
            Err(bad)
        };
    };
    if end < cut
        || !(4..=MAX_CYCLE).contains(&(end - grant))
        || timing != Timing::timed(end - 1, end - 1, end)
    {
        return Err(bad);
    }
    let effected = cut == end;
    let sample_due = cpu.sample(proposal.id, end - 1, Lines::default()).is_ok();
    let effect_due = cpu.effect(proposal.id, end - 1, |_| 0).is_ok();
    if sample_due == effected || effect_due == effected || cpu.complete(proposal.id, end).is_err() {
        return Err(bad);
    }
    Ok(())
}

impl FileMachine for Machine {
    fn visit<V: Visitor>(s: &mut LynxScalars, v: &mut V) -> Result<(), Error> {
        s.visit_scoped(v, 0)
    }
}

impl LynxScalars {
    pub(super) fn visit_scoped(&mut self, v: &mut impl Visitor, seat: u8) -> Result<(), Error> {
        visit(
            v,
            seat_path(BOARD_PATH, seat),
            BOARD,
            Machine::VERSION,
            &mut self.board,
        )?;
        visit(v, seat_path(CPU_PATH, seat), CPU, 1, &mut self.cpu)?;
        visit(
            v,
            seat_path(MIKEY_PATH, seat),
            top_mikey::CHUNK,
            top_mikey::VERSION,
            &mut self.mikey,
        )?;
        visit(
            v,
            seat_path(SUZY_PATH, seat),
            top_suzy::CHUNK,
            top_suzy::VERSION,
            &mut self.suzy,
        )?;
        visit(
            v,
            seat_path(CART_PATH, seat),
            cart::CHUNK,
            cart::VERSION,
            &mut self.cart,
        )?;
        visit(
            v,
            seat_path(LCD_PATH, seat),
            LCD_CHUNK,
            LCD_VERSION,
            &mut self.lcd,
        )?;
        visit(
            v,
            seat_path(AUDIO_PATH, seat),
            top_mikey::AUDIO_CHUNK,
            top_mikey::AUDIO_VERSION,
            &mut self.audio,
        )?;
        visit(
            v,
            seat_path(MIXER_PATH, seat),
            audio::MIXER_CHUNK,
            audio::MIXER_VERSION,
            &mut self.mixer,
        )?;
        visit(
            v,
            seat_path(UART_PATH, seat),
            UART_CHUNK,
            UART_VERSION,
            &mut self.uart,
        )
    }
}

fn describe<T: Pod>(w: &mut impl Put, path: [u8; 4], tag: [u8; 4], version: u16) {
    w.put(&path);
    w.put(&tag);
    version.put(w);
    T::describe(w);
}

fn hash<T: Pod>(f: &mut impl FnMut([u8; 4], [u8; 4], u64), path: [u8; 4], tag: [u8; 4], value: &T) {
    f(path, tag, top_state::scalar_hash(path, tag, value));
}

fn visit<T: Pod>(
    v: &mut impl Visitor,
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

/// Reusable File serializer and decode staging area.
pub struct LynxFileTools {
    scratch: Scratch<Machine>,
    directory: Directory,
    pub bound: usize,
}

impl System<Lynx> {
    #[must_use]
    pub const fn lynx_positional_len(&self) -> usize {
        top_state::size_bound(&self.machine)
    }

    /// Compatibility fingerprint including model, boot and physical media.
    #[must_use]
    pub fn lynx_replay_fingerprint(&self) -> [u8; 16] {
        self.machine.sys.parameters.fingerprint()
    }

    /// # Errors
    /// Refuses a provisional cut or short output buffer.
    pub fn lynx_encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        top_state::encode(&self.machine, Form::Positional, out, scratch)
    }

    /// # Errors
    /// Refuses invalid input before applying any bytes to live state.
    pub fn lynx_decode(
        &mut self,
        input: &[u8],
        scratch: &mut Scratch<Machine>,
    ) -> Result<(), StateError> {
        top_state::decode(&mut self.machine, Form::Positional, input, scratch)?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    /// # Errors
    /// Refuses unrepresentable state buffer sizes.
    pub fn lynx_file_tools(&self) -> Result<LynxFileTools, Error> {
        let mut scratch = self.state_scratch();
        let (bound, chunks) = self
            .machine
            .sys
            .parameters
            .with_identity(|id| file::buffer_requirements(&self.machine, id, &mut scratch))?;
        Ok(LynxFileTools {
            scratch,
            directory: Directory::try_new(chunks)?,
            bound,
        })
    }

    /// # Errors
    /// Refuses a provisional cut, unregistered schema, or short buffer.
    pub fn lynx_save_file(
        &self,
        out: &mut [u8],
        tools: &mut LynxFileTools,
    ) -> Result<usize, Error> {
        self.machine
            .sys
            .parameters
            .with_identity(|id| file::encode(&self.machine, id, out, &mut tools.scratch))
    }

    /// # Errors
    /// Refuses mismatched identity or invalid continuations before committing
    /// state, including a partially executed Suzy sprite.
    pub fn lynx_load_file(
        &mut self,
        input: &[u8],
        tools: &mut LynxFileTools,
    ) -> Result<LoadReport, Error> {
        let identity_copy = self.machine.sys.parameters.clone();
        let report = identity_copy.with_identity(|id| {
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
