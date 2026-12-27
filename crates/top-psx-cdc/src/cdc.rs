// SPDX-License-Identifier: MPL-2.0
//! The registers of the host interface (crate header, register map).

use crate::command::Interrupt;
use crate::sectors::SectorMemory;
use crate::{BEHAVIOUR_REV, PARAMETER_SIZE, RESULT_SIZE};
use top_state::{StateError, pod_struct};

/// Flag bits a program can see and clear: the response type and the two
/// buffer flags.
const FLAG_BITS: u8 = 0x1f;
/// The response type.
const TYPE_BITS: u8 = 0x07;
/// The upper bits of the flag register, which read as ones.
const FLAG_ONES: u8 = 0xe0;
/// The bits of the request register that exist.
const REQUEST_BITS: u8 = 0xe0;
/// The request to read sector data, BFRD.
const READ_DATA: u8 = 1 << 7;
/// Bytes of a sector without its header and codes.
const USER_DATA: u16 = 0x800;
/// Bytes of the longest sector.
const LONGEST_SECTOR: u16 = 0x924;

/// Every stored register of the host interface.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each flag is a separate latch of the hardware"
)]
pub struct Snapshot {
    pub(crate) revision: u16,
    pub(crate) bank: u8,
    pub(crate) parameters: [u8; PARAMETER_SIZE],
    pub(crate) parameter_count: u8,
    pub(crate) result: [u8; RESULT_SIZE],
    pub(crate) result_count: u8,
    /// The next byte a read returns.
    pub(crate) result_read: u8,
    /// Response bytes are left.
    pub(crate) result_ready: bool,
    pub(crate) flags: u8,
    pub(crate) mask: u8,
    pub(crate) request: u8,
    /// ATV0..ATV3 as written, not yet applied.
    pub(crate) volume_written: [u8; 4],
    /// ATV0..ATV3 in effect.
    pub(crate) volume: [u8; 4],
    pub(crate) adpcm_mute: bool,
    pub(crate) adpcm_busy: bool,
    /// Bytes of the sector that waits, zero for none.
    pub(crate) offered: u16,
    /// The slot of the sector memory the host reads, the bytes in it, and
    /// the next one.
    pub(crate) slot: u8,
    pub(crate) length: u16,
    pub(crate) position: u16,
    /// The host has asked for the sector.
    pub(crate) open: bool,
    pub(crate) busy: bool,
    pub(crate) command: u8,
    pub(crate) command_waiting: bool,
}

impl Snapshot {
    /// The state after power-on. The volume values are a choice: `0x80`
    /// is the documented normal level for the two straight paths.
    pub(crate) const RESET: Self = Self {
        revision: BEHAVIOUR_REV,
        bank: 0,
        parameters: [0; PARAMETER_SIZE],
        parameter_count: 0,
        result: [0; RESULT_SIZE],
        result_count: 0,
        result_read: 0,
        result_ready: false,
        flags: 0,
        mask: 0,
        request: 0,
        volume_written: [0x80, 0, 0x80, 0],
        volume: [0x80, 0, 0x80, 0],
        adpcm_mute: false,
        adpcm_busy: false,
        offered: 0,
        slot: 0,
        length: 0,
        position: 0,
        open: false,
        busy: false,
        command: 0,
        command_waiting: false,
    };

    /// Response type and original result bytes, independent of the read
    /// cursor and mask. The type is zero after a full acknowledgement.
    #[must_use]
    pub fn response(&self) -> (u8, &[u8]) {
        (
            self.flags & TYPE_BITS,
            &self.result[..usize::from(self.result_count).min(RESULT_SIZE)],
        )
    }

    /// The behaviour revision this state was taken with.
    #[must_use]
    pub const fn revision(&self) -> u16 {
        self.revision
    }
}

impl Default for Snapshot {
    fn default() -> Self {
        Self::RESET
    }
}

pod_struct!(Snapshot {
    1 => revision: u16, 2 => bank: u8, 3 => parameters: [u8; PARAMETER_SIZE],
    4 => parameter_count: u8, 5 => result: [u8; RESULT_SIZE], 6 => result_count: u8,
    7 => result_read: u8, 8 => flags: u8, 9 => mask: u8, 10 => request: u8,
    11 => volume_written: [u8; 4], 12 => volume: [u8; 4], 13 => adpcm_mute: bool,
    14 => adpcm_busy: bool, 16 => busy: bool, 17 => command: u8,
    18 => command_waiting: bool, 19 => result_ready: bool, 20 => offered: u16,
    21 => slot: u8, 22 => length: u16, 23 => position: u16, 24 => open: bool,
});

