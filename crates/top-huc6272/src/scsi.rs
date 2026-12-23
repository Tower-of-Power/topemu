// SPDX-License-Identifier: MPL-2.0
//! PC-FX CD drive, target ID 2. KING owns the initiator registers and DMA.
//!
//! 1. Selection and asynchronous REQ/ACK use the reference timing policy.
//! 2. Data sectors arrive in whole-sector steps, independent of host ACK.
//! 3. CD-DA and subcode run at the ADR's rational cadence in V810 clocks.
//!
//! Known hardware differences and uncertainties are tracked in U-1732,
//! U-1734 and U-1735. See the KING specification notes 7 and 9–13 for the
//! bus map, command encodings, confidence levels and source references, and
//! ADR-0037 sections 3 and 8 for timing and continuation state.

use top_state::{MemBlock, MemClass, MemId, StateError, file::Schema, pod_struct};

use crate::bus::{ScsiBus, ScsiInitiator, ScsiPhase, ScsiTarget};

mod audio;
mod commands;
mod modes;
#[cfg(test)]
mod tests;
mod toc;

/// Scalar drive continuation, independent of KING's register chunk.
pub const SCHEMA: Schema<DriveState> = Schema {
    tag: *b"CD00",
    version: 1,
    previous: None,
};
/// FIFO and staged CD-DA main channel and subcode.
pub const BUFFER_ID: MemId = MemId {
    path: *b"CD00",
    key: 1,
};
/// V810 clocks per data sector.
pub const SECTOR_CLOCKS: u32 = 143_181;

const FIFO: usize = 65_536;
const RAW: usize = 2352;
const PW: usize = 96;
const BUFFER: usize = FIFO + RAW + PW;
const SAMPLE_PERIOD: u32 = 60_000_000;
const STOPPED: u8 = 0;
const PLAYING: u8 = 1;
const PAUSED: u8 = 2;
const SCANNING: u8 = 3;

const GOOD: u8 = 0;
const CHECK: u8 = 2;
const MET: u8 = 4;
type Sense = [u8; 3];
const INVALID: Sense = [5, 0x22, 0];
const ADDRESS: Sense = [5, 0x21, 0];
const END: Sense = [5, 0x25, 0];
const HEADER: Sense = [3, 0x16, 0];
const INACTIVE: Sense = [5, 0x2c, 0];
const BAD_SECTOR: Sense = [3, 0x11, 5];

/// One track's INDEX 01 and TOC flags, in target LBA coordinates.
#[derive(Clone, Copy, Debug)]
pub struct Track {
    pub lba: u32,
    pub adr: u8,
    pub control: u8,
}

impl Track {
    const fn data(self) -> bool {
        self.control & 4 != 0
    }

    const fn adr_control(self) -> u8 {
        (self.adr << 4) | self.control
    }
}

/// Normalized immutable CD media. The board adapts its shared disc to this
/// boundary by translating LBA zero to absolute frame 150.
pub trait CdDisc {
    type Fault;

    fn last_track(&self) -> u8;
    fn track(&self, number: u8) -> Option<Track>;
    fn lead_out(&self) -> u32;

    /// Read main channel and packed P–W symbols. Return whether the frame
    /// contains data. Host faults are returned without consuming a clock.
    ///
    /// # Errors
    /// Propagates an error from the underlying normalized media provider.
    fn read(
        &self,
        lba: u32,
        raw: &mut [u8; RAW],
        subcode: &mut [u8; PW],
    ) -> Result<bool, Self::Fault>;
}

/// The drive operation that fetched a normalized sector.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SectorRead {
    Data(u32),
    Header(u32),
    Audio(u32),
}

/// Outputs at this V810 clock. PCM is held by the consumer between events.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DriveOutput {
    pub pcm: Option<[i16; 2]>,
    pub subcode: Option<u8>,
}

