// SPDX-License-Identifier: MPL-2.0
//! CD bus and drive continuation, following the specification in the parent module.

use top_state::{MemBlock, Pod};
use top_time::PceTimebase as Grid;

use super::{
    CdView,
    playback::{self, AudioState, Playback},
};
use alloc::{boxed::Box, collections::VecDeque};

use super::{PhaseRecord, SectorRecord, TransferView};
use crate::{CdMedia, Frame};

pub(in crate::pce) const PATH: [u8; 4] = *b"CD00";
pub(in crate::pce) const CHUNK: [u8; 4] = *b"PCCD";
const DATA: u8 = 0x40;
const STATUS: u8 = 0x20;
const SUBCODE: u8 = 0x10;
const IRQ_SOURCES: u8 = 0x7c;
const RESET: u8 = 2;
const PAYLOAD: usize = 2048;
const LBA_MASK: u32 = 0x1f_ffff;
const LOG_LEN: usize = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
pub enum BusPhase {
    #[default]
    BusFree = 0,
    Command = 1,
    Busy = 2,
    DataIn = 3,
    Status = 4,
    MessageIn = 5,
}

impl BusPhase {
    const fn signals(self) -> u8 {
        match self {
            Self::BusFree => 0,
            Self::Command => 0x90,
            Self::Busy => 0x80,
            Self::DataIn => 0x88,
            Self::Status => 0x98,
            Self::MessageIn => 0xb8,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommandRecord {
    pub at: u64,
    pub bytes: [u8; 10],
    pub len: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[repr(u8)]
enum EventKind {
    #[default]
    Command = 0,
    Request = 1,
    Good = 2,
    Reply = 3,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
struct PhaseEvent {
    #[id(1)]
    at: u64,
    #[id(2)]
    kind: EventKind,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub(in crate::pce) struct TrayEvent {
    #[id(1)]
    pub at: u64,
    #[id(2)]
    pub ordinal: u64,
    #[id(3)]
    pub disc: Option<u8>,
    #[id(4)]
    pub open: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
struct DataTransfer {
    #[id(1)]
    deadline: Option<u64>,
    #[id(2)]
    next_lba: u32,
    #[id(3)]
    remaining: u16,
    #[id(4)]
    head: u16,
    #[id(5)]
    tail: u16,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
#[allow(clippy::struct_excessive_bools)] // Independent bus pins and handshake latches.
struct Wires {
    #[id(1)]
    phase: BusPhase,
    #[id(2)]
    req: bool,
    #[id(3)]
    ack: bool,
    #[id(4)]
    accepted: bool,
    #[id(5)]
    reset_bsy: bool,
    #[id(6)]
    host: u8,
    #[id(7)]
    target: u8,
    #[id(8)]
    mask: u8,
    #[id(9)]
    flags: u8,
    #[id(10)]
    reset: u8,
    #[id(11)]
    auto_ack: Option<u64>,
    #[id(12)]
    event: Option<PhaseEvent>,
    #[id(13)]
    reselect: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod)]
pub(in crate::pce) struct DriveState {
    #[id(1)]
    wire: Wires,
    #[id(2)]
    command: [u8; 10],
    #[id(3)]
    command_len: u8,
    #[id(4)]
    sense: [u8; 4],
    #[id(5)]
    data: DataTransfer,
    #[id(6)]
    audio: AudioState,
    #[id(7)]
    fader: u8,
    #[id(8)]
    tray_open: bool,
    #[id(9)]
    disc: Option<u8>,
    #[id(10)]
    changed: bool,
}

impl DriveState {
    pub fn valid(&self, cut: u64, discs: usize) -> bool {
        let w = self.wire;
        let d = self.data;
        self.disc.is_none_or(|slot| usize::from(slot) < discs)
            && w.flags & !(DATA | STATUS | SUBCODE) == 0
            && w.mask < 128
            && w.reset < 16
            && w.reselect <= 8
            && (w.reselect == 0 || w.phase == BusPhase::Status)
            && (!w.accepted || w.ack && !w.req)
            && (!matches!(w.phase, BusPhase::BusFree | BusPhase::Busy) || !w.req)
            && (w.auto_ack.is_none() || w.phase == BusPhase::DataIn && w.accepted)
            && self.command_len <= 10
            && (w.phase != BusPhase::Command
                || self.command_len + u8::from(w.req) <= command_size(self.command[0]))
            && d.head <= d.tail
            && usize::from(d.tail) <= PAYLOAD
            && d.remaining <= 256
            && d.next_lba <= LBA_MASK
            && (d.remaining == 0) == d.deadline.is_none()
            && (d.deadline.is_none()
                || w.phase == BusPhase::DataIn && !self.tray_open && self.disc.is_some())
            && [d.deadline, w.auto_ack]
                .into_iter()
                .flatten()
                .all(|at| at >= cut)
            && w.event.is_none_or(|e| {
                e.at >= cut
                    && match e.kind {
                        EventKind::Command => true,
                        EventKind::Request | EventKind::Reply => w.phase == BusPhase::Command,
                        EventKind::Good => matches!(w.phase, BusPhase::Command | BusPhase::DataIn),
                    }
            })
            && (w.reset & RESET == 0 || w.phase == BusPhase::BusFree && w.event.is_none())
            && self.audio.valid(cut)
    }

    #[cfg(test)]
    pub const fn irq_level(&self) -> bool {
        self.irq_level_with(0)
    }

    pub const fn irq_level_with(&self, flags: u8) -> bool {
        (self.wire.flags | flags) & self.wire.mask & IRQ_SOURCES != 0
    }

    pub const fn sample(&self) -> [i16; 2] {
        self.audio.sample()
    }
}

#[derive(Default)]
pub(in crate::pce) struct DebugHistory {
    commands: VecDeque<CommandRecord>,
    pub trace: Option<Box<Trace>>,
}

#[derive(Default)]
pub(in crate::pce) struct Trace {
    pub phases: VecDeque<PhaseRecord>,
    pub sectors: VecDeque<SectorRecord>,
}

fn record<T>(history: &mut VecDeque<T>, row: T) {
    const LIMIT: usize = 64;
    if history.len() == LIMIT {
        history.pop_front();
    }
    history.push_back(row);
}

pub(in crate::pce) struct Drive {
    pub pac: Option<alloc::boxed::Box<crate::pce::ld::Pac>>,
    pub state: DriveState,
    pub staged: MemBlock,
    media: alloc::boxed::Box<[CdMedia]>,
    playback: Playback,
    pub debug: DebugHistory,
}

impl Drive {
    pub fn new(media: alloc::boxed::Box<[CdMedia]>, staged: MemBlock) -> Self {
        Self {
            state: DriveState {
                disc: (!media.is_empty()).then_some(0),
                ..DriveState::default()
            },
            pac: None,
            staged,
            media,
            playback: Playback::default(),
            debug: DebugHistory {
                commands: VecDeque::with_capacity(LOG_LEN),
                trace: None,
            },
        }
    }

    pub fn restore(&mut self, state: &DriveState) {
        self.state = *state;
        self.playback.invalidate();
        self.debug.commands.clear();
        if let Some(trace) = &mut self.debug.trace {
            trace.phases.clear();
            trace.sectors.clear();
        }
    }

    pub fn trace_phase(&mut self, at: u64) {
        let phase = self.phase();
        if let Some(trace) = &mut self.debug.trace
            && trace.phases.back().is_none_or(|last| last.phase != phase)
        {
            record(&mut trace.phases, PhaseRecord { at, phase });
        }
    }

    /// The CD-DA sector the last audio tick started to play.
    pub fn audio_sector_started(&self) -> Option<u32> {
        self.state.audio.sector_started()
    }

    pub const fn transfer(&self) -> TransferView {
        let d = self.state.data;
        TransferView {
            next_lba: d.next_lba,
            remaining: d.remaining,
            deadline: d.deadline,
            fifo_bytes: d.tail - d.head,
        }
    }

    const fn phase(&self) -> BusPhase {
        self.state.wire.phase
    }

    pub fn pac_slot(&self) -> Option<u8> {
        self.state.disc.filter(|_| !self.state.tray_open)
    }

    const fn tray(&self) -> (bool, Option<u8>) {
        (self.state.tray_open, self.state.disc)
    }

    pub fn view(&self, bram_locked: bool) -> CdView {
        let (play_state, lba, frame) = self.state.audio.view(self.state.data.next_lba);
        let (lba, frame) = self
            .pac
            .as_ref()
            .map_or((lba, frame), |pac| pac.audio_position());
        CdView {
            phase: self.phase(),
            registers: core::array::from_fn(|i| {
                self.peek(u8::try_from(i).expect("CD register index"))
            }),
            play_state,
            lba,
            frame,
            subcode_symbol: self.state.audio.symbol_index(),
            tray_open: self.state.tray_open,
            disc: self.state.disc,
            bram_locked,
        }
    }

    pub fn commands(&self) -> impl Iterator<Item = &CommandRecord> {
        self.debug.commands.iter()
    }

    pub fn pending_data(&self) -> &[u8] {
        let d = self.state.data;
        &self.staged.bytes()[usize::from(d.head)..usize::from(d.tail)]
    }

    pub fn frame(&self, lba: u32, frame: &mut Frame) -> bool {
        self.disc().is_some_and(|media| {
            lba.checked_add(playback::BIAS)
                .is_some_and(|absolute| media.read_normalized(absolute, frame).is_ok())
        })
    }

    pub fn disc(&self) -> Option<&CdMedia> {
        self.state
            .disc
            .filter(|_| !self.state.tray_open)
            .map(|slot| &self.media[usize::from(slot)])
    }

    pub fn peek_pac(&self, output: bool, index: usize) -> Option<u8> {
        self.pac
            .as_ref()
            .map(|pac| pac.peek(output, index, self.disc()))
    }

    pub fn read_pac(&mut self, output: bool, index: usize) -> Option<u8> {
        let disc = self.pac_slot().map(|slot| &self.media[usize::from(slot)]);
        self.pac.as_mut().map(|pac| pac.read(output, index, disc))
    }

    pub fn write_pac(&mut self, output: bool, index: usize, byte: u8, at: u64) {
        let disc = self.pac_slot().map(|slot| &self.media[usize::from(slot)]);
        let Some(pac) = &mut self.pac else { return };
        let open = pac.tray_open();
        let took_head = pac.write(output, index, byte, at, disc);
        if pac.tray_open() != open {
            self.change_tray(!open, None);
            return;
        }
        if took_head && self.reading_sector() {
            self.state.data.remaining = 0;
            self.state.data.deadline = None;
            self.state.data.head = 0;
            self.state.data.tail = 0;
            self.state.wire.auto_ack = None;
            self.state.wire.ack = false;
            self.state.wire.accepted = false;
            self.status(0);
        }
    }

    fn reading_sector(&self) -> bool {
        self.state.data.deadline.is_some() || usize::from(self.state.data.tail) == PAYLOAD
    }

    pub fn next_edge(&self) -> Option<u64> {
        let s = &self.state;
        [
            s.wire.auto_ack,
            s.wire.event.map(|event| event.at),
            s.data.deadline,
            Some(s.audio.next_edge()),
            self.pac.as_ref().and_then(|pac| pac.seek_due()),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    #[cfg(test)]
    pub fn service(&mut self, at: u64) -> bool {
        self.service_bus(at);
        self.service_audio(at)
    }

    pub fn service_bus(&mut self, at: u64) {
        if self.state.wire.auto_ack == Some(at) {
            self.state.wire.auto_ack = None;
            self.ack(false, at);
        }
        if let Some(event) = self.state.wire.event.filter(|event| event.at == at) {
            self.state.wire.event = None;
            match event.kind {
                EventKind::Command => self.enter_command(),
                EventKind::Request => self.request_command_byte(),
                EventKind::Good => self.status(0),
                EventKind::Reply => self.enter_data(),
            }
        }
        let reading = self.reading_sector();
        if let Some(pac) = self.pac.as_mut().filter(|pac| pac.seek_due() == Some(at)) {
            let slot = self.state.disc.filter(|_| !self.state.tray_open);
            let disc = slot.map(|slot| &self.media[usize::from(slot)]);
            if pac.arrive(at, disc, reading) && self.state.wire.phase == BusPhase::Busy {
                self.status(0);
            }
        }
        if self.state.data.deadline == Some(at) {
            self.load_sector(at);
        }
        self.trace_phase(at);
    }

    pub fn service_audio(&mut self, at: u64) -> bool {
        if self.state.audio.next_edge() != at {
            return false;
        }
        let media = self
            .state
            .disc
            .filter(|_| !self.state.tray_open)
            .map(|slot| &self.media[usize::from(slot)]);
        let reading = self.reading_sector();
        let result = if let Some(pac) = &mut self.pac {
            let pos = pac.lba();
            let (sample, complete) = pac.pair(at, media, reading);
            self.playback
                .tick_pac(&mut self.state.audio, media, pos, sample, complete)
        } else {
            self.playback
                .tick(&mut self.state.audio, media, self.state.data.next_lba)
        };
        if !self.in_reset() {
            if result.subcode {
                self.state.wire.flags |= SUBCODE;
            }
            if result.complete && self.phase() == BusPhase::Busy {
                self.status(0);
                self.trace_phase(at);
            }
        }
        true
    }

    pub fn change_tray(&mut self, open: bool, disc: Option<u8>) -> bool {
        let before = self.tray();
        if before == (open, disc) {
            return false;
        }
        let s = &mut self.state;
        s.tray_open = open;
        s.disc = disc;
        s.changed = !open && disc.is_some();
        s.wire = Wires {
            mask: s.wire.mask,
            reset: s.wire.reset,
            ..Wires::default()
        };
        s.data = DataTransfer::default();
        s.command_len = 0;
        s.audio.clear_media();
        if let Some(pac) = &mut self.pac {
            pac.tray(open, disc);
        }
        self.playback.invalidate();
        true
    }

    const fn in_reset(&self) -> bool {
        self.state.wire.reset & RESET != 0
    }

    pub fn reset(&mut self, at: u64) {
        let s = &mut self.state;
        *s = DriveState {
            tray_open: s.tray_open,
            disc: s.disc,
            changed: s.changed,
            audio: AudioState::at(at),
            ..DriveState::default()
        };
        self.playback.invalidate();
        self.debug.commands.clear();
        self.trace_phase(at);
    }

    fn drive_reset(&mut self, value: u8) {
        let s = &mut self.state;
        let was_held = s.wire.reset & RESET != 0;
        s.wire.reset = value & 0x0f;
        if !was_held && value & RESET != 0 {
            s.command_len = 0;
            s.data = DataTransfer::default();
            let bsy = s.wire.reset_bsy || s.wire.phase != BusPhase::BusFree;
            s.wire = Wires {
                mask: s.wire.mask & !(DATA | STATUS | SUBCODE),
                flags: s.wire.flags & SUBCODE,
                reset: s.wire.reset,
                reset_bsy: bsy,
                ..Wires::default()
            };
            s.audio.stop();
        }
    }

    pub fn peek(&self, port: u8) -> u8 {
        let w = &self.state.wire;
        match port {
            0 => w.phase.signals() | (u8::from(w.req) << 6) | (u8::from(w.reset_bsy) << 7),
            1 | 8 => {
                if w.phase.signals() & 8 == 0 {
                    w.host
                } else {
                    w.target
                }
            }
            2 => w.mask | (u8::from(w.ack) << 7),
            3 => w.flags | self.state.audio.meter_channel(),
            4 => w.reset,
            5 => self.state.audio.meter().to_le_bytes()[0],
            6 => self.state.audio.meter().to_le_bytes()[1],
            7 => self.state.audio.symbol(),
            15 => self.state.fader,
            _ => 0,
        }
    }

    pub fn read(&mut self, port: u8, at: u64) -> u8 {
        let value = self.peek(port);
        match port {
            7 => self.state.wire.flags &= !SUBCODE,
            8 if self.data_requested() => {
                self.ack(true, at);
                self.state.wire.auto_ack = Some(at + 21 * Grid::MASTER);
                self.trace_phase(at);
            }
            _ => {}
        }
        value
    }

    pub fn write(&mut self, port: u8, value: u8, at: u64) {
        match port {
            0 if !self.in_reset() => self.select(at),
            1 if !self.in_reset() => self.state.wire.host = value,
            2 => {
                self.state.wire.mask = value & 0x7f;
                if !self.in_reset() {
                    self.state.wire.auto_ack = None;
                    self.ack(value & 0x80 != 0, at);
                }
            }
            4 => self.drive_reset(value),
            5 => self.state.audio.latch_meter(at),
            15 => self.state.fader = value,
            _ => {}
        }
        self.trace_phase(at);
    }

    pub fn data_requested(&self) -> bool {
        let w = &self.state.wire;
        w.phase == BusPhase::DataIn && w.req && !w.ack
    }

    fn schedule(&mut self, at: u64, ticks: u64, kind: EventKind) {
        self.state.wire.event = Some(PhaseEvent {
            at: at + ticks * Grid::CD_SERVICE,
            kind,
        });
    }

    fn select(&mut self, at: u64) {
        if self.phase() == BusPhase::DataIn {
            self.clear_transfer();
            self.status(0);
            self.state.wire.reselect = 8;
            self.schedule(at, 300_000, EventKind::Command);
        } else {
            self.schedule(at, 25_000, EventKind::Command);
        }
    }

    fn phase_to(&mut self, phase: BusPhase, req: bool) {
        let w = &mut self.state.wire;
        w.phase = phase;
        w.req = req;
        if w.auto_ack.is_some() {
            w.ack = false;
        }
        w.accepted = false;
        w.reset_bsy = false;
        w.auto_ack = None;
        w.event = None;
        w.reselect = 0;
        w.flags &= !(DATA | STATUS);
        if w.req {
            w.flags |= match phase {
                BusPhase::DataIn => DATA,
                BusPhase::Status | BusPhase::MessageIn => STATUS,
                _ => 0,
            };
        }
    }

    fn clear_transfer(&mut self) {
        self.state.data = DataTransfer {
            next_lba: self.state.data.next_lba,
            ..DataTransfer::default()
        };
    }

    fn enter_command(&mut self) {
        self.clear_transfer();
        self.state.command = [0; 10];
        self.state.command_len = 0;
        self.phase_to(BusPhase::Command, true);
    }

    fn request_command_byte(&mut self) {
        let w = &mut self.state.wire;
        w.req = true;
    }

    fn status(&mut self, value: u8) {
        self.state.wire.target = value;
        self.phase_to(BusPhase::Status, true);
    }

    fn ack(&mut self, asserted: bool, at: u64) {
        let w = &mut self.state.wire;
        if w.ack == asserted {
            return;
        }
        w.ack = asserted;
        if asserted {
            if w.req {
                w.req = false;
                w.accepted = true;
                if w.phase == BusPhase::Command {
                    let len = &mut self.state.command_len;
                    self.state.command[usize::from(*len)] = w.host;
                    *len += 1;
                }
            }
            return;
        }

        if core::mem::take(&mut w.accepted) {
            self.finish_byte(at);
        } else if w.event.is_none() && w.phase == BusPhase::DataIn && !w.req {
            self.present_data(at);
        }
    }

    fn finish_byte(&mut self, at: u64) {
        match self.phase() {
            BusPhase::Command => {
                if self.state.command_len == command_size(self.state.command[0]) {
                    self.dispatch(at);
                } else {
                    self.schedule(at, 1_000, EventKind::Request);
                }
            }
            BusPhase::DataIn => self.present_data(at),
            BusPhase::Status if self.state.wire.reselect > 1 => {
                self.state.wire.reselect -= 1;
                self.state.wire.target = 0;
                self.state.wire.req = true;
            }
            BusPhase::Status => {
                self.state.wire.target = 0;
                self.phase_to(BusPhase::MessageIn, true);
            }
            BusPhase::MessageIn => self.phase_to(BusPhase::BusFree, false),
            BusPhase::BusFree | BusPhase::Busy => {}
        }
    }

    fn enter_data(&mut self) {
        let ready = self.dequeue();
        self.phase_to(BusPhase::DataIn, ready);
    }

    fn dequeue(&mut self) -> bool {
        let d = &mut self.state.data;
        if d.head == d.tail {
            return false;
        }
        self.state.wire.target = self.staged.bytes()[usize::from(d.head)];
        d.head += 1;
        true
    }

    fn present_data(&mut self, at: u64) {
        if self.state.wire.req || self.state.wire.ack {
            return;
        }
        let d = &mut self.state.data;
        if let Some(pac) = &mut self.pac
            && d.head == d.tail
            && usize::from(d.tail) == PAYLOAD
        {
            let slot = self.state.disc.filter(|_| !self.state.tray_open);
            pac.deliver(
                d.next_lba.saturating_sub(1),
                at,
                slot.map(|slot| &self.media[usize::from(slot)]),
            );
            d.head = 0;
            d.tail = 0;
            d.deadline = (d.remaining != 0).then(|| service_edge(at + 1));
        }
        if self.dequeue() {
            self.state.wire.req = true;
        } else if self.state.data.remaining == 0 {
            self.schedule(at, 1_000, EventKind::Good);
        }
    }

    fn stage(&mut self, bytes: &[u8]) {
        assert!(self.staged.write(0, bytes));
        self.state.data.head = 0;
        self.state.data.tail = u16::try_from(bytes.len()).expect("one CD payload");
    }

    fn error(&mut self, key: u8, asc: u8) {
        self.state.sense = [key, asc, 0, 0];
        self.status(1);
    }

    fn media_ready(&mut self) -> bool {
        let s = &mut self.state;
        let sense = if s.tray_open {
            Some((2, 0x0d))
        } else if s.disc.is_none() {
            Some((2, 0x0b))
        } else if core::mem::take(&mut s.changed) {
            Some((6, 0x28))
        } else {
            None
        };
        if let Some((key, asc)) = sense {
            self.error(key, asc);
        }
        sense.is_none()
    }

    fn dispatch(&mut self, at: u64) {
        let cdb = self.state.command;
        if self.debug.commands.len() == LOG_LEN {
            self.debug.commands.pop_front();
        }
        self.debug.commands.push_back(CommandRecord {
            at,
            bytes: cdb,
            len: self.state.command_len,
        });
        self.state.data.head = 0;
        self.state.data.tail = 0;
        if cdb[0] == 3 {
            let [key, asc, ascq, fru] = core::mem::take(&mut self.state.sense);
            let mut reply = [0; 18];
            reply[0] = 0x70;
            reply[2] = key;
            reply[7] = 0x0a;
            reply[12..15].copy_from_slice(&[asc, ascq, fru]);
            self.stage(&reply);
            self.enter_data();
            return;
        }
        if !matches!(cdb[0], 0x00 | 0x08 | 0xd8..=0xda | 0xdd | 0xde) {
            self.status(0);
            return;
        }
        if !self.media_ready() {
            return;
        }
        match cdb[0] {
            0 => self.schedule(at, 150_000, EventKind::Good),
            8 => self.start_read(at, cdb),
            0xd8 => self.start_audio(at, cdb),
            0xd9 => self.end_audio(cdb),
            0xda => {
                self.state.audio.pause();
                if let Some(pac) = &mut self.pac {
                    pac.stop_audio();
                }
                self.status(0);
            }
            0xdd => {
                let media = self.disc().expect("ready media");
                let reply = playback::sub_q(
                    media,
                    &self.state.audio,
                    self.state.data.next_lba,
                    self.pac.as_ref().map(|pac| pac.lba()),
                );
                self.stage(&reply);
                self.schedule(at, 1_000, EventKind::Reply);
            }
            0xde => {
                let media = self.disc().expect("ready media");
                if let Some(reply) = playback::toc(media, cdb[1], cdb[2]) {
                    self.stage(&reply);
                    self.schedule(at, 3_000, EventKind::Reply);
                }
            }
            _ => unreachable!("command was recognized above"),
        }
    }

    fn start_read(&mut self, at: u64, cdb: [u8; 10]) {
        let lba = u32::from_be_bytes([0, cdb[1] & 0x1f, cdb[2], cdb[3]]);
        if lba >= playback::lead_out(self.disc().expect("ready media")) {
            self.status(0);
            return;
        }
        let from = self.state.audio.position(self.state.data.next_lba);
        let deadline = if let Some(pac) = &mut self.pac {
            pac.seek(lba + playback::BIAS, at, None, false);
            pac.seek_due().unwrap_or(at)
        } else {
            at.saturating_add(playback::seek_ticks(from, lba) + Grid::DATA_SECTOR)
        };
        self.state.audio.deactivate();
        self.state.data = DataTransfer {
            deadline: Some(service_edge(deadline)),
            next_lba: lba,
            remaining: if cdb[4] == 0 { 256 } else { u16::from(cdb[4]) },
            ..DataTransfer::default()
        };
        self.enter_data();
    }

    fn load_sector(&mut self, at: u64) {
        // FIFO occupancy excludes the byte already offered on the wires.
        let d = self.state.data;
        if self.pac.is_some()
            && (d.tail != 0 || self.pac.as_ref().is_some_and(|pac| pac.data_paused()))
        {
            self.state.data.deadline = Some(service_edge(at + Grid::DATA_SECTOR));
            return;
        }
        if d.head != d.tail {
            self.state.data.deadline = Some(service_edge(at + playback::millis(290)));
            return;
        }
        let mut frame = Frame::default();
        let readable = self.frame(d.next_lba, &mut frame);
        if let Some(trace) = &mut self.debug.trace {
            record(
                &mut trace.sectors,
                SectorRecord {
                    at,
                    lba: d.next_lba,
                    readable,
                },
            );
        }
        if readable {
            use crate::SectorKind;
            let offset = match (self.pac.is_some(), frame.kind, frame.raw[15]) {
                (true, _, _) => 16,
                (_, SectorKind::Audio, _) => 0,
                (_, SectorKind::Mode1, 2) => 24,
                (_, SectorKind::Mode1, _) => 16,
            };
            self.stage(&frame.raw[offset..offset + PAYLOAD]);
        } else {
            self.stage(&[0; PAYLOAD]);
        }
        self.state.data.next_lba = (d.next_lba + 1) & LBA_MASK;
        self.state.data.remaining -= 1;
        self.state.data.deadline = (d.remaining > 1).then(|| service_edge(at + Grid::DATA_SECTOR));
        self.present_data(at);
    }

    fn start_audio(&mut self, at: u64, cdb: [u8; 10]) {
        let media = self.disc().expect("ready media");
        let lba = playback::command_position(media, cdb);
        if let Some(end) = playback::track_end(media, lba) {
            let from = self.state.audio.position(self.state.data.next_lba);
            if let Some(pac) = &mut self.pac {
                pac.seek(
                    lba + playback::BIAS,
                    at,
                    Some(end + playback::BIAS),
                    cdb[1] != 0,
                );
                self.state.audio.set_pac_mode(cdb[1] != 0);
                self.phase_to(BusPhase::Busy, false);
                return;
            }
            self.state
                .audio
                .start(at, lba, end, cdb[1] != 0, playback::seek_ticks(from, lba));
            self.playback.invalidate();
            self.phase_to(BusPhase::Busy, false);
        } else {
            self.status(0);
        }
    }

    fn end_audio(&mut self, cdb: [u8; 10]) {
        let media = self.disc().expect("ready media");
        let end = playback::command_position(media, cdb).min(playback::lead_out(media) - 1);
        let mode = cdb[1];
        self.state.audio.set_end(end, mode);
        if let Some(pac) = &mut self.pac {
            pac.set_audio_end(end + playback::BIAS, mode);
        }
        if matches!(mode, 1 | 2) {
            self.phase_to(BusPhase::Busy, false);
        } else {
            self.status(0);
        }
    }
}

const fn command_size(opcode: u8) -> u8 {
    match opcode {
        0x00 | 0x03 | 0x08 => 6,
        0xd8..=0xda | 0xdd | 0xde => 10,
        _ => 1,
    }
}

pub(super) const fn service_edge(at: u64) -> u64 {
    let last = u64::MAX / Grid::CD_SERVICE * Grid::CD_SERVICE;
    if at > last {
        last
    } else {
        at.div_ceil(Grid::CD_SERVICE) * Grid::CD_SERVICE
    }
}