/// A command taken from the interface with its parameter bytes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Request {
    /// The command number as written.
    pub number: u8,
    bytes: [u8; PARAMETER_SIZE],
    count: u8,
}

impl Request {
    /// The parameter bytes, in the order they were written.
    #[must_use]
    pub fn parameters(&self) -> &[u8] {
        &self.bytes[..usize::from(self.count).min(PARAMETER_SIZE)]
    }
}

/// The host interface of the CD-ROM controller.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Cdc {
    s: Snapshot,
}

impl Default for Cdc {
    fn default() -> Self {
        Self::new()
    }
}

impl Cdc {
    /// An interface in its power-on state.
    #[must_use]
    pub const fn new() -> Self {
        Self { s: Snapshot::RESET }
    }

    /// The command and parameter FIFO before the controller accepts them.
    #[must_use]
    pub fn waiting_command(&self) -> Option<Request> {
        self.s.command_waiting.then_some(Request {
            number: self.s.command,
            bytes: self.s.parameters,
            count: self.s.parameter_count,
        })
    }

    /// The canonical state for a board snapshot.
    #[must_use]
    pub const fn snapshot(&self) -> Snapshot {
        self.s
    }

    /// Replaces the state with a decoded snapshot. On error the live
    /// interface is untouched.
    ///
    /// # Errors
    /// Returns `InvalidScalar` if the behaviour revision is not this
    /// build's, or if a field holds a value the hardware field cannot.
    pub fn restore(&mut self, snapshot: Snapshot) -> Result<(), StateError> {
        let s = &snapshot;
        if s.revision != BEHAVIOUR_REV
            || s.bank > 3
            || usize::from(s.parameter_count) > PARAMETER_SIZE
            || usize::from(s.result_count) > RESULT_SIZE
            || usize::from(s.result_read) >= RESULT_SIZE
            || s.flags & !FLAG_BITS != 0
            || s.mask & !FLAG_BITS != 0
            || s.request & !REQUEST_BITS != 0
            || s.offered > LONGEST_SECTOR
            || s.length > LONGEST_SECTOR
            || s.position > s.length
            || s.slot > 1
        {
            return Err(StateError::InvalidScalar);
        }
        self.s = snapshot;
        Ok(())
    }

    /// The status byte, HSTS.
    #[must_use]
    pub fn status(&self) -> u8 {
        let s = &self.s;
        s.bank
            | (u8::from(s.adpcm_busy) << 2)
            | (u8::from(s.parameter_count == 0) << 3)
            | (u8::from(usize::from(s.parameter_count) < PARAMETER_SIZE) << 4)
            | (u8::from(s.result_ready) << 5)
            | (u8::from(self.transferring()) << 6)
            | (u8::from(s.busy) << 7)
    }

    /// The level of the interrupt request to the board: a flag is set and
    /// its mask bit is set.
    #[must_use]
    pub const fn interrupt(&self) -> bool {
        self.s.flags & self.s.mask != 0
    }

    /// The four volumes in effect: left to left, left to right, right to
    /// right, right to left.
    #[must_use]
    pub const fn volume(&self) -> [u8; 4] {
        self.s.volume
    }

    /// True while compressed audio is muted by ADPCTL.
    #[must_use]
    pub const fn adpcm_muted(&self) -> bool {
        self.s.adpcm_mute
    }

    /// The request register as written (SMEN, BFWR, BFRD).
    #[must_use]
    pub const fn request(&self) -> u8 {
        self.s.request
    }

    /// Sets status bit 2.
    pub const fn set_adpcm_busy(&mut self, busy: bool) {
        self.s.adpcm_busy = busy;
    }

    /// Status bit 6, which is also the request to the DMA channel: bytes of
    /// the sector are left.
    #[must_use]
    pub const fn transferring(&self) -> bool {
        self.s.open && self.s.position < self.s.length
    }

    /// The slot for the next sector from the disc.
    pub(crate) const fn incoming(&self) -> u8 {
        self.s.slot ^ 1
    }

    /// Announces `length` bytes in that slot. An older sector that was not
    /// taken is lost.
    pub(crate) const fn offer(&mut self, length: u16) {
        self.s.offered = length;
    }

    /// Forgets the sector that waits.
    pub(crate) const fn withdraw(&mut self) {
        self.s.offered = 0;
    }

    /// The request register (note 26).
    const fn write_request(&mut self, value: u8) {
        self.s.request = value & REQUEST_BITS;
        if value & READ_DATA == 0 {
            self.s.open = false;
        } else if !self.transferring() {
            if self.s.offered != 0 {
                self.s.slot ^= 1;
                self.s.length = self.s.offered;
                self.s.offered = 0;
            }
            self.s.open = true;
            self.s.position = 0;
        }
    }

