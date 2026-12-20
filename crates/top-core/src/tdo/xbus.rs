// SPDX-License-Identifier: MPL-2.0
//! 3DO XBUS expansion fabric (`TXBS` v2) and unit 0 MEI CD-ROM drive routing.

use top_clio::{XbusCpuReadOp, XbusCpuWriteOp};
use top_state::{MemBlock, Pod, StateError};

pub use super::drive_impl::{
    DRIVE_BUF_KEY, DRIVE_BUF_LEN, DRIVE_CHUNK, DRIVE_VERSION, DriveMotion, DriveTiming,
    MAX_DISC_FRAMES, MeiDrive, MeiDriveState, PREGAP_FRAMES, SENSE_ADDRESS, SENSE_CMD_ERR,
    SENSE_CMD_FIELD, SENSE_DISC_ABSENT, SENSE_END_OF_RANGE, SENSE_ILLEGAL_REQ, SENSE_MEDIA_CHANGED,
    SENSE_NOT_READY, SENSE_OK, SENSE_RESET, SENSE_TOC_UNREADABLE, SENSE_UNRECOVERED_READ,
    TRAY_OP_CLOSE, TRAY_OP_CLOSE_EMPTY, TRAY_OP_NONE, TRAY_OP_OPEN, TdoDisc, TdoDiscError,
    frame_to_msf, msf_to_frame,
};

/// Savestate chunk tag for the XBUS fabric.
pub const XBUS_CHUNK: [u8; 4] = *b"TXBS";
/// Savestate chunk version for `TXBS` (v2 adds DMA continuation and generation fence).
pub const XBUS_VERSION: u16 = 2;

/// Minimum B-ticks per 32-bit XBUS DMA beat (25 B-ticks at 25 MHz = 4.00 MB/s
/// ceiling matching Panasonic FZ-1 32 KiB buffer specification, `drive.rs` note 7).
pub const XBUS_DMA_MIN_BEAT_B_TICKS: u64 = 25;

const UNIT_DRIVE: u8 = 0;
const UNIT_CONTROLLER: u8 = 15;

/// Bus-level outcome when an XBUS access targets an unpopulated unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XbusFault {
    /// `CREADY` timeout on an unpopulated unit (`1..=14`); caller latches
    /// MADAM `ABORT` bit 2 (`CLIOT`) and returns `CycleStatus::BusError`.
    Timeout,
}

/// Scalar continuation for the XBUS expansion fabric (`TXBS` v2, path `[5, 0, 0, 0]`).
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "Independent XBUS fabric DMA and IRQ latches"
)]
pub struct XbusFabricState {
    #[id(1)]
    pub selected: u8,
    #[id(2)]
    pub unit15_poll: u8,
    #[id(3)]
    pub dma_armed: bool,
    #[id(4)]
    pub pending_irq: bool,
    #[id(5)]
    pub dma_active: bool,
    #[id(6)]
    pub dma_write: bool,
    #[id(7)]
    pub dma_use_xfrcnt: bool,
    #[id(8)]
    pub dma_generation: u32,
    #[id(9)]
    pub dma_next_beat_at: u64,
    #[id(10)]
    pub dma_seq: u32,
}