/// Scalar continuation for the drive and both sides of an in-flight handshake.
#[derive(Clone, Copy)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent bus, media and audio latches"
)]
pub struct DriveState {
    phase: u8,
    req: bool,
    host_ack: bool,
    db: u8,
    rst: bool,
    awaiting_ack_low: bool,
    selected: bool,
    cdb: [u8; 12],
    cdb_pos: u8,
    status: u8,
    sense: [u8; 3],
    tray_open: bool,
    changed: bool,
    fifo_read: u16,
    fifo_len: u32,
    read_lba: u32,
    read_left: u32,
    read_timer: u32,
    header_pending: bool,
    mode: modes::Mode,
    q_last: [u8; 12],
    q_by_adr: [[u8; 12]; 16],
    audio_state: u8,
    audio_mode: u8,
    audio_reverse: bool,
    audio_start: u32,
    audio_next: u32,
    audio_end: u32,
    scan_end: u32,
    sample_index: u16,
    sample_acc: u32,
    audio_data: bool,
    filter_in: [i16; 2],
    filter_out: [i32; 2],
    mute_pending: bool,
}

pod_struct!(DriveState {
    1 => phase: u8 => 0..9,
    2 => req: bool,
    3 => db: u8,
    4 => rst: bool,
    5 => awaiting_ack_low: bool,
    6 => selected: bool,
    7 => cdb: [u8; 12],
    8 => cdb_pos: u8 => 0..13,
    9 => status: u8,
    10 => sense: [u8; 3],
    11 => tray_open: bool,
    12 => changed: bool,
    13 => fifo_read: u16,
    14 => fifo_len: u32 => 0..65537,
    15 => read_lba: u32,
    16 => read_left: u32,
    17 => read_timer: u32 => 0..143_182,
    18 => header_pending: bool,
    19 => mode: modes::Mode,
    20 => q_last: [u8; 12],
    21 => q_by_adr: [[u8; 12]; 16],
    22 => audio_state: u8 => 0..4,
    23 => audio_mode: u8 => 0..8,
    24 => audio_reverse: bool,
    25 => audio_start: u32,
    26 => audio_next: u32,
    27 => audio_end: u32,
    28 => scan_end: u32,
    29 => sample_index: u16 => 0..589,
    30 => sample_acc: u32 => 0..60_000_000,
    31 => audio_data: bool,
    32 => filter_in: [i16; 2],
    33 => filter_out: [i32; 2],
    34 => host_ack: bool,
    35 => mute_pending: bool,
});

impl DriveState {
    /// Full chip power-on: bus free with no handshake, tray closed, no command,
    /// sense or sector queued, audio stopped with cleared filters, empty Q
    /// caches and the default mode pages (KING specification notes 7 and 9–13).
    fn idle() -> Self {
        Self {
            phase: ScsiPhase::BusFree as u8,
            req: false,
            host_ack: false,
            db: 0,
            rst: false,
            awaiting_ack_low: false,
            selected: false,
            cdb: [0; 12],
            cdb_pos: 0,
            status: 0,
            sense: [0; 3],
            tray_open: false,
            changed: false,
            fifo_read: 0,
            fifo_len: 0,
            read_lba: 0,
            read_left: 0,
            read_timer: 0,
            header_pending: false,
            mode: modes::Mode::default(),
            q_last: [0; 12],
            q_by_adr: [[0; 12]; 16],
            audio_state: 0,
            audio_mode: 0,
            audio_reverse: false,
            audio_start: 0,
            audio_next: 0,
            audio_end: 0,
            scan_end: 0,
            sample_index: 0,
            sample_acc: 0,
            audio_data: false,
            filter_in: [0; 2],
            filter_out: [0; 2],
            mute_pending: false,
        }
    }

    /// # Errors
    /// Rejects inconsistent phase, FIFO and mode state.
    pub fn validate(self) -> Result<(), StateError> {
        if matches!(self.phase, 4 | 5)
            || !self.mode.valid_window()
            || (self.phase == ScsiPhase::DataIn as u8 && self.req && self.fifo_len == 0)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }

    /// Whether the physical tray is open.
    #[must_use]
    pub const fn tray_open(self) -> bool {
        self.tray_open
    }
}

/// Passive target status for a debugger read at the current cut.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DriveView {
    pub phase: ScsiPhase,
    pub status: u8,
    pub sense: [u8; 3],
    pub tray_open: bool,
    pub cdb: [u8; 12],
    pub cdb_len: u8,
    pub next_read_lba: u32,
    pub sectors_remaining: u32,
    pub read_timer: u32,
    pub fifo_bytes: u32,
    pub playback: Playback,
    pub next_audio_lba: u32,
    pub sample_index: u16,
}

