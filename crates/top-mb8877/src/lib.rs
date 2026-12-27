// SPDX-License-Identifier: MPL-2.0
//! Fujitsu MB8877A floppy disk controller.
//!
//! ## Used in
//!
//! - Fujitsu FM Towns Marty (not wired into a machine yet).
//!
//! ## Overview
//!
//! The MB8877A uses a true-logic host bus and controls drive motion, head load
//! and data requests. The board supplies the controller clock, selects the drive
//! and side, and owns disk rotation and storage. It applies the index level via
//! [`Mb8877::set_inputs`] and exchanges decoded media cells via
//! [`Mb8877::track_cell`].
//!
//! ## Register map
//!
//! ```text
//! A1:A0  Read               Write
//! 00     Status             Command
//! 01     Track              Track
//! 10     Sector             Sector
//! 11     Data               Data (seek target or transfer byte)
//!
//! Status   7         6           5           4          3    2          1     0
//! I        Not ready Protected   Head loaded Seek error CRC  Track zero Index Busy
//! II / III Not ready Protect(W)  Type/fault  RNF        CRC  Lost data  DRQ   Busy
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. Register selects use two address bits. While busy, only Force Interrupt
//!    can replace the command. Track and sector writes while busy are ignored
//!    (inferred from the write restrictions). Data access clears DRQ.
//!    Status acknowledges INTRQ subject to rule 6. \[1] pp. 2, 4–5, 12–13.
//! 2. Type I runs independently of READY. The single-step commands use the
//!    update flag. Inferred from the compatible FD1793-02: Step reuses the
//!    previous direction, Step In/Out selects a direction, and Seek compares
//!    Track with the current Data byte before each step. Restore initializes
//!    Track to `FFh` and Data to zero, then steps outward and counts Track down.
//!    A sensed Track 0 stops outward movement and zeros Track. If Restore
//!    reaches 255 pulses without sensing Track 0, it finishes with Seek Error
//!    only when V is set. \[1] pp. 1–3, 5–7. \[3] pp. 31–33.
//! 3. Normal step periods are 6,000, 12,000, 20,000 and 30,000 clocks.
//!    Table 1 gives the same values for either density, with 1 MHz doubling
//!    elapsed time. The first deadline includes 24 clocks of direction setup
//!    (inferred use of the minimum). The model represents STEP edges as events.
//!    Restore adds `RESTORE_OVERHEAD_CLOCKS` to the initial deadline,
//!    single-source (FMT). \[1] pp. 6, 16. \[2] §9.2.
//! 4. The h flag controls HLD at command start. Inferred from the FD1793-02:
//!    Verify loads the head after motion if needed and waits 30,000 clocks
//!    before sampling HLT. It decodes ID fields from the track stream and
//!    succeeds on a CRC-valid track match. A bad CRC on a matching track
//!    is reported if verification fails.
//!    Five new asserted INDEX edges without a match terminate with Seek Error.
//!    Verify settle, matching, timeout and CRC handling are inferred.
//!    \[1] pp. 2–3, 5–7. \[3] pp. 31–33.
//! 5. Type I status exposes live drive inputs and HLD AND HLT. Transfer status
//!    reports the command result and mirrors DRQ instead of INDEX. A Type II
//!    or III command samples READY on acceptance and completes with INTRQ
//!    and Not Ready if it is low. Inferred from the entry-only checks in
//!    \[3] pp. 29, 33, 36, 38. A drive that stops supplying bytes and index
//!    can leave an accepted command busy until Force Interrupt (inferred).
//!    Accepted transfers load the head and wait for HLT. The E flag adds
//!    30,000 clocks before HLT sampling (15 ms at 2 MHz, 30 ms at 1 MHz).
//!    At 2 MHz a cell is 16 µs for MFM or 32 µs for FM, so the byte deadlines
//!    are 32 or 64 clocks. \[1] pp. 2–3, 6–7, 12–13. HLD/HLT sequencing is
//!    inferred from \[3] pp. 31, 33, 36, 38.
//! 6. Force Interrupt aborts immediately and arms any combination of not-ready
//!    to ready, ready to not-ready, index assertion, and immediate interrupt.
//!    Zero flags cancel without interrupt. Edge sources rearm after a status read.
//!    An accepted non-Force command disarms the edge sources. Immediate INTRQ
//!    remains asserted until D0 in this model. A force interrupt while idle
//!    selects Type I status. While busy it preserves the interrupted status
//!    layout and DRQ status. Holding the corresponding DRQ pin on abort for
//!    both reads and writes is inferred from \[3] p. 39. Accessing Data clears
//!    DRQ. The mask lifetime, immediate latch and status layout are inferred
//!    from the status-read exception and comparable part. \[1] pp. 2, 5–7.
//!    \[3] pp. 30, 37, 39, 50.
//!
//! 7. Sector search compares Track and Sector, plus the low side bit if C
//!    enables comparison. The length field maps codes 0–3 to 128, 256, 512
//!    and 1,024 bytes. A read latches the normal or deleted mark and stops
//!    on a data CRC error. A matching bad ID sets CRC Error while the search
//!    continues. Five index assertions exhaust the search for the next ID.
//!    A pending ID or data-mark search can finish first. RNF is reported if
//!    the search for another ID then begins. The data mark must appear
//!    within 30 FM or 43 MFM byte
//!    cells after the ID CRC. Multiple mode increments Sector and starts a
//!    fresh search after each successful sector. \[1] pp. 6–9 (size/flags).
//!    Search, multiple and timeout details are inferred from \[3] pp. 33–35.
//! 8. Write Sector checks write protect after HLT and again on entry to each
//!    subsequent sector in multiple mode. After a matching ID, it
//!    requests the first byte after two gap cells and aborts if DRQ is still
//!    outstanding after ten. At 11 FM or 22 MFM cells it opens the write gate
//!    and writes sync, the selected normal or deleted mark, data, CRC and a final
//!    FF byte. A later write underrun emits zero, records Lost Data and
//!    continues. A read overrun replaces unread data and records Lost Data.
//!    Write fault ends an active write, lowers DRQ and sets status bit 5.
//!    The reference part asserts INTRQ 8–12 µs after the last CRC byte at
//!    2 MHz (\[3] p. 35). This whole-cell model completes at the end of the
//!    trailing FF cell, later than the reference timing.
//!    \[1] pp. 3, 6–9. Write sequence and underruns are inferred from \[3]
//!    pp. 29, 34–35, 40.
//! 9. Read Address delivers all six ID bytes, checks their CRC and copies the
//!    track byte into Sector. It reports RNF at the sixth index without an ID.
//!    Read Track and Write Track start at the next index and stop at the
//!    following one. A due cell is exchanged before the closing index takes
//!    effect, representing exactly one revolution at byte granularity
//!    (inferred from \[3] pp. 36–38). Read Track passes bytes without checking CRC.
//!    Write Track requests its first byte before index and aborts if it is
//!    missing at the three-byte deadline. Inferred from \[3] pp. 35–39.
//!    The Read Address register update also appears in \[1] p. 5.
//! 10. ID and data CRC use polynomial `1021h`, a seed of `FFFFh`, and the high
//!     byte first. MFM includes the three A1 sync bytes in the seed for the
//!     following mark. FM feeds the marked byte directly. Write Track maps
//!     F5/F6 to missing-clock A1/C2 in MFM. In FM it emits marked FC, FE
//!     and F8–FB. F7 emits two computed CRC bytes in either density.
//!     \[1] pp. 5, 8–10 (format and polynomial). Seeds and token details
//!     are inferred from \[3] pp. 36–37.
//!
//! ## Known unknowns
//!
//! - Fujitsu's supplied scan omits command flowcharts. The 255-step limit,
//!   five-index verify limit, track-zero boundary handling, failed-restore
//!   register behavior, verify delay and CRC handling need silicon confirmation.
//! - Exact first-step, direction reversal and completion latencies are unknown.
//!   The model applies direction setup at command start and after a retargeted
//!   Seek reverses direction, with a full rate interval after every pulse.
//! - The scan leaves writes during BUSY, Force Interrupt acknowledgement and
//!   status selection under-specified. The immediate interrupt's precise D0
//!   acknowledgement timing is unknown. The FD179X-02 command description
//!   suggests a subsequent access may be required, while its usage notes
//!   describe D0 as the reset. This model clears INTRQ on D0 itself.
//! - Power-on values are inferred idle defaults. Master-reset sequencing,
//!   TEST timing, automatic idle head unload and STEP pulse width are unmodeled.
//!
//! - DDEN is sampled at command acceptance. The sheet requires stable density
//!   while busy.
//! - Exact byte/index alignment, write splice and sub-cell interrupt timing
//!   are represented at decoded-byte granularity. Other than a closing raw
//!   index, index is processed before a coincident cell. The first raw cell
//!   is due one byte after starting index. A sector data mark's
//!   window ends at the cell containing the mark byte itself. F7 keeps its
//!   computed CRC across both output cells and requests the next host byte
//!   after the low byte.
//! - Lost raw read cells set Lost Data without producing DRQ. Missing cells
//!   abandon a partial ID or contribute a zero to sector data/CRC. Length
//!   codes above 3 are skipped (inferred from the four codes in \[1] p. 9). The last exposed read byte can remain
//!   pending across INTRQ until Data is accessed. Sector reads recognize FB
//!   and F8 for normal and deleted data, respectively.
//! - For FM Write Track, the table and prose on \[3] p. 37 and the flow chart
//!   on p. 36 disagree. The prose gives the entire F8–FE range as CRC presets.
//!   The flow chart groups FD with the marked CRC presets and gives FC a
//!   C7 clock byte. The model follows the table: FD is ordinary, FC uses
//!   the index mark clock D7 without presetting CRC, and F8–FB and FE use
//!   C7 and preset CRC. The byte interface represents both marks by the
//!   missing-clock flag.
//! - Sector increments wrap as an eight-bit register and a subsequent search
//!   can reach RNF.
//! - The model checks decoded marks and has no flux, separator, precompensation
//!   or analogue synchronization. The board supplies physical index and cells.
//!
//! ## References
//!
//! - \[1] Fujitsu Microelectronics, *MB8876A/MB8877A Floppy Disk
//!   Formatter/Controller*, 18-page edition, FMI 7-82.
//! - \[2] Project research, docs/research/marty/README.md, §9.2.
//! - \[3] Western Digital, *FD179X-02 Floppy Disk Formatter/Controller Family*,
//!   data sheet, <https://archive.org/details/Western_Digital_FD179X-02_Floppy_Disk_Controller_19xx_Western_Digital_Partial>.
//!   Official for the FD179X-02. Behavior taken from it alone is inferred for
//!   the MB8877A, which Fujitsu describes as upward compatible with the FD1793-02.

