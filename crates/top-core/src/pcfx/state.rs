// SPDX-License-Identifier: MPL-2.0
//! PC-FX Slot, Positional and File state (ADR-0037 §8).
//!
//! ROM is immutable configuration. The CPU snapshot and the board grant have
//! independent encodings and must agree before any staged state can commit.

use sha2::{Digest, Sha256};
use top_state::{
    Form, Get, MemBlock, Pod, Put, Scratch, StateError, Stateful,
    file::{
        self, Directory, Error, FileMachine, Identity, IdentityField, LoadReport, MediaPolicy,
        Medium, PowerOn, Schema, Visitor,
    },
};
use top_time::{PcfxTimebase, Time};
use top_v810::{Cpu, Halt, Snapshot};

use super::{
    Pcfx, PcfxMachine, PcfxProfile, Q, RUN_HORIZON,
    backup::{CARD_PATH, INTERNAL_PATH},
    board::{PCFX_FXBMP_SIZE, PCFX_IRQ_KPORT, PCFX_IRQ_TIMER, PCFX_RAM_SIZE},
    bus::{BoardBus, Gates, Receipt},
    huc6261::Timing,
    input::KPort,
    machine::{ClockState, POLICY},
};
use crate::System;

pub(super) const RAM_PATH: [u8; 4] = *b"PCF0";
const CPU_PATH: [u8; 4] = *b"CPU0";
const INPUT_PATH: [u8; 4] = *b"INPT";
const MIXER_PATH: [u8; 4] = *b"MIX0";
const VIDEO_PATH: [u8; 4] = *b"VCE0";
const BOARD: [u8; 4] = *b"PCFB";

pub struct Parameters {
    pub(super) profile: PcfxProfile,
    bios: [u8; 20],
    medium: [Medium; 1],
}

impl Clone for Parameters {
    fn clone(&self) -> Self {
        Self {
            profile: self.profile,
            bios: self.bios,
            medium: [Medium {
                hash: self.medium[0].hash,
                len: self.medium[0].len,
            }],
        }
    }
}

impl Parameters {
    pub(super) fn new(profile: PcfxProfile, bios: [u8; 20], image: &[u8]) -> Self {
        Self {
            profile,
            bios,
            medium: [Medium {
                hash: Sha256::digest(image).into(),
                len: image.len() as u64,
            }],
        }
    }

    fn geometry(&self) -> [u8; 15] {
        let mut bytes = [0; 15];
        bytes[1] = self.profile.bios() as u8;
        bytes[2] = 2;
        bytes[3..7].copy_from_slice(
            &u32::try_from(PCFX_RAM_SIZE)
                .expect("stock DRAM size")
                .to_le_bytes(),
        );
        if self.profile.fxbmp() {
            bytes[7..11].copy_from_slice(
                &u32::try_from(PCFX_FXBMP_SIZE)
                    .expect("stock backup card size")
                    .to_le_bytes(),
            );
            bytes[11..15].copy_from_slice(&0xe800_0000u32.to_le_bytes());
        }
        bytes
    }

    pub(super) fn fingerprint(&self) -> [u8; 16] {
        let mut hash = Sha256::new();
        hash.update(POLICY);
        hash.update(self.bios);
        hash.update(self.geometry());
        hash.update(top_v810::BEHAVIOUR_REV.to_le_bytes());
        let mut result = [0; 16];
        result.copy_from_slice(&hash.finalize()[..16]);
        result
    }