/// The target's CD-DA transport mode.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Playback {
    Stopped,
    Playing,
    Paused,
    Scanning,
}

/// CD transport and target state. The board supplies the mounted disc at the
/// bus/clock boundary and validates its identity before restoring a snapshot.
pub struct CdDrive {
    state: DriveState,
    buffer: MemBlock,
}

impl Default for CdDrive {
    fn default() -> Self {
        Self::power_on()
    }
}

impl CdDrive {
    #[must_use]
    pub fn power_on() -> Self {
        Self {
            state: DriveState::idle(),
            buffer: MemBlock::new(BUFFER_ID, MemClass::Volatile, BUFFER),
        }
    }

    #[must_use]
    pub const fn state(&self) -> DriveState {
        self.state
    }

    /// Observe the target without consuming FIFO bytes or acknowledging REQ.
    #[must_use]
    pub const fn debug_view(&self) -> DriveView {
        let s = &self.state;
        DriveView {
            phase: self.phase(),
            status: s.status,
            sense: s.sense,
            tray_open: s.tray_open,
            cdb: s.cdb,
            cdb_len: s.cdb_pos,
            next_read_lba: s.read_lba,
            sectors_remaining: s.read_left,
            read_timer: s.read_timer,
            fifo_bytes: s.fifo_len,
            playback: match s.audio_state {
                PLAYING => Playback::Playing,
                PAUSED => Playback::Paused,
                SCANNING => Playback::Scanning,
                _ => Playback::Stopped,
            },
            next_audio_lba: s.audio_next,
            sample_index: s.sample_index,
        }
    }

    #[must_use]
    pub fn buffer(&self) -> &[u8] {
        self.buffer.bytes()
    }

    /// The tracked FIFO and audio staging block.
    #[must_use]
    pub const fn buffer_block(&self) -> &MemBlock {
        &self.buffer
    }

    /// Tracked staging memory for the board's state visitor.
    pub const fn buffer_block_mut(&mut self) -> &mut MemBlock {
        &mut self.buffer
    }

    /// # Errors
    /// Rejects an incorrect memory block size or invalid phase.
    pub fn restore(&mut self, state: DriveState, buffer: &[u8]) -> Result<(), StateError> {
        state.validate()?;
        if buffer.len() != BUFFER {
            return Err(StateError::InvalidScalar);
        }
        let _ = self.buffer.write(0, buffer);
        self.state = state;
        Ok(())
    }

    /// Installs scalars already validated by the board's state visitor.
    ///
    /// # Errors
    /// Rejects invalid drive continuation scalars.
    pub fn load_state(&mut self, state: DriveState) -> Result<(), StateError> {
        state.validate()?;
        self.state = state;
        Ok(())
    }

    /// Guest reset keeps the physical tray position and media-change latch.
    pub fn reset(&mut self) {
        self.state = DriveState {
            tray_open: self.state.tray_open,
            changed: self.state.changed,
            ..DriveState::idle()
        };
        let _ = self.buffer.fill(0, BUFFER, 0);
    }

    /// Notify the drive that the board changed the disc or tray position.
    /// Call once per transition. Mounting a disc with the tray closed latches
    /// unit attention until the next command that needs a ready medium.
    pub fn media_changed(&mut self, tray_open: bool) {
        self.abort();
        self.stop_audio();
        self.state.tray_open = tray_open;
        self.state.changed = true;
        self.state.q_last = [0; 12];
        self.state.q_by_adr = [[0; 12]; 16];
    }

    /// Borrow the target bus and the currently mounted disc for a KING access.
    pub fn bus<'a, D: CdDisc>(&'a mut self, disc: Option<&'a D>) -> impl ScsiBus + 'a {
        Port { drive: self, disc }
    }

    /// Advance the drive by one V810 clock before KING's DMA effect.
    ///
    /// # Errors
    /// A normalized media provider failure leaves this clock unconsumed.
    pub fn clock<D: CdDisc>(&mut self, disc: Option<&D>) -> Result<DriveOutput, D::Fault> {
        self.clock_with_sectors(disc, None::<&mut fn(SectorRead)>)
    }