#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use top_state::{pod_enum, pod_struct};

mod media;

pub use media::TrackByte;
use media::{Media, TrackPhase};

#[cfg(test)]
mod tests;

const HEAD_LOAD: u8 = 0x08;
const VERIFY: u8 = 0x04;
const UPDATE: u8 = 0x10;
const RATE_MASK: u8 = 0x03;
const FORCE_MASK: u8 = 0x0f;
const FORCE_READY: u8 = 0x01;
const FORCE_NOT_READY: u8 = 0x02;
const FORCE_INDEX: u8 = 0x04;
const FORCE_IMMEDIATE: u8 = 0x08;

const NOT_READY: u8 = 0x80;
const PROTECTED: u8 = 0x40;
const HEAD_LOADED: u8 = 0x20;
const SEEK_ERROR_OR_RNF: u8 = 0x10;
const CRC_ERROR: u8 = 0x08;
const TRACK_ZERO: u8 = 0x04;
const INDEX_OR_DRQ: u8 = 0x02;
const BUSY: u8 = 0x01;

const STEP_PERIODS: [u32; 4] = [6_000, 12_000, 20_000, 30_000];
const DIRECTION_SETUP_CLOCKS: u32 = 24;
const VERIFY_SETTLE_CLOCKS: u32 = 30_000;
const RESTORE_LIMIT: u8 = 255;
const VERIFY_INDEX_LIMIT: u8 = 5;