    fn identity<T>(&self, f: impl FnOnce(&Identity<'_>) -> T) -> T {
        f(&Identity {
            major: 0,
            release: 1,
            power: PowerOn::default(),
            fields: &[
                IdentityField {
                    name: "composition",
                    bytes: POLICY,
                },
                IdentityField {
                    name: "BIOS SHA-1",
                    bytes: &self.bios,
                },
                IdentityField {
                    name: "board geometry",
                    bytes: &self.geometry(),
                },
                IdentityField {
                    name: "V810 continuation",
                    bytes: &file::layout::<Snapshot>().to_le_bytes(),
                },
            ],
            manifest: &self.medium,
        })
    }
}

#[derive(Clone, Copy, Pod)]
struct Board {
    #[id(1)]
    clock: ClockState,
    #[id(2)]
    gates: Gates,
}

#[derive(Clone, Copy, Pod)]
pub struct PcfxScalars {
    #[id(1)]
    card: Option<u64>,
    #[id(2)]
    internal: u64,
    #[id(3)]
    cpu: Snapshot,
    #[id(4)]
    input: KPort,
    #[id(5)]
    pcm: u64,
    #[id(6)]
    board: Board,
    #[id(7)]
    video: Timing,
}

impl PcfxMachine {
    pub(super) fn scalars(&self) -> PcfxScalars {
        PcfxScalars {
            card: self.bus.card.as_ref().map(|card| card.generation),
            internal: self.bus.internal.generation,
            cpu: self.cpu.snapshot(),
            input: self.bus.kport,
            pcm: self.pcm,
            board: Board {
                clock: self.clock,
                gates: self.bus.gates,
            },
            video: self.bus.encoder,
        }
    }
}

fn cpu(s: &PcfxScalars) -> Result<Cpu, StateError> {
    let mut cpu = Cpu::new();
    cpu.restore(s.cpu, s.board.clock.receipt.map(Receipt::state))?;
    Ok(cpu)
}

impl Stateful for PcfxMachine {
    type Scalars = PcfxScalars;
    type Config = Parameters;
    const CHUNK: [u8; 4] = BOARD;
    const VERSION: u16 = 1;

    fn config(&self) -> &Parameters {
        &self.params
    }

    fn save_scalars(&self, out: &mut PcfxScalars) {
        *out = self.scalars();
    }

    fn load_scalars(&mut self, s: &PcfxScalars) {
        self.cpu = cpu(s).expect("validated V810 snapshot and receipt");
        self.clock = s.board.clock;
        self.bus.gates = s.board.gates;
        self.bus.kport = s.input;
        self.bus.encoder = s.video;
        self.pcm = s.pcm;
        self.bus.internal.generation = s.internal;
        if let Some(card) = &mut self.bus.card {
            card.generation = s.card.unwrap_or_default();
        }
    }

