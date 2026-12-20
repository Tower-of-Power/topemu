// SPDX-License-Identifier: MPL-2.0
//! 3DO XBUS expansion fabric (`TXBS`) and timed empty native MEI CD drive (`TDRV`).

use top_clio::{XbusCpuReadOp, XbusCpuWriteOp};
use top_state::{Pod, StateError};

/// Savestate chunk tag for the XBUS fabric.
pub const XBUS_CHUNK: [u8; 4] = *b"TXBS";
/// Savestate chunk version for `TXBS`.
pub const XBUS_VERSION: u16 = 1;
/// Savestate chunk tag for the empty MEI drive.
pub const DRIVE_CHUNK: [u8; 4] = *b"TDRV";
/// Savestate chunk version for `TDRV`.
pub const DRIVE_VERSION: u16 = 1;

const UNIT_DRIVE: u8 = 0;
const UNIT_CONTROLLER: u8 = 15;

const POLL_STAT_EN: u8 = 1 << 0;
const POLL_ATTN_EN: u8 = 1 << 2;
const POLL_RESET_CTL: u8 = 1 << 3;
const POLL_STAT_VALID: u8 = 1 << 4;
const POLL_ATTN: u8 = 1 << 6;
const POLL_MEDIA_ACCESS: u8 = 1 << 7;

const MEI_DOOR_CLOSED: u8 = 0x80;
const MEI_ERROR: u8 = 0x10;
const MEI_DOUBLE_SPEED: u8 = 0x02;
const MEI_READY: u8 = 0x01;

const SENSE_OK: u8 = 0x00;
const SENSE_RESET: u8 = 0x12;
const SENSE_CMD_ERR: u8 = 0x14;
const SENSE_DISC_ABSENT: u8 = 0x15;
const SENSE_ILLEGAL_REQ: u8 = 0x17;

/// Bus-level outcome when an XBUS access targets an unpopulated unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XbusFault {
    /// `CREADY` timeout on an unpopulated unit (`1..=14`); caller latches
    /// MADAM `ABORT` bit 2 (`CLIOT`) and returns `CycleStatus::BusError`.
    Timeout,
}

/// Scalar continuation for the XBUS expansion fabric (`TXBS`, path `[5, 0, 0, 0]`).
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
pub struct XbusFabricState {
    #[id(1)]
    pub selected: u8,
    #[id(2)]
    pub unit15_poll: u8,
    #[id(3)]
    pub dma_armed: bool,
    #[id(4)]
    pub pending_irq: bool,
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
        }
    }

    /// Validates fabric invariants.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if reserved controller poll bits are set.
    pub const fn validate(self) -> Result<(), StateError> {
        if self.unit15_poll & 0xF0 != 0 {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// Scalar continuation for the empty native MEI CD drive (`TDRV`, path `[5, 1, 0, 0]`).
///
/// Deliberately does NOT implement `Default` (ADR-0007 C6).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "Independent hardware mechanism and poll latches"
)]
pub struct EmptyDriveState {
    #[id(1)]
    pub door_closed: bool,
    #[id(2)]
    pub double_speed: bool,
    #[id(3)]
    pub poll_ctrl: u8,
    #[id(4)]
    pub attention: bool,
    #[id(5)]
    pub media_access: bool,
    #[id(6)]
    pub last_sense: u8,
    #[id(7)]
    pub cmd_buf: [u8; 7],
    #[id(8)]
    pub cmd_len: u8,
    #[id(9)]
    pub status_fifo: [u8; 32],
    #[id(10)]
    pub status_head: u8,
    #[id(11)]
    pub status_len: u8,
    #[id(12)]
    pub mode_pages: [[u8; 5]; 6],
    #[id(13)]
    pub media_generation: u32,
    #[id(14)]
    pub reply_ready_at: u64,
    #[id(15)]
    pub status_published: bool,
}