/// Additional initial Restore latency, in controller clocks (rule 3).
pub const RESTORE_OVERHEAD_CLOCKS: u32 = 1_000;

/// Host register selection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Register {
    /// Status on read, Command on write.
    StatusCommand,
    /// Track number.
    Track,
    /// Sector number.
    Sector,
    /// Seek target or transfer byte.
    Data,
}

impl Register {
    /// Decode the two register select pins.
    #[must_use]
    pub const fn from_select(select: u8) -> Self {
        match (select & 2 != 0, select & 1 != 0) {
            (false, false) => Self::StatusCommand,
            (false, true) => Self::Track,
            (true, false) => Self::Sector,
            (true, true) => Self::Data,
        }
    }
}

/// Decoded command family. The raw register retains all flag bits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command {
    /// Move outward until Track 0.
    Restore,
    /// Move to the track in the Data register.
    Seek,
    /// Step in the previous direction.
    Step,
    /// Step toward a higher cylinder.
    StepIn,
    /// Step toward a lower cylinder.
    StepOut,
    /// Read sector data.
    ReadSector,
    /// Write sector data.
    WriteSector,
    /// Read the next ID field.
    ReadAddress,
    /// Read one track.
    ReadTrack,
    /// Write one track.
    WriteTrack,
    /// Abort and select interrupt conditions.
    ForceInterrupt,
}