    /// Advance the drive and optionally report media reads at this clock.
    /// The caller publishes reads only after the clock succeeds.
    ///
    /// # Errors
    /// Returns any normalized media provider failure.
    pub fn clock_with_sectors<D: CdDisc>(
        &mut self,
        disc: Option<&D>,
        mut observe: Option<&mut impl FnMut(SectorRead)>,
    ) -> Result<DriveOutput, D::Fault> {
        // An invalid READ HEADER may coincide with an audio frame fetch.
        // Preserve the pending header if that fetch hits a host fault.
        let prior = if self.state.header_pending {
            Some(self.state)
        } else {
            None
        };
        self.clock_read(disc, &mut observe)?;
        let output = self.clock_audio(disc, &mut observe).inspect_err(|_| {
            if let Some(prior) = prior {
                self.state = prior;
            }
        })?;
        // Resume an idle bus phase, but leave an outstanding handshake alone.
        self.offer();
        Ok(output)
    }

    /// Clocks that would only count down the sector and sample timers.
    ///
    /// No bus offer can be due here. [`CdDrive::clock`] ends with one, and
    /// every initiator change, including KING dropping its own ACK, settles the
    /// bus on the same clock through [`ScsiBus::drive`], which ends with one too.
    #[must_use]
    pub fn quiet_clocks(&self) -> u32 {
        let s = &self.state;
        let read = if self.phase() == ScsiPhase::MessageOut {
            u32::MAX
        } else if s.header_pending {
            0
        } else if s.read_left == 0 {
            u32::MAX
        } else if s.read_timer > 1 {
            s.read_timer - 1
        } else if s.fifo_len as usize > FIFO - RAW {
            u32::MAX
        } else {
            0
        };
        let audio = match self.sample_step() {
            Some(step) => (SAMPLE_PERIOD - 1 - s.sample_acc) / step.max(1),
            None if s.mute_pending => 0,
            None => u32::MAX,
        };
        read.min(audio)
    }

    /// Pass `clocks` clocks, at most [`CdDrive::quiet_clocks`].
    pub fn coast(&mut self, clocks: u32) {
        let reading = self.phase() != ScsiPhase::MessageOut && self.state.read_left != 0;
        if reading && self.state.read_timer > 1 {
            self.state.read_timer -= clocks;
        }
        if let Some(step) = self.sample_step() {
            self.state.sample_acc += clocks * step;
        }
    }

    const fn phase(&self) -> ScsiPhase {
        match self.state.phase {
            0 => ScsiPhase::DataOut,
            1 => ScsiPhase::DataIn,
            2 => ScsiPhase::Command,
            3 => ScsiPhase::Status,
            6 => ScsiPhase::MessageOut,
            7 => ScsiPhase::MessageIn,
            _ => ScsiPhase::BusFree,
        }
    }

    const fn set_phase(&mut self, phase: ScsiPhase) {
        self.state.phase = phase as u8;
        self.state.req = false;
    }

    fn abort(&mut self) {
        self.set_phase(ScsiPhase::BusFree);
        self.state.awaiting_ack_low = false;
        self.state.selected = false;
        self.state.cdb_pos = 0;
        self.state.fifo_len = 0;
        self.state.read_left = 0;
        self.state.header_pending = false;
        self.state.read_timer = 0;
    }

    const fn finish(&mut self, status: u8) {
        self.state.status = status;
        self.set_phase(ScsiPhase::Status);
    }

    const fn fail(&mut self, sense: Sense) {
        self.state.sense = sense;
        self.finish(CHECK);
    }

    fn push(&mut self, bytes: &[u8]) {
        let start = (usize::from(self.state.fifo_read) + self.state.fifo_len as usize) & (FIFO - 1);
        let first = bytes.len().min(FIFO - start);
        let _ = self.buffer.write(start, &bytes[..first]);
        let _ = self.buffer.write(0, &bytes[first..]);
        self.state.fifo_len += u32::try_from(bytes.len()).unwrap_or_default();
    }

    fn reply(&mut self, bytes: &[u8], limit: usize) {
        self.state.status = GOOD;
        self.push(&bytes[..bytes.len().min(limit)]);
        self.set_phase(ScsiPhase::DataIn);
    }