    fn validate(s: &PcfxScalars, config: &Parameters) -> Result<(), StateError> {
        cpu(s)?;
        if (config.profile.fxbmp() != s.card.is_some())
            || s.board.clock.reset != s.cpu.reset_pending()
            || s.board.clock.locked != s.cpu.caxi_bus_locked()
            || s.pcm == 0
            || s.board.clock.handler.is_some_and(|pc| pc & 1 != 0)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    fn validate_cut(s: &PcfxScalars, config: &Parameters, cut: Time) -> Result<(), StateError> {
        Self::validate(s, config)?;
        let c = s.board.clock;
        let edge = cut.edge;
        if !PcfxTimebase.is_live(cut)
            || edge > RUN_HORIZON
            || c.ordinal > edge
            || !s.board.gates.valid(edge)
            || !s.input.valid(edge)
            || !s.video.valid(edge)
            || s.pcm != edge.div_ceil(PcfxTimebase::SAMPLE).max(1)
            || [s.card.unwrap_or_default(), s.internal]
                .iter()
                .any(|&generation| {
                    generation
                        > edge / Q + c.host_ordinal.saturating_mul(2).min(RUN_HORIZON / Q) + 1
                })
        {
            return Err(StateError::InvalidScalar);
        }
        let mut prior = None;
        let mut empty = false;
        for (index, event) in c.host.iter().enumerate() {
            if let Some(event) = event {
                let key = (event.at, event.ordinal);
                if empty
                    || event.at < edge
                    || event.ordinal >= c.host_ordinal
                    || c.host[..index]
                        .iter()
                        .flatten()
                        .any(|prior| prior.ordinal == event.ordinal)
                    || !event.valid()
                    || prior.is_some_and(|p| p >= key)
                {
                    return Err(StateError::InvalidScalar);
                }
                prior = Some(key);
            } else {
                empty = true;
            }
        }
        let current_cpu = cpu(s)?;
        let lines = (u8::from(s.input.irq) << PCFX_IRQ_KPORT)
            | (u8::from(s.board.gates.timer.irq()) << PCFX_IRQ_TIMER);
        if current_cpu.interrupts() != s.board.gates.irq.pins(lines) {
            return Err(StateError::InvalidScalar);
        }
        if let Some(receipt) = c.receipt {
            let beat = receipt.grant().beat;
            if !BoardBus::validate_receipt(receipt, s.board.gates, edge, c.ordinal)
                || (receipt.result.is_none() && c.cpu_at != receipt.effect)
                || (beat.write.is_some() && receipt.result.is_some_and(|data| data != 0))
            {
                return Err(StateError::InvalidScalar);
            }
        }
        if c.cpu_at == u64::MAX {
            if current_cpu.halt() == Halt::Running || c.receipt.is_some() || c.reset {
                return Err(StateError::InvalidScalar);
            }
        } else {
            let distance = c
                .receipt
                .filter(|r| r.result.is_none())
                .map_or(Q, |r| u64::from(r.wait) * Q);
            if !super::valid_clock_deadline(c.cpu_at, edge, distance) {
                return Err(StateError::InvalidScalar);
            }
        }
        Ok(())
    }

    fn blocks<F: FnMut(&MemBlock)>(&self, mut f: F) {
        f(&self.bus.internal.cells);
        if let Some(card) = &self.bus.card {
            f(&card.cells);
        }
        f(&self.bus.dram);
    }

    fn blocks_mut<F: FnMut(&mut MemBlock)>(&mut self, mut f: F) {
        f(&mut self.bus.internal.cells);
        if let Some(card) = &mut self.bus.card {
            f(&mut card.cells);
        }
        f(&mut self.bus.dram);
    }

    fn describe_instances<W: Put>(w: &mut W) {
        describe(w, true);
    }

    fn describe_positional<W: Put>(&self, w: &mut W) {
        describe(w, self.params.profile.fxbmp());
    }

    fn positional_scalar_len(&self) -> usize {
        PcfxScalars::WIRE_LEN - <Option<u64>>::WIRE_LEN
            + if self.params.profile.fxbmp() {
                u64::WIRE_LEN
            } else {
                0
            }
    }

    fn put_positional<W: Put>(&self, s: &PcfxScalars, w: &mut W) {
        s.internal.put(w);
        if let Some(card) = s.card {
            card.put(w);
        }
        s.cpu.put(w);
        s.input.put(w);
        s.pcm.put(w);
        s.board.put(w);
        s.video.put(w);
    }

    fn get_positional<R: Get>(&self, s: &mut PcfxScalars, r: &mut R) -> Result<(), StateError> {
        s.internal.get(r)?;
        s.card = None;
        if self.params.profile.fxbmp() {
            let mut generation = 0u64;
            generation.get(r)?;
            s.card = Some(generation);
        }
        s.cpu.get(r)?;
        s.input.get(r)?;
        s.pcm.get(r)?;
        s.board.get(r)?;
        s.video.get(r)
    }

    fn scalar_instances<F: FnMut([u8; 4], [u8; 4], u64)>(s: &PcfxScalars, f: F) {
        hash(s, f);
    }
}

fn hash(s: &PcfxScalars, mut f: impl FnMut([u8; 4], [u8; 4], u64)) {
    fn one(
        f: &mut impl FnMut([u8; 4], [u8; 4], u64),
        path: [u8; 4],
        tag: [u8; 4],
        value: &impl Pod,
    ) {
        f(path, tag, top_state::scalar_hash(path, tag, value));
    }
    one(&mut f, INTERNAL_PATH, *b"FXBI", &s.internal);
    if let Some(card) = s.card {
        one(&mut f, CARD_PATH, *b"FXBM", &card);
    }
    one(&mut f, CPU_PATH, *b"V810", &s.cpu);
    one(&mut f, INPUT_PATH, *b"FXIN", &s.input);
    one(&mut f, MIXER_PATH, *b"FXMX", &s.pcm);
    one(&mut f, RAM_PATH, BOARD, &s.board);
    one(&mut f, VIDEO_PATH, *b"6261", &s.video);
}

fn describe(w: &mut impl Put, card: bool) {
    fn one<T: Pod>(w: &mut impl Put, path: [u8; 4], tag: [u8; 4]) {
        w.put(&path);
        w.put(&tag);
        1u16.put(w);
        T::describe(w);
    }
    w.put(b"PCFP");
    one::<u64>(w, INTERNAL_PATH, *b"FXBI");
    if card {
        one::<u64>(w, CARD_PATH, *b"FXBM");
    }
    one::<Snapshot>(w, CPU_PATH, *b"V810");
    one::<KPort>(w, INPUT_PATH, *b"FXIN");
    one::<u64>(w, MIXER_PATH, *b"FXMX");
    one::<Board>(w, RAM_PATH, BOARD);
    one::<Timing>(w, VIDEO_PATH, *b"6261");
}

impl FileMachine for PcfxMachine {
    fn visit<V: Visitor>(s: &mut PcfxScalars, v: &mut V) -> Result<(), Error> {
        visit(s, v)
    }