impl Command {
    /// Decode the opcode independently of its flags.
    #[must_use]
    pub const fn decode(value: u8) -> Self {
        match value {
            0x00..=0x0f => Self::Restore,
            0x10..=0x1f => Self::Seek,
            0x20..=0x3f => Self::Step,
            0x40..=0x5f => Self::StepIn,
            0x60..=0x7f => Self::StepOut,
            0x80..=0x9f => Self::ReadSector,
            0xa0..=0xbf => Self::WriteSector,
            0xc0..=0xcf => Self::ReadAddress,
            0xd0..=0xdf => Self::ForceInterrupt,
            0xe0..=0xef => Self::ReadTrack,
            0xf0..=0xff => Self::WriteTrack,
        }
    }
}

/// Drive signals normalized to their asserted state, including active-low pins.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent drive input pins"
)]
pub struct DriveInputs {
    /// The drive is ready.
    pub ready: bool,
    /// The index pulse is asserted.
    pub index: bool,
    /// The head is positioned at Track 0.
    pub track_zero: bool,
    /// The medium is write-protected.
    pub write_protect: bool,
    /// The drive confirms head engagement (HLT).
    pub head_engaged: bool,
    /// Double density (DDEN asserted) selects MFM. Deasserted selects FM.
    pub double_density: bool,
    /// The drive asserts write fault while the controller is writing.
    pub write_fault: bool,
}

impl DriveInputs {
    /// No input is asserted.
    pub const NONE: Self = Self {
        ready: false,
        index: false,
        track_zero: false,
        write_protect: false,
        head_engaged: false,
        double_density: false,
        write_fault: false,
    };
}

pod_struct!(DriveInputs {
    1 => ready: bool,
    2 => index: bool,
    3 => track_zero: bool,
    4 => write_protect: bool,
    5 => head_engaged: bool,
    6 => double_density: bool,
    7 => write_fault: bool,
});