    /// The next byte of the sector (note 26).
    pub fn read_data(&mut self, memory: &SectorMemory) -> u8 {
        let s = &mut self.s;
        if !s.open || s.length == 0 {
            return 0;
        }
        if s.position < s.length {
            s.position += 1;
            memory.data(s.slot, s.position - 1)
        } else {
            let back = if s.length == USER_DATA { 8 } else { 4 };
            memory.data(s.slot, s.length.saturating_sub(back))
        }
    }

    /// A read of one of the four addresses. `port` is the address offset.
    pub fn read(&mut self, port: u8, memory: &SectorMemory) -> u8 {
        match port & 3 {
            0 => self.status(),
            1 => self.pop_result(),
            2 => self.read_data(memory),
            _ => {
                let low = if self.s.bank & 1 == 0 {
                    self.s.mask
                } else {
                    self.s.flags
                };
                low | FLAG_ONES
            }
        }
    }

    /// A write to one of the four addresses. `port` is the address
    /// offset. Writes to WRDATA and CI are dropped: the sound map path is
    /// not written.
    pub fn write(&mut self, port: u8, value: u8) {
        match (port & 3, self.s.bank) {
            (0, _) => self.s.bank = value & 3,
            (1, 0) => {
                self.s.command = value;
                self.s.command_waiting = true;
                self.s.busy = true;
            }
            (2, 0) => self.push_parameter(value),
            (3, 0) => self.write_request(value),
            (2, 1) => self.s.mask = value & FLAG_BITS,
            (3, 1) => {
                let pending = self.s.flags & TYPE_BITS != 0;
                self.s.flags &= !(value & FLAG_BITS);
                if pending && self.s.flags & TYPE_BITS == 0 {
                    // Note 3: the acknowledge drains the queue.
                    self.s.result_ready = false;
                }
                if value & (1 << 6) != 0 {
                    self.s.parameter_count = 0;
                }
            }
            (2, 2) => self.s.volume_written[0] = value,
            (3, 2) => self.s.volume_written[1] = value,
            (1, 3) => self.s.volume_written[2] = value,
            (2, 3) => self.s.volume_written[3] = value,
            (3, 3) => {
                self.s.adpcm_mute = value & 1 != 0;
                if value & (1 << 5) != 0 {
                    self.s.volume = self.s.volume_written;
                }
            }
            _ => {}
        }
    }

    /// Takes the written command and its parameters, and empties the
    /// parameter queue. Returns `None` while a response is pending (note 5).
    /// The interface stays busy until [`Cdc::respond`].
    pub fn take_command(&mut self) -> Option<Request> {
        if self.pending() {
            return None;
        }
        let request = self.waiting_command()?;
        self.s.command_waiting = false;
        self.s.parameter_count = 0;
        Some(request)
    }

    /// Delivers a response: replaces the result queue with `bytes`, sets
    /// the response type in the flags and ends the busy state. Bytes past
    /// the queue size are dropped. The caller delivers one response at a
    /// time and waits for [`Cdc::pending`] to clear (note 2).
    pub fn respond(&mut self, interrupt: Interrupt, bytes: &[u8]) {
        let count = bytes.len().min(RESULT_SIZE);
        self.s.result = [0; RESULT_SIZE];
        self.s.result[..count].copy_from_slice(&bytes[..count]);
        self.s.result_count = count as u8;
        self.s.result_read = 0;
        self.s.result_ready = count != 0;
        self.s.flags = (self.s.flags & !TYPE_BITS) | interrupt as u8;
        self.s.busy = self.s.command_waiting;
    }

    /// Ends the busy state of a command that gets no response.
    pub const fn release(&mut self) {
        self.s.busy = self.s.command_waiting;
    }

    /// True until the program clears the response type.
    #[must_use]
    pub const fn pending(&self) -> bool {
        self.s.flags & TYPE_BITS != 0
    }

    fn push_parameter(&mut self, value: u8) {
        if let Some(slot) = self
            .s
            .parameters
            .get_mut(usize::from(self.s.parameter_count))
        {
            *slot = value;
            self.s.parameter_count += 1;
        }
    }

    /// Note 3. The queue position runs through all sixteen bytes; the
    /// available flag follows the response length.
    fn pop_result(&mut self) -> u8 {
        let index = usize::from(self.s.result_read) % RESULT_SIZE;
        let value = self.s.result.as_slice()[index];
        self.s.result_read = ((index + 1) % RESULT_SIZE) as u8;
        if self.s.result_read >= self.s.result_count {
            self.s.result_ready = false;
        }
        value
    }
}