    fn visit_configured<V: Visitor>(&self, s: &mut PcfxScalars, v: &mut V) -> Result<(), Error> {
        if self.params.profile.fxbmp() {
            s.card = Some(s.card.unwrap_or_default());
        } else {
            s.card = None;
        }
        visit(s, v)
    }
}

fn visit(s: &mut PcfxScalars, v: &mut impl Visitor) -> Result<(), Error> {
    fn one<T: Pod>(
        v: &mut impl Visitor,
        path: [u8; 4],
        tag: [u8; 4],
        value: &mut T,
    ) -> Result<(), Error> {
        v.instance(
            path,
            &Schema {
                tag,
                version: 1,
                previous: None,
            },
            value,
        )
    }
    one(v, INTERNAL_PATH, *b"FXBI", &mut s.internal)?;
    if let Some(card) = &mut s.card {
        one(v, CARD_PATH, *b"FXBM", card)?;
    }
    one(v, CPU_PATH, *b"V810", &mut s.cpu)?;
    one(v, INPUT_PATH, *b"FXIN", &mut s.input)?;
    one(v, MIXER_PATH, *b"FXMX", &mut s.pcm)?;
    one(v, RAM_PATH, BOARD, &mut s.board)?;
    one(v, VIDEO_PATH, *b"6261", &mut s.video)
}

pub struct PcfxFileTools {
    scratch: Scratch<PcfxMachine>,
    directory: Directory,
    pub bound: usize,
}

impl System<Pcfx> {
    #[must_use]
    pub const fn pcfx_positional_len(&self) -> usize {
        top_state::size_bound(&self.machine)
    }

    #[must_use]
    pub fn pcfx_replay_fingerprint(&self) -> [u8; 16] {
        self.machine.sys.params.fingerprint()
    }

    /// # Errors
    /// Refuses a provisional cut or short output buffer.
    pub fn pcfx_encode(
        &self,
        out: &mut [u8],
        scratch: &mut Scratch<PcfxMachine>,
    ) -> Result<(), StateError> {
        top_state::encode(&self.machine, Form::Positional, out, scratch)
    }

    /// # Errors
    /// Refuses invalid identity, layout or continuations before applying them.
    pub fn pcfx_decode(
        &mut self,
        bytes: &[u8],
        scratch: &mut Scratch<PcfxMachine>,
    ) -> Result<(), StateError> {
        top_state::decode(&mut self.machine, Form::Positional, bytes, scratch)?;
        self.debug_epoch = self.debug_epoch.wrapping_add(1);
        Ok(())
    }

    /// # Errors
    /// Refuses unrepresentable state buffer sizes.
    pub fn pcfx_file_tools(&self) -> Result<PcfxFileTools, Error> {
        let mut scratch = self.state_scratch();
        let (bound, chunks) = self
            .machine
            .sys
            .params
            .identity(|id| file::buffer_requirements(&self.machine, id, &mut scratch))?;
        Ok(PcfxFileTools {
            scratch,
            directory: Directory::try_new(chunks)?,
            bound,
        })
    }

    /// # Errors
    /// Refuses an unregistered schema, provisional cut or short output buffer.
    pub fn pcfx_save_file(
        &self,
        out: &mut [u8],
        tools: &mut PcfxFileTools,
    ) -> Result<usize, Error> {
        self.machine
            .sys
            .params
            .identity(|id| file::encode(&self.machine, id, out, &mut tools.scratch))
    }

    /// # Errors
    /// Refuses mismatched identity or invalid scalars without touching live state.
    pub fn pcfx_load_file(
        &mut self,
        bytes: &[u8],
        tools: &mut PcfxFileTools,
    ) -> Result<LoadReport, Error> {
        let params = self.machine.sys.params.clone();
        let report = params.identity(|id| {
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
}