/// Direction driven on DIRC and carried by STEP events.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Direction {
    /// Toward higher tracks (DIRC high).
    In = 1,
    /// Toward Track 0 (DIRC low).
    Out = 2,
}

pod_enum!(Direction: u8 { In = 1, Out = 2 });

/// Equally spaced STEP edges produced during a single clock call.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Steps {
    /// Direction of every edge in the batch.
    pub direction: Direction,
    /// Number of edges.
    pub count: u8,
    /// Clocks from the start of the call to the first edge.
    pub first_clock: u32,
    /// Clocks between consecutive edges.
    pub period: u32,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Phase {
    #[default]
    Idle = 1,
    Move,
    FinishStep,
    Settle,
    WaitHead,
    Verify,
    Transfer,
}

pod_enum!(Phase: u8 {
    Idle = 1, Move = 2, FinishStep = 3, Settle = 4, WaitHead = 5, Verify = 6, Transfer = 7
});

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum StatusLayout {
    Motion = 1,
    Transfer = 2,
}

pod_enum!(StatusLayout: u8 { Motion = 1, Transfer = 2 });

/// Complete serializable controller state, including inputs and pending work.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mb8877 {
    command: u8,
    track: u8,
    sector: u8,
    data: u8,
    inputs: DriveInputs,
    phase: Phase,
    remaining: u32,
    direction: Direction,
    head_load: bool,
    intrq: bool,
    drq: bool,
    status_layout: StatusLayout,
    result: u8,
    force: u8,
    restore_steps: u8,
    media: Media,
}

pod_struct!(Mb8877 {
    1 => command: u8,
    2 => track: u8,
    3 => sector: u8,
    4 => data: u8,
    5 => inputs: DriveInputs,
    6 => phase: Phase,
    7 => remaining: u32,
    8 => direction: Direction,
    9 => head_load: bool,
    10 => intrq: bool,
    11 => drq: bool,
    12 => status_layout: StatusLayout,
    13 => result: u8,
    14 => force: u8,
    15 => restore_steps: u8,
    16 => media: Media,
});

impl Default for Mb8877 {
    fn default() -> Self {
        Self::new()
    }
}