    fn offer(&mut self) {
        if self.state.req
            || self.state.awaiting_ack_low
            || self.state.selected
            || self.state.rst
            || self.state.host_ack
        {
            return;
        }
        if self.phase() == ScsiPhase::DataIn && self.state.fifo_len == 0 {
            if self.state.read_left != 0 {
                return;
            }
            self.set_phase(ScsiPhase::Status);
        }
        self.state.db = match self.phase() {
            ScsiPhase::BusFree => return,
            ScsiPhase::Command if self.state.read_left != 0 || self.state.header_pending => return,
            ScsiPhase::DataIn => self.buffer.bytes()[usize::from(self.state.fifo_read)],
            ScsiPhase::Status => self.state.status,
            _ => 0,
        };
        self.state.req = true;
    }

    fn accept(&mut self, byte: u8) {
        match self.phase() {
            ScsiPhase::Command => {
                if let Some(slot) = self.state.cdb.get_mut(usize::from(self.state.cdb_pos)) {
                    *slot = byte;
                    self.state.cdb_pos += 1;
                }
            }
            ScsiPhase::DataOut => self.push(&[byte]),
            ScsiPhase::DataIn => {
                self.state.fifo_read = self.state.fifo_read.wrapping_add(1);
                self.state.fifo_len -= 1;
            }
            ScsiPhase::Status
            | ScsiPhase::MessageIn
            | ScsiPhase::MessageOut
            | ScsiPhase::BusFree => {}
        }
    }

    fn release<D: CdDisc>(&mut self, disc: Option<&D>) {
        match self.phase() {
            ScsiPhase::Command if self.state.cdb_pos == cdb_len(self.state.cdb[0]) => {
                self.command(disc);
            }
            ScsiPhase::DataOut if self.state.fifo_len == u32::from(self.state.cdb[4]) => {
                let mut list = [0; 255];
                for (i, dst) in list
                    .iter_mut()
                    .take(self.state.fifo_len as usize)
                    .enumerate()
                {
                    *dst =
                        self.buffer.bytes()[(usize::from(self.state.fifo_read) + i) & (FIFO - 1)];
                }
                self.state.fifo_len = 0;
                match self.state.mode.select(
                    &list[..usize::from(self.state.cdb[4])],
                    self.state.cdb[1] & 16 != 0,
                ) {
                    Ok(()) => self.finish(GOOD),
                    Err(sense) => self.fail(sense),
                }
            }
            ScsiPhase::Status => self.set_phase(ScsiPhase::MessageIn),
            ScsiPhase::MessageIn | ScsiPhase::MessageOut => self.abort(),
            _ => {}
        }
    }

    fn apply<D: CdDisc>(&mut self, host: ScsiInitiator, disc: Option<&D>) {
        self.state.host_ack = host.ack;
        if host.rst {
            if !self.state.rst {
                self.abort();
                self.stop_audio();
                self.state.mode = modes::Mode::default();
                self.state.rst = true;
            }
            return;
        }
        self.state.rst = false;
        if self.phase() == ScsiPhase::BusFree {
            if host.sel && !host.ack {
                self.state.selected = true;
                self.set_phase(ScsiPhase::Command);
            }
            return;
        }
        if self.state.selected {
            if host.sel {
                return;
            }
            self.state.selected = false;
        }
        if host.ack {
            if self.state.req {
                self.state.req = false;
                self.state.awaiting_ack_low = true;
                self.accept(host.data.unwrap_or_default());
            }
            return;
        }
        if self.state.awaiting_ack_low {
            self.state.awaiting_ack_low = false;
            self.release(disc);
        }
        if host.atn && !self.state.req && self.phase() != ScsiPhase::BusFree {
            self.set_phase(ScsiPhase::MessageOut);
        }
        self.offer();
    }
}

const fn cdb_len(op: u8) -> u8 {
    match op >> 4 {
        0 | 1 => 6,
        10 | 11 => 12,
        _ => 10,
    }
}

struct Port<'a, D> {
    drive: &'a mut CdDrive,
    disc: Option<&'a D>,
}

impl<D: CdDisc> ScsiBus for Port<'_, D> {
    fn target(&self) -> ScsiTarget {
        let phase = self.drive.phase();
        ScsiTarget {
            phase,
            req: self.drive.state.req,
            data: (phase.code() & 1 != 0).then_some(self.drive.state.db),
        }
    }

    fn drive(&mut self, initiator: ScsiInitiator) {
        self.drive.apply(initiator, self.disc);
    }
}