impl XbusFabricState {
    /// Cold power-on fabric state.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            selected: 0,
            unit15_poll: 0,
            dma_armed: false,
            pending_irq: false,
            dma_active: false,
            dma_write: false,
            dma_use_xfrcnt: false,
            dma_generation: 0,
            dma_next_beat_at: 0,
            dma_seq: 0,
        }
    }

    /// Validates fabric invariants.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if reserved controller poll bits
    /// or DMA continuation fields are invalid.
    pub const fn validate(self) -> Result<(), StateError> {
        if self.unit15_poll & 0xF0 != 0
            || (self.dma_active && !self.dma_armed)
            || (self.dma_armed && self.dma_next_beat_at == u64::MAX)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// XBUS expansion fabric routing CLIO host transactions and MADAM XBUS DMA
/// beats to unit 0 (MEI CD-ROM drive), unit 15 (motherboard expansion buffer
/// controller), or timeout faults on unpopulated units `1..=14`.
pub struct XbusFabric {
    state: XbusFabricState,
}

impl XbusFabric {
    /// Initializes a cold expansion fabric.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            state: XbusFabricState::power_on(),
        }
    }

    /// Constructs a fabric from validated scalar state.
    ///
    /// # Errors
    /// Propagates [`StateError::InvalidScalar`] if `state` is invalid.
    pub fn from_state(state: XbusFabricState) -> Result<Self, StateError> {
        state.validate()?;
        Ok(Self { state })
    }

    /// Returns the complete fabric scalar state.
    #[must_use]
    pub const fn state(&self) -> &XbusFabricState {
        &self.state
    }

    /// Replaces fabric state after validation.
    ///
    /// # Errors
    /// Propagates [`StateError::InvalidScalar`] if `state` is invalid.
    pub fn load_state(&mut self, state: XbusFabricState) -> Result<(), StateError> {
        state.validate()?;
        self.state = state;
        Ok(())
    }

    /// Soft-resets fabric selection and DMA state while retaining connected
    /// units (`board.rs` note 8).
    pub fn soft_reset(&mut self) {
        self.state.selected = 0;
        self.state.pending_irq = false;
        self.disarm_dma();
    }

    /// Arms a new XBUS DMA transfer fenced to `generation`.
    pub fn arm_dma(&mut self, write: bool, use_xfrcnt: bool, generation: u32, first_beat_at: u64) {
        self.state.dma_armed = true;
        self.state.dma_active = true;
        self.state.dma_write = write;
        self.state.dma_use_xfrcnt = use_xfrcnt;
        self.state.dma_generation = generation;
        self.state.dma_next_beat_at = first_beat_at;
    }

    /// Disarms any armed or active XBUS DMA transfer.
    pub fn disarm_dma(&mut self) {
        self.state.dma_armed = false;
        self.state.dma_active = false;
        self.state.dma_write = false;
        self.state.dma_use_xfrcnt = false;
        self.state.dma_next_beat_at = 0;
    }

    /// Cancels an outstanding XBUS-to-RAM DMA whose admitted media generation
    /// no longer matches `current_gen` (ADR-0026 step 1 / step 4).
    /// Returns `true` when stale DMA was fenced.
    pub fn fence_generation(&mut self, current_gen: u32) -> bool {
        if self.state.dma_armed && !self.state.dma_write && self.state.dma_generation != current_gen
        {
            self.disarm_dma();
            return true;
        }
        false
    }

    /// Computes the next eligible XBUS DMA beat tick, or `None` when DMA is
    /// idle, blocked by DIPIR, fenced by a generation change, or awaiting more
    /// optical bytes in the drive's 32 KiB buffer.
    #[must_use]
    pub const fn next_dma_beat(&self, drive: &MeiDrive, dipir_allowed: bool) -> Option<u64> {
        if !self.state.dma_armed || !self.state.dma_active || !dipir_allowed {
            return None;
        }
        if !self.state.dma_write {
            if (self.state.selected & 0x0F) != UNIT_DRIVE {
                return None;
            }
            let ready = drive.dma_ready_bytes(self.state.dma_generation);
            if ready == 0 || (ready < 4 && drive.state().read_remaining > 0) {
                return None;
            }
        }
        Some(self.state.dma_next_beat_at)
    }

    /// Allocates a beat sequence number and advances the next beat deadline.
    pub fn advance_dma_beat(&mut self, next_at: u64) -> u32 {
        let seq = self.state.dma_seq;
        self.state.dma_seq = seq.wrapping_add(1);
        self.state.dma_next_beat_at = next_at;
        seq
    }

    /// Returns the 32-bit DMA beat period in 25 MHz B-ticks from CLIO's
    /// `TYPE0_4` (`0x0408`) register, bounded below by the 4 MB/s hardware
    /// buffer transfer ceiling (`XBUS_DMA_MIN_BEAT_B_TICKS = 25`).
    #[must_use]
    pub const fn dma_beat_b_ticks(type0_4: u32, dev_sel: u8, is_write: bool) -> u64 {
        let [t4, t3, t2, t1] = type0_4.to_le_bytes();
        let byte = match ((dev_sel & 0x80) != 0, is_write) {
            (false, true) => t1,
            (false, false) => t2,
            (true, true) => t3,
            (true, false) => t4,
        };
        if byte == 0 {
            return XBUS_DMA_MIN_BEAT_B_TICKS;
        }
        let setup = u64::from_le_bytes([(byte >> 5) & 7, 0, 0, 0, 0, 0, 0, 0]) + 1;
        let strobe = u64::from_le_bytes([(byte >> 2) & 7, 0, 0, 0, 0, 0, 0, 0]) + 1;
        let hold = u64::from_le_bytes([byte & 3, 0, 0, 0, 0, 0, 0, 0]) + 1;
        let raw = 4 * (setup + strobe + hold);
        if raw < XBUS_DMA_MIN_BEAT_B_TICKS {
            XBUS_DMA_MIN_BEAT_B_TICKS
        } else {
            raw
        }
    }

    /// Passive peek of the selected device's poll register.
    #[must_use]
    pub const fn peek_poll(&self, drive: &MeiDrive, dev_sel: u8) -> u8 {
        match dev_sel & 0x0F {
            UNIT_DRIVE => drive.peek_poll(),
            UNIT_CONTROLLER => self.state.unit15_poll,
            _ => 0,
        }
    }

    /// Returns whether any connected XBUS device is asserting `EXINT`.
    #[must_use]
    pub const fn exint_asserted(&self, drive: &MeiDrive) -> bool {
        let _ = self;
        drive.irq_asserted()
    }

    /// Executes a CLIO-dispatched CPU XBUS read cycle on `dev_sel`.
    ///
    /// # Errors
    /// Returns [`XbusFault::Timeout`] for unpopulated units `1..=14`.
    pub fn cpu_read(
        &mut self,
        drive: &mut MeiDrive,
        drive_buf: &MemBlock,
        op: XbusCpuReadOp,
        dev_sel: u8,
        timing: DriveTiming,
    ) -> Result<u8, XbusFault> {
        let unit = dev_sel & 0x0F;
        let byte = match unit {
            UNIT_DRIVE => match op {
                XbusCpuReadOp::Poll => drive.read_poll(),
                XbusCpuReadOp::CmdStat => drive.read_status(),
                XbusCpuReadOp::Data => drive.read_data_pio(drive_buf, timing),
            },
            UNIT_CONTROLLER => match op {
                XbusCpuReadOp::Poll => self.state.unit15_poll,
                XbusCpuReadOp::CmdStat | XbusCpuReadOp::Data => 0,
            },
            _ => return Err(XbusFault::Timeout),
        };
        self.state.pending_irq = drive.irq_asserted();
        Ok(byte)
    }

    /// Executes a CLIO-dispatched CPU XBUS write cycle on `dev_sel`.
    ///
    /// # Errors
    /// Returns [`XbusFault::Timeout`] for unpopulated units `1..=14` on non-select cycles.
    pub fn cpu_write(
        &mut self,
        drive: &mut MeiDrive,
        op: XbusCpuWriteOp,
        dev_sel: u8,
        timing: DriveTiming,
    ) -> Result<(), XbusFault> {
        if let XbusCpuWriteOp::Select(sel) = op {
            self.state.selected = sel;
            self.state.pending_irq = drive.irq_asserted();
            return Ok(());
        }
        let unit = dev_sel & 0x0F;
        match unit {
            UNIT_DRIVE => match op {
                XbusCpuWriteOp::Poll(val) => drive.write_poll(val),
                XbusCpuWriteOp::CmdStat(byte) => drive.write_command(byte, timing),
                XbusCpuWriteOp::Data(_) | XbusCpuWriteOp::Select(_) => {}
            },
            UNIT_CONTROLLER => {
                if let XbusCpuWriteOp::Poll(val) = op {
                    self.state.unit15_poll = val & 0x0F;
                }
            }
            _ => return Err(XbusFault::Timeout),
        }
        self.state.pending_irq = drive.irq_asserted();
        Ok(())
    }
}