impl Mb8877 {
    /// Create an idle controller with all external signals deasserted.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            command: 0,
            track: 0,
            sector: 0,
            data: 0,
            inputs: DriveInputs {
                ready: false,
                index: false,
                track_zero: false,
                write_protect: false,
                head_engaged: false,
                double_density: false,
                write_fault: false,
            },
            phase: Phase::Idle,
            remaining: 0,
            direction: Direction::Out,
            head_load: false,
            intrq: false,
            drq: false,
            status_layout: StatusLayout::Motion,
            result: 0,
            force: 0,
            restore_steps: 0,
            media: Media::IDLE,
        }
    }

    /// Check cross-field invariants after decoding a controller state.
    ///
    /// The machine must reject a decoded state that fails this check before
    /// installing it or advancing its clock.
    #[must_use]
    pub fn valid(&self) -> bool {
        let command = Command::decode(self.command);
        let force = command == Command::ForceInterrupt;
        let edge_mask = FORCE_MASK & !FORCE_IMMEDIATE;
        if self.force & !FORCE_MASK != 0
            || self.force & edge_mask != if force { self.command & edge_mask } else { 0 }
            || (force && self.command & FORCE_MASK == 0 && self.force != 0)
            || (force && self.command & FORCE_IMMEDIATE != 0 && self.force & FORCE_IMMEDIATE == 0)
        {
            return false;
        }
        let motion = matches!(
            command,
            Command::Restore | Command::Seek | Command::Step | Command::StepIn | Command::StepOut
        );
        let single_step = matches!(command, Command::Step | Command::StepIn | Command::StepOut);
        let motion_status = self.status_layout == StatusLayout::Motion;
        if (!force && motion != motion_status)
            || (self.phase != Phase::Idle && (force || self.intrq))
            || (motion_status && self.drq)
            || !self.valid_transfer_status(command)
        {
            return false;
        }
        let restoring = self.phase == Phase::Move && command == Command::Restore;
        if restoring {
            if self.direction != Direction::Out || self.track != RESTORE_LIMIT - self.restore_steps
            {
                return false;
            }
        } else if self.restore_steps != 0 {
            return false;
        }

        let can_settle = self.command & VERIFY != 0 && self.head_load;
        let inactive = self.media.inactive();
        match self.phase {
            Phase::Idle => self.remaining == 0 && self.media == Media::IDLE,
            Phase::Move => {
                let max = if restoring && self.restore_steps == 0 {
                    DIRECTION_SETUP_CLOCKS + RESTORE_OVERHEAD_CLOCKS
                } else if single_step {
                    DIRECTION_SETUP_CLOCKS
                } else {
                    self.step_period()
                };
                motion && inactive && self.result == 0 && (1..=max).contains(&self.remaining)
            }
            Phase::FinishStep => {
                single_step
                    && inactive
                    && self.result == 0
                    && (1..=self.step_period()).contains(&self.remaining)
            }
            Phase::Settle => {
                can_settle
                    && inactive
                    && self.result == 0
                    && (1..=VERIFY_SETTLE_CLOCKS).contains(&self.remaining)
            }
            Phase::WaitHead => {
                (can_settle || (!motion && self.head_load))
                    && !self.inputs.head_engaged
                    && inactive
                    && self.result == 0
                    && self.remaining == 0
            }
            Phase::Verify => can_settle && motion && self.media.valid(self, command),
            Phase::Transfer => !motion && self.head_load && self.media.valid(self, command),
        }
    }

    /// The INTRQ output level.
    #[must_use]
    pub const fn intrq(&self) -> bool {
        self.intrq || self.force & FORCE_IMMEDIATE != 0
    }

    /// The DRQ output level.
    #[must_use]
    pub const fn drq(&self) -> bool {
        self.drq
    }

    /// The HLD output level.
    #[must_use]
    pub const fn head_load(&self) -> bool {
        self.head_load
    }

    /// The DIRC output level interpreted as a direction.
    #[must_use]
    pub const fn direction(&self) -> Direction {
        self.direction
    }

    /// Whether Type I verification is scanning the byte stream.
    #[must_use]
    pub fn verifying(&self) -> bool {
        self.phase == Phase::Verify
    }

    /// Apply drive signals at the current clock boundary.
    pub fn set_inputs(&mut self, inputs: DriveInputs) {
        let index = !self.inputs.index && inputs.index;
        let ready = !self.inputs.ready && inputs.ready;
        let not_ready = self.inputs.ready && !inputs.ready;
        self.inputs = inputs;

        if (index && self.force & FORCE_INDEX != 0)
            || (ready && self.force & FORCE_READY != 0)
            || (not_ready && self.force & FORCE_NOT_READY != 0)
        {
            self.intrq = true;
        }

        if self.write_gate() && inputs.write_fault {
            self.write_failed();
            return;
        }
        // A coincident index precedes newly entering the search from HLT.
        if index {
            self.media_index();
            if self.write_gate() && inputs.write_fault {
                self.write_failed();
                return;
            }
        }
        if self.phase == Phase::WaitHead && self.inputs.head_engaged {
            self.start_track_io();
        }
    }

    /// Read a host register and acknowledge its request, if any.
    pub fn read(&mut self, register: Register) -> u8 {
        match register {
            Register::StatusCommand => {
                self.intrq = false;
                self.status()
            }
            Register::Track => self.track,
            Register::Sector => self.sector,
            Register::Data => {
                self.drq = false;
                self.data
            }
        }
    }

    /// Write a host register.
    pub fn write(&mut self, register: Register, value: u8) {
        match register {
            Register::StatusCommand => self.write_command(value),
            Register::Track => {
                if self.phase == Phase::Idle {
                    self.track = value;
                }
            }
            Register::Sector => {
                if self.phase == Phase::Idle {
                    self.sector = value;
                }
            }
            Register::Data => {
                self.data = value;
                self.drq = false;
            }
        }
    }

    /// Last accepted command, including the flag bits hidden by status reads.
    #[must_use]
    pub const fn command(&self) -> u8 {
        self.command
    }

    /// Status without acknowledging INTRQ.
    #[must_use]
    pub fn status(&self) -> u8 {
        let ready = status_bit(NOT_READY, !self.inputs.ready);
        let busy = status_bit(BUSY, self.phase != Phase::Idle);
        let drive = if self.status_layout == StatusLayout::Motion {
            status_bit(PROTECTED, self.inputs.write_protect)
                | status_bit(HEAD_LOADED, self.head_load && self.inputs.head_engaged)
                | status_bit(TRACK_ZERO, self.inputs.track_zero)
                | status_bit(INDEX_OR_DRQ, self.inputs.index)
        } else {
            status_bit(INDEX_OR_DRQ, self.drq)
        };
        ready | busy | drive | self.result
    }

    /// Clocks to the next timed event, or zero when a track cell is due.
    #[must_use]
    pub const fn next_event(&self) -> Option<u32> {
        match self.phase {
            Phase::Move | Phase::FinishStep | Phase::Settle | Phase::Verify => Some(self.remaining),
            Phase::Transfer => {
                if self.media.stage.awaiting_index() {
                    None
                } else {
                    Some(self.remaining)
                }
            }
            Phase::Idle | Phase::WaitHead => None,
        }
    }

    /// Advance by controller clocks with inputs held constant. Returns STEP edges.
    ///
    /// A board that moves a head in response to STEP should use [`Self::next_event`]
    /// to stop at each edge, apply the step, then feed back any changed signals
    /// via [`Self::set_inputs`] before advancing again. The clock stops at a
    /// due track cell until the board calls [`Self::track_cell`]. The board
    /// must stop at that deadline before supplying more clocks.
    pub fn clock(&mut self, cycles: u32) -> Option<Steps> {
        let mut left = cycles;
        let mut steps: Option<Steps> = None;
        while let Some(deadline) = self.next_event() {
            if self.cell_due() {
                break;
            }
            if left < deadline {
                self.remaining -= left;
                break;
            }
            left -= deadline;
            self.remaining = 0;
            if self.advance() {
                let batch = steps.get_or_insert(Steps {
                    direction: self.direction(),
                    count: 0,
                    first_clock: cycles - left,
                    period: self.step_period(),
                });
                batch.count += 1;
            }
        }
        steps
    }

    fn write_command(&mut self, value: u8) {
        let command = Command::decode(value);
        if command == Command::ForceInterrupt {
            if self.phase == Phase::Idle {
                self.status_layout = StatusLayout::Motion;
                self.result = 0;
                self.drq = false;
            }
            self.clear_work();
            self.command = value;
            self.intrq = false;
            let conditions = value & FORCE_MASK;
            self.force = if conditions == 0 {
                0
            } else {
                (self.force & FORCE_IMMEDIATE) | conditions
            };
            return;
        }
        if self.phase != Phase::Idle {
            return;
        }

        self.command = value;
        self.intrq = false;
        self.drq = false;
        self.force &= FORCE_IMMEDIATE;
        self.result = 0;
        self.media.mfm = self.inputs.double_density;
        match command {
            Command::Restore
            | Command::Seek
            | Command::Step
            | Command::StepIn
            | Command::StepOut => self.start_motion(command),
            Command::ReadSector
            | Command::WriteSector
            | Command::ReadAddress
            | Command::ReadTrack
            | Command::WriteTrack => self.start_transfer(),
            Command::ForceInterrupt => {}
        }
    }

    fn start_motion(&mut self, command: Command) {
        self.status_layout = StatusLayout::Motion;
        self.head_load = self.command & HEAD_LOAD != 0;
        self.restore_steps = 0;
        self.phase = Phase::Move;
        self.remaining = DIRECTION_SETUP_CLOCKS;
        match command {
            Command::Restore => {
                self.direction = Direction::Out;
                self.track = RESTORE_LIMIT;
                self.data = 0;
                self.remaining += RESTORE_OVERHEAD_CLOCKS;
            }
            Command::Seek => {
                if self.data != self.track {
                    self.direction = self.seek_direction();
                }
            }
            Command::StepIn => self.direction = Direction::In,
            Command::StepOut => self.direction = Direction::Out,
            Command::Step
            | Command::ReadSector
            | Command::WriteSector
            | Command::ReadAddress
            | Command::ReadTrack
            | Command::WriteTrack
            | Command::ForceInterrupt => {}
        }
    }

    const fn step_period(&self) -> u32 {
        STEP_PERIODS[(self.command & RATE_MASK) as usize]
    }

    fn advance(&mut self) -> bool {
        match self.phase {
            Phase::Move => self.move_head(),
            Phase::FinishStep => {
                self.finish_motion();
                false
            }
            Phase::Settle => {
                self.wait_for_head();
                false
            }
            Phase::Transfer => {
                if self.media.stage == TrackPhase::PrimeTrack {
                    self.complete_track_prime();
                }
                false
            }
            Phase::Idle | Phase::WaitHead | Phase::Verify => false,
        }
    }

    fn move_head(&mut self) -> bool {
        match Command::decode(self.command) {
            Command::Restore => {
                if self.inputs.track_zero {
                    self.track = 0;
                } else if self.restore_steps == RESTORE_LIMIT {
                    self.result |= status_bit(SEEK_ERROR_OR_RNF, self.command & VERIFY != 0);
                    self.finish();
                    return false;
                } else {
                    self.restore_steps += 1;
                    self.update_track();
                    self.remaining = self.step_period();
                    return true;
                }
            }
            Command::Seek => {
                if self.track != self.data {
                    let direction = self.seek_direction();
                    if self.direction != direction {
                        self.direction = direction;
                        self.remaining = DIRECTION_SETUP_CLOCKS;
                        return false;
                    }
                    if self.direction == Direction::In || !self.inputs.track_zero {
                        self.update_track();
                        self.remaining = self.step_period();
                        return true;
                    }
                    self.track = 0;
                }
            }
            Command::Step | Command::StepIn | Command::StepOut => {
                let move_head = self.direction == Direction::In || !self.inputs.track_zero;
                if move_head {
                    if self.command & UPDATE != 0 {
                        self.update_track();
                    }
                    self.phase = Phase::FinishStep;
                    self.remaining = self.step_period();
                    return true;
                }
                self.track = 0;
            }
            Command::ReadSector
            | Command::WriteSector
            | Command::ReadAddress
            | Command::ReadTrack
            | Command::WriteTrack
            | Command::ForceInterrupt => {}
        }
        self.finish_motion();
        false
    }

    const fn seek_direction(&self) -> Direction {
        if self.data > self.track {
            Direction::In
        } else {
            Direction::Out
        }
    }

    fn update_track(&mut self) {
        self.track = match self.direction {
            Direction::In => self.track.wrapping_add(1),
            Direction::Out => self.track.wrapping_sub(1),
        };
    }

    fn finish_motion(&mut self) {
        self.restore_steps = 0;
        if self.command & VERIFY == 0 {
            self.finish();
        } else {
            self.head_load = true;
            self.phase = Phase::Settle;
            self.remaining = VERIFY_SETTLE_CLOCKS;
        }
    }

    fn clear_work(&mut self) {
        self.phase = Phase::Idle;
        self.remaining = 0;
        self.restore_steps = 0;
        self.media = Media::IDLE;
    }

    fn finish(&mut self) {
        self.clear_work();
        self.intrq = true;
    }
}

const fn status_bit(mask: u8, asserted: bool) -> u8 {
    if asserted { mask } else { 0 }
}