impl EmptyDriveState {
    /// Cold power-on state: closed empty drawer, native 2× speed capability,
    /// empty command and status FIFOs.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            door_closed: true,
            double_speed: true,
            poll_ctrl: 0,
            attention: false,
            media_access: false,
            last_sense: SENSE_OK,
            cmd_buf: [0; 7],
            cmd_len: 0,
            status_fifo: [0; 32],
            status_head: 0,
            status_len: 0,
            mode_pages: [[0; 5], [0; 5], [0; 5], [0x80, 0, 0, 0, 0], [0; 5], [0; 5]],
            media_generation: 0,
            reply_ready_at: 0,
            status_published: false,
        }
    }

    /// Validates queue cursors and control bit widths.
    ///
    /// # Errors
    /// Returns [`StateError::InvalidScalar`] if any FIFO cursor or nibble exceeds bounds.
    pub const fn validate(&self) -> Result<(), StateError> {
        if self.poll_ctrl > 0x0F
            || self.cmd_len > 7
            || self.status_head >= 32
            || self.status_len > 32
            || (self.status_published && self.status_len == 0)
        {
            return Err(StateError::InvalidScalar);
        }
        Ok(())
    }
}

/// XBUS expansion fabric routing CLIO host transactions to unit 0 (empty MEI
/// drive), unit 15 (motherboard expansion buffer controller), or timeout faults
/// on unpopulated units `1..=14`.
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

    /// Soft-resets fabric selection while retaining connected units (`board.rs` note 8).
    pub fn soft_reset(&mut self) {
        self.state.selected = 0;
        self.state.dma_armed = false;
        self.state.pending_irq = false;
    }

    /// Passive peek of the selected device's poll register.
    #[must_use]
    pub fn peek_poll(&self, drive: &EmptyDrive, dev_sel: u8) -> u8 {
        match dev_sel & 0x0F {
            UNIT_DRIVE => drive.peek_poll(),
            UNIT_CONTROLLER => self.state.unit15_poll,
            _ => 0,
        }
    }

    /// Returns whether any connected XBUS device is asserting `EXINT`.
    #[must_use]
    pub fn exint_asserted(&self, drive: &EmptyDrive) -> bool {
        let _ = self;
        drive.irq_asserted()
    }

    /// Executes a CLIO-dispatched CPU XBUS read cycle on `dev_sel`.
    ///
    /// # Errors
    /// Returns [`XbusFault::Timeout`] for unpopulated units `1..=14`.
    pub fn cpu_read(
        &mut self,
        drive: &mut EmptyDrive,
        op: XbusCpuReadOp,
        dev_sel: u8,
    ) -> Result<u8, XbusFault> {
        let unit = dev_sel & 0x0F;
        let byte = match unit {
            UNIT_DRIVE => match op {
                XbusCpuReadOp::Poll => drive.read_poll(),
                XbusCpuReadOp::CmdStat => drive.read_status(),
                XbusCpuReadOp::Data => 0,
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
        drive: &mut EmptyDrive,
        op: XbusCpuWriteOp,
        dev_sel: u8,
        now: u64,
        bus_period: u64,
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
                XbusCpuWriteOp::CmdStat(byte) => drive.write_command(byte, now, bus_period),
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

/// Native MEI empty CD-ROM drive attached at XBUS unit 0 (`drive.rs` notes 1–3, 9).
pub struct EmptyDrive {
    state: EmptyDriveState,
}

impl EmptyDrive {
    /// Initializes a cold closed, empty MEI drive.
    #[must_use]
    pub const fn power_on() -> Self {
        Self {
            state: EmptyDriveState::power_on(),
        }
    }

    /// Returns the complete drive scalar state.
    #[must_use]
    pub const fn state(&self) -> &EmptyDriveState {
        &self.state
    }

    /// Replaces drive state after validation.
    ///
    /// # Errors
    /// Propagates [`StateError::InvalidScalar`] if `state` is invalid.
    pub fn load_state(&mut self, state: EmptyDriveState) -> Result<(), StateError> {
        state.validate()?;
        self.state = state;
        Ok(())
    }

    /// Deadline of the next unpublished status reply, if any (ADR-0026 step 3).
    #[must_use]
    pub const fn next_publication(&self) -> Option<u64> {
        if self.state.status_len > 0 && !self.state.status_published {
            Some(self.state.reply_ready_at)
        } else {
            None
        }
    }

    /// Publishes staged status bytes whose publication deadline has arrived
    /// (ADR-0026 step 3).
    pub fn publish_due(&mut self, at: u64) {
        if self.state.status_len > 0
            && !self.state.status_published
            && self.state.reply_ready_at <= at
        {
            self.state.status_published = true;
        }
    }

    /// Side-effect-free peek of the drive's poll byte.
    #[must_use]
    pub const fn peek_poll(&self) -> u8 {
        let mut poll = self.state.poll_ctrl & 0x0F;
        if self.state.status_published && self.state.status_len > 0 {
            poll |= POLL_STAT_VALID;
        }
        if self.state.attention {
            poll |= POLL_ATTN;
        }
        if self.state.media_access {
            poll |= POLL_MEDIA_ACCESS;
        }
        poll
    }

    /// Reads the poll byte without altering flags (`drive.rs` note 2).
    #[must_use]
    pub const fn read_poll(&self) -> u8 {
        self.peek_poll()
    }

    /// Writes the low-nibble poll control register.
    pub fn write_poll(&mut self, value: u8) {
        self.state.poll_ctrl = value & 0x0F;
        if value & POLL_RESET_CTL != 0 {
            self.state.attention = false;
            self.state.media_access = false;
        }
    }

    /// Returns whether the drive asserts XBUS `EXINT`.
    #[must_use]
    pub const fn irq_asserted(&self) -> bool {
        let stat_ready = self.state.status_published && self.state.status_len > 0;
        let stat_irq = (self.state.poll_ctrl & POLL_STAT_EN != 0) && stat_ready;
        let attn_irq = (self.state.poll_ctrl & POLL_ATTN_EN != 0) && self.state.attention;
        stat_irq || attn_irq
    }

    /// Pops one published reply byte from the status FIFO (`drive.rs` note 2).
    /// Empty FIFO reads return `0` and leave device state unchanged.
    #[must_use]
    pub fn read_status(&mut self) -> u8 {
        if !self.state.status_published || self.state.status_len == 0 {
            return 0;
        }
        let head = usize::from(self.state.status_head);
        let byte = self.state.status_fifo[head];
        self.state.status_head = (self.state.status_head + 1) & 31;
        self.state.status_len -= 1;
        if self.state.status_len == 0 {
            self.state.status_published = false;
        }
        byte
    }

    /// Pushes one command byte from CLIO's `CMDSTAT` write window.
    ///
    /// Single-byte abort (`0x08`) executes immediately; all other MEI commands
    /// execute once 7 bytes (opcode + 6 arguments) have been collected.
    pub fn write_command(&mut self, byte: u8, now: u64, bus_period: u64) {
        if self.state.cmd_len == 0 && byte == 0x08 {
            self.clear_status();
            let status = self.status_byte(false);
            self.stage_reply(&[0x08, status], now.saturating_add(bus_period));
            return;
        }
        let idx = usize::from(self.state.cmd_len);
        if idx < 7 {
            self.state.cmd_buf[idx] = byte;
            self.state.cmd_len += 1;
        }
        if self.state.cmd_len == 7 {
            let cmd = self.state.cmd_buf;
            self.state.cmd_len = 0;
            self.execute_command(cmd, now.saturating_add(bus_period));
        }
    }

    fn execute_command(&mut self, cmd: [u8; 7], ready_at: u64) {
        self.clear_status();
        let op = cmd[0];
        match op {
            0x83 => {
                // Tagged native MEI Read-ID (12 bytes): mfr 0x0010, dev 0x0001 and
                // field meanings come from drive.rs note 1; rev 0x0001, flags 0x0000,
                // and drv 0x0000 are provisional CORE1 defaults pending U-1061/U-1062.
                let s = self.status_byte(false);
                self.stage_reply(
                    &[
                        0x83, 0x00, 0x10, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, s,
                    ],
                    ready_at,
                );
            }
            0x80 => {
                // Interface data-path check (drive.rs register map).
                let s = self.status_byte(false);
                self.stage_reply(&[0x80, 0xAA, 0x55, s], ready_at);
            }
            0x82 => {
                // Sense (10 bytes: tag, 8 repeated sense bytes, status), consuming sense.
                let sense = self.state.last_sense;
                self.state.last_sense = SENSE_OK;
                let s = self.status_byte(false);
                self.stage_reply(
                    &[
                        0x82, sense, sense, sense, sense, sense, sense, sense, sense, s,
                    ],
                    ready_at,
                );
            }
            0x04 | 0x05 | 0x0B | 0x0C => {
                // Diagnostics, no-op, flush, lock: tagged two-byte S replies follow
                // the Panasonic FZ-1 Technical Guide table rows as a deliberate CORE1
                // profile choice (drive.rs note 3 records Opera's rejections/padding).
                let s = self.status_byte(false);
                self.stage_reply(&[op, s], ready_at);
            }
            0x06 => {
                // Open/eject drawer.
                self.state.door_closed = false;
                self.state.media_access = true;
                let s = self.status_byte(false);
                self.stage_reply(&[0x06, s], ready_at);
            }
            0x07 => {
                // Close drawer; remains empty (disc and spindle stay clear, drive.rs note 9).
                self.state.door_closed = true;
                self.state.media_access = true;
                let s = self.status_byte(false);
                self.stage_reply(&[0x07, s], ready_at);
            }
            0x0A => {
                // Drive reset (Opera tagged two-byte reply baseline, drive.rs note 3).
                self.state.cmd_len = 0;
                self.state.last_sense = SENSE_RESET;
                self.state.attention = false;
                let s = self.status_byte(false);
                self.stage_reply(&[0x0A, s], ready_at);
            }
            0x09 => {
                // Set mode page (pages 0..=5).
                let page = usize::from(cmd[1]);
                if page < 6 {
                    self.state.mode_pages[page].copy_from_slice(&cmd[2..7]);
                    if page == 3 {
                        self.state.double_speed = (cmd[2] & 0x80) != 0;
                    }
                    let s = self.status_byte(false);
                    self.stage_reply(&[0x09, s], ready_at);
                } else {
                    self.state.last_sense = SENSE_ILLEGAL_REQ;
                    let s = self.status_byte(true);
                    self.stage_reply(&[0x09, s], ready_at);
                }
            }
            0x84 => {
                // Get mode page (Opera 5-byte reply: tag, 3 page bytes, S).
                let page = usize::from(cmd[1]);
                if page < 6 {
                    let p = self.state.mode_pages[page];
                    let s = self.status_byte(false);
                    self.stage_reply(&[0x84, p[0], p[1], p[2], s], ready_at);
                } else {
                    self.state.last_sense = SENSE_ILLEGAL_REQ;
                    let s = self.status_byte(true);
                    self.stage_reply(&[0x84, s], ready_at);
                }
            }
            // Media commands fail with error bit 0x10 and sense 0x15 (disc absent).
            0x01 | 0x02 | 0x03 | 0x0E | 0x0F | 0x10 | 0x85 | 0x86 | 0x87 | 0x88 | 0x89 | 0x8A
            | 0x8B | 0x8C | 0x8D => {
                self.state.last_sense = SENSE_DISC_ABSENT;
                let s = self.status_byte(true);
                self.stage_reply(&[op, s], ready_at);
            }
            _ => {
                self.state.last_sense = SENSE_CMD_ERR;
                let s = self.status_byte(true);
                self.stage_reply(&[op, s], ready_at);
            }
        }
    }

    const fn status_byte(&self, error: bool) -> u8 {
        let mut s = 0;
        if self.state.door_closed {
            s |= MEI_DOOR_CLOSED;
        }
        if self.state.double_speed {
            s |= MEI_DOUBLE_SPEED;
        }
        if error {
            s |= MEI_ERROR;
        } else {
            s |= MEI_READY;
        }
        s
    }

    fn clear_status(&mut self) {
        self.state.status_head = 0;
        self.state.status_len = 0;
        self.state.status_published = false;
        self.state.reply_ready_at = 0;
    }

    fn stage_reply(&mut self, bytes: &[u8], ready_at: u64) {
        self.clear_status();
        let count = bytes.len().min(32);
        self.state.status_fifo[..count].copy_from_slice(&bytes[..count]);
        self.state.status_len = u8::try_from(count).unwrap_or(32);
        self.state.reply_ready_at = ready_at;
        self.state.status_published = false;
    }
}
