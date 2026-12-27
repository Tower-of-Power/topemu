// SPDX-License-Identifier: MPL-2.0
//! # Intel 8259A programmable interrupt controller
//!
//! ## Used in
//!
//! Fujitsu FM Towns Marty. This crate has yet to be wired into a machine.
//!
//! ## Overview
//!
//! Eight active-high request inputs feed a mask and priority resolver.
//! The controller signals the CPU through INT and supplies a vector in
//! response to interrupt acknowledge (INTA). The model advances on input,
//! register, and acknowledge events supplied by the caller. \[1] pp. 2, 7, 9.
//!
//! ## Register map
//!
//! ```text
//! A0  Read                   Write
//! 0   IRR or ISR             ICW1 if D4=1, else OCW3 if D3=1, else OCW2
//! 1   IMR                    ICW2, ICW3, ICW4 in sequence, then OCW1 (IMR)
//! *   Poll response if armed (D7=valid, D2..0=line)
//!
//! Word  D7     D6    D5   D4  D3    D2    D1    D0
//! ICW1  A7     A6    A5   1   LTIM  ADI   SNGL  IC4
//! ICW2  <----- vector base ----->  <--- ignored -->
//! ICW3  master: slave bitmap, slave: ID in D2..0
//! ICW4  0      0     0    SFNM BUF  M/S   AEOI  8086
//! OCW1  <--------------- one mask bit per input -->
//! OCW2  R      SL    EOI  0   0     <--- line ---->
//! OCW3  0      ESMM  SMM  0   1     P     RR    RIS
//! ```
//!
//! ## Behaviour and quirks
//!
//! 1. ICW1 restarts initialization. ICW2 is mandatory, ICW3 is skipped for
//!    SNGL, and ICW4 is skipped if IC4 is clear. ICW1 clears the edge
//!    detector and IMR, puts IR7 last and resets the slave address to 7.
//!    It also disables special masking and selects IRR reads. With IC4
//!    clear all ICW4 modes default to zero. \[1] pp. 9–13. See inferred
//!    initialization details below.
//! 2. In edge mode a rising edge sets the request, which must be held
//!    through the start of INTA. Acknowledgment consumes that edge. In
//!    level mode the input itself supplies the request, including after
//!    acknowledgment while still high. A mask bit prevents selection
//!    without hiding the request from IRR. \[1] pp. 16–18.
//! 3. Priority starts at IR0 and wraps after IR7. A request must outrank the
//!    highest blocking ISR bit. A specific EOI clears the named ISR bit
//!    and a nonspecific EOI clears the highest eligible ISR bit. The
//!    rotating forms also put that line last. Set Priority changes the
//!    bottom line alone. The other OCW2 commands enable/disable rotation
//!    on AEOI or do nothing (SL alone). \[1] Fig. 8 and pp. 15–16.
//!    With an empty ISR, rotation on nonspecific EOI does nothing (inferred).
//! 4. In special mask mode a masked ISR bit neither blocks service nor
//!    participates in nonspecific EOI. ESMM gates changes to this mode.
//!    RR selects whether RIS updates the persistent IRR/ISR read selector.
//!    The IMR is normally read directly at A0=1. \[1] pp. 15–17.
//!    Unmasked ISR bits still block lower priorities (inferred).
//! 5. Poll freezes selection from the OCW3 write until the next read. The
//!    read consumes the selected request and sets its ISR bit when valid.
//!    An empty poll has bit 7 clear. INT still operates during polling.
//!    \[1] pp. 16–17. The sheet leaves the other bits open: 5-3 read as ones,
//!    6 as zero, and an empty poll names line 7, `single-source (FMT)` \[2].
//!    See inferred poll details below.
//! 6. The 8086 sequence resolves and enters service at the first INTA
//!    pulse, then supplies (ICW2 & F8h) OR the line number on the second.
//!    A request that arrives between the pulses waits, and does not change
//!    the vector. AEOI ends service at the second pulse and can rotate
//!    priority. Without an eligible request at the first pulse, the sequence
//!    signals IR7 on the vector and cascade lines without entering service. The MCS-80/85 sequence
//!    (CALL opcode and address over three pulses) is outside this model.
//!    \[1] pp. 7–10, 15, 18.
//! 7. A cascade master uses ICW3 as a bitmap and delegates the vector on
//!    a marked line. A slave matches its ICW3 ID against the cascade
//!    selection, which the master drives from the end of the first pulse.
//!    Buffered mode takes the role from ICW4 M/S, otherwise
//!    the role comes from SP. The master's SFNM allows a repeat on an
//!    in-service cascade line if no higher ISR bit blocks it, with the
//!    slave resolving its own priorities. Software ends slave service
//!    first and, with SFNM, ends master service once the slave ISR is
//!    empty. AEOI is supported on slaves as on parts dated 1985 and later.
//!    \[1] pp. 10–12, 15, 18–19.
//!
//! ## Known unknowns
//!
//! - Initialization (inferred, \[1] pp. 9–13, Fig. 9): before ICW1 the
//!   controller is idle. During initialization INT is suppressed and OCW
//!   writes on A0=0 are ignored. ICW1 clears ISR, a pending poll, and
//!   AEOI rotation. Pin levels and the previous ICW4 bits are retained
//!   until replaced, except ICW4 is cleared immediately when skipped.
//!   Input transitions after ICW1 can be pending when the sequence ends.
//! - Poll (inferred, \[1] pp. 16–17): polling leaves the status selector in place unless RR updates it, and AEOI
//!   applies to INTA pulses only. The precise visibility of pin changes
//!   during freeze is unspecified. INT follows live resolution, poll
//!   returns the frozen selection, and a fresh edge after the poll write
//!   survives the poll read if INTA has not served it. An OCW3 with P=0
//!   leaves a poll pending. INTA can proceed while a poll is armed.
//!   If INTA takes the frozen selection, the poll resolves again at read.
//! - Priority combinations (inferred, \[1] pp. 15–16): unmasked ISR bits
//!   keep blocking lower priorities in special mask mode. A rotating
//!   nonspecific EOI with no eligible ISR bit leaves priority in place.
//! - INTA timing (\[1] p. 7): the interval for INT to reassert is
//!   unspecified. INT falls with the first pulse here and rises again as
//!   soon as another request qualifies, which with AEOI can be at the
//!   second pulse (inferred). A slave takes its own request into service at
//!   the first pulse too, although the master selects it only at the end of
//!   that pulse (inferred). A second pulse without a first one supplies
//!   nothing, and ICW1 between the pulses cancels the first (inferred).
//!   The buffered enable pin and bus timing are outside this interface.
//!
//! ## References
//!
//! - \[1] Intel, *8259A Programmable Interrupt Controller*, 231468-003,
//!   December 1988, pp. 2, 7–19. [Datasheet archive, University of Texas
//!   at Austin](https://www.cs.utexas.edu/~dahlin/Classes/439/ref/hardware/8259A.pdf).
//! - \[2] `fmtowns-tests`, commit `248c37a0`: `disc5-pass-fail/c44_drive.c`,
//!   poll word of the controller in a Marty 2, `3Fh` when empty and `BEh` for
//!   line 6.
#![no_std]
#![forbid(unsafe_code)]
#![deny(clippy::float_arithmetic)]

use top_state::{pod_enum, pod_struct};

#[cfg(test)]
mod tests;

const LINE_MASK: u8 = 7;
const NO_LINE: u8 = 8;
const VECTOR_MASK: u8 = !LINE_MASK;

const ICW1_START: u8 = 0x10;
const ICW1_LEVEL: u8 = 0x08;
const ICW1_SINGLE: u8 = 0x02;
const ICW1_NEEDS_ICW4: u8 = 0x01;
const ICW1_MODE_BITS: u8 = ICW1_LEVEL | ICW1_SINGLE | ICW1_NEEDS_ICW4;

const ICW4_SFNM: u8 = 0x10;
const ICW4_BUFFERED: u8 = 0x08;
const ICW4_MASTER: u8 = 0x04;
const ICW4_AEOI: u8 = 0x02;
const ICW4_8086: u8 = 0x01;
const ICW4_MODE_BITS: u8 = ICW4_SFNM | ICW4_BUFFERED | ICW4_MASTER | ICW4_AEOI | ICW4_8086;

const OCW2_ROTATE: u8 = 0x80;
const OCW2_SPECIFIC: u8 = 0x40;
const OCW2_EOI: u8 = 0x20;

const OCW3_SELECT: u8 = 0x08;
const OCW3_ENABLE_SMM: u8 = 0x40;
const OCW3_SMM: u8 = 0x20;
const OCW3_POLL: u8 = 0x04;
const OCW3_SELECT_READ: u8 = 0x02;
const OCW3_READ_ISR: u8 = 0x01;
const POLL_VALID: u8 = 0x80;
/// Bits 5-3 of a poll response, which the sheet leaves open (quirk 5).
const POLL_OPEN: u8 = 0x38;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Init {
    AwaitIcw1 = 0,
    Icw2 = 1,
    Icw3 = 2,
    Icw4 = 3,
    Ready = 4,
}

pod_enum!(Init: u8 { AwaitIcw1 = 0, Icw2 = 1, Icw3 = 2, Icw4 = 3, Ready = 4 });

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum StatusRead {
    Irr = 0,
    Isr = 1,
}

pod_enum!(StatusRead: u8 { Irr = 0, Isr = 1 });

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Poll {
    Idle = 0,
    Frozen = 1,
    Reselect = 2,
}

pod_enum!(Poll: u8 { Idle = 0, Frozen = 1, Reselect = 2 });

/// What the first INTA pulse left for the second one (quirk 6).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Inta {
    /// No first pulse is waiting for its second.
    Idle = 0,
    /// No request was eligible: IR7 is signalled without service.
    Default = 1,
    /// `inta_line` entered service.
    Served = 2,
}

pod_enum!(Inta: u8 { Idle = 0, Default = 1, Served = 2 });

/// Board wiring of SP when ICW4 selects non-buffered operation (quirk 7).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    /// SP high.
    Master = 0,
    /// SP low.
    Slave = 1,
}

pod_enum!(Role: u8 { Master = 0, Slave = 1 });

/// Answer to the second INTA pulse (quirks 6–7).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Acknowledge {
    /// Interrupt vector byte supplied by this controller.
    Vector(u8),
    /// The addressed slave supplies the vector byte.
    Slave(u8),
    /// No first pulse came before this one.
    NotStarted,
    /// The controller has yet to complete initialization.
    Initializing,
    /// The controller is programmed for the MCS-80/85 sequence.
    Mcs80Mode,
}

/// Registers and priority resolution independent of the current read selector.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PicSnapshot {
    pub initialized: bool,
    pub vector_base: u8,
    pub levels: u8,
    pub irr: u8,
    pub imr: u8,
    pub isr: u8,
    pub lowest_priority: u8,
    /// Input currently driving INT, if any.
    pub request: Option<u8>,
    /// Pending poll response, including an empty poll.
    pub poll: Option<u8>,
    /// Line frozen between INTA pulses, including default IR7.
    pub acknowledge: Option<u8>,
    pub spurious: bool,
}

/// Programmable state and input pins of one Intel 8259A.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct I8259 {
    sp: Role,
    init: Init,
    icw1: u8,
    vector_base: u8,
    icw3: u8,
    icw4: u8,
    levels: u8,
    edges: u8,
    isr: u8,
    imr: u8,
    lowest: u8,
    rotate_aeoi: bool,
    special_mask: bool,
    status: StatusRead,
    poll: Poll,
    poll_line: u8,
    poll_new_edges: u8,
    inta: Inta,
    inta_line: u8,
}

pod_struct!(I8259 {
    1 => sp: Role,
    2 => init: Init,
    3 => icw1: u8,
    4 => vector_base: u8,
    5 => icw3: u8,
    6 => icw4: u8,
    7 => levels: u8,
    8 => edges: u8,
    9 => isr: u8,
    10 => imr: u8,
    11 => lowest: u8,
    12 => rotate_aeoi: bool,
    13 => special_mask: bool,
    14 => status: StatusRead,
    15 => poll: Poll,
    16 => poll_line: u8,
    17 => poll_new_edges: u8,
    18 => inta: Inta,
    19 => inta_line: u8,
});

impl I8259 {
    /// Checks the scalar state before a machine installs it from a snapshot.
    #[must_use]
    pub fn valid(&self) -> bool {
        let reset_slave_id = self.icw3 == LINE_MASK;
        if self.icw1 & !ICW1_MODE_BITS != 0
            || self.icw4 & !ICW4_MODE_BITS != 0
            || (self.icw1 & ICW1_NEEDS_ICW4 == 0 && self.icw4 != 0)
            || (self.icw1 & ICW1_SINGLE != 0 && !reset_slave_id)
            || self.vector_base & LINE_MASK != 0
            || self.lowest > LINE_MASK
            || self.poll_line > NO_LINE
            || self.edges & !self.levels != 0
            || self.poll_new_edges & !self.edges != 0
            || (self.poll != Poll::Frozen
                && (self.poll_line != NO_LINE || self.poll_new_edges != 0))
            || !self.inta_valid()
        {
            return false;
        }
        let commands_idle = self.imr == 0
            && self.isr == 0
            && self.lowest == LINE_MASK
            && !self.rotate_aeoi
            && !self.special_mask
            && self.status == StatusRead::Irr
            && self.poll == Poll::Idle
            && self.inta == Inta::Idle;
        match self.init {
            Init::AwaitIcw1 => {
                commands_idle && self.vector_base == 0 && self.icw1 == 0 && reset_slave_id
            }
            Init::Icw2 => commands_idle && reset_slave_id,
            Init::Icw3 => commands_idle && self.icw1 & ICW1_SINGLE == 0 && reset_slave_id,
            Init::Icw4 => commands_idle && self.icw1 & ICW1_NEEDS_ICW4 != 0,
            Init::Ready => true,
        }
    }

    fn inta_valid(&self) -> bool {
        match self.inta {
            Inta::Idle => self.inta_line == NO_LINE,
            Inta::Default => self.inta_line == LINE_MASK && self.icw4 & ICW4_8086 != 0,
            Inta::Served => self.inta_line <= LINE_MASK && self.icw4 & ICW4_8086 != 0,
        }
    }

    /// Creates a controller awaiting ICW1 with the given board strap.
    #[must_use]
    pub const fn new(sp: Role) -> Self {
        Self {
            sp,
            init: Init::AwaitIcw1,
            icw1: 0,
            vector_base: 0,
            icw3: LINE_MASK,
            icw4: 0,
            levels: 0,
            edges: 0,
            isr: 0,
            imr: 0,
            lowest: LINE_MASK,
            rotate_aeoi: false,
            special_mask: false,
            status: StatusRead::Irr,
            poll: Poll::Idle,
            poll_line: NO_LINE,
            poll_new_edges: 0,
            inta: Inta::Idle,
            inta_line: NO_LINE,
        }
    }

    /// Drives one IR input. Line indices outside 0–7 are ignored (quirk 2).
    pub fn set_line(&mut self, line: u8, high: bool) {
        let bit = 1_u8.checked_shl(u32::from(line)).unwrap_or(0);
        if high {
            let rising = bit & !self.levels;
            self.edges |= rising;
            if self.poll == Poll::Frozen {
                self.poll_new_edges |= rising;
            }
            self.levels |= bit;
        } else {
            self.levels &= !bit;
            self.edges &= !bit;
            self.poll_new_edges &= !bit;
        }
    }

    /// Reads the selected register or consumes one pending poll (quirks 4–5).
    pub fn read(&mut self, a0: bool) -> u8 {
        let value = self.peek(a0);
        if self.poll != Poll::Idle {
            if value & POLL_VALID != 0 {
                self.enter_service(value & LINE_MASK);
                self.edges |= self.poll_new_edges;
            }
            self.clear_poll();
        }
        value
    }

    /// Returns the next read value without changing the PIC (quirks 4–5).
    #[must_use]
    pub fn peek(&self, a0: bool) -> u8 {
        let line = match self.poll {
            Poll::Idle if a0 => return self.imr,
            Poll::Idle => {
                return match self.status {
                    StatusRead::Irr => self.irr(),
                    StatusRead::Isr => self.isr,
                };
            }
            Poll::Frozen => (self.poll_line != NO_LINE).then_some(self.poll_line),
            Poll::Reselect => self.request(),
        };
        POLL_OPEN | line.map_or(LINE_MASK, |line| POLL_VALID | line)
    }

    /// Writes a command or initialization byte selected by A0 (quirks 1, 3–5).
    pub fn write(&mut self, a0: bool, value: u8) {
        if a0 {
            self.write_data(value);
        } else if value & ICW1_START != 0 {
            self.start_initialization(value);
        } else if self.init == Init::Ready {
            if value & OCW3_SELECT == 0 {
                self.write_ocw2(value);
            } else {
                self.write_ocw3(value);
            }
        }
    }

    /// Whether the next read answers a poll command (quirk 5).
    #[must_use]
    pub fn poll_pending(&self) -> bool {
        self.poll != Poll::Idle
    }

    /// Inspect the inputs and both stages of service without acknowledging.
    #[must_use]
    pub fn snapshot(&self) -> PicSnapshot {
        PicSnapshot {
            initialized: self.init == Init::Ready,
            vector_base: self.vector_base,
            levels: self.levels,
            irr: self.irr(),
            imr: self.imr,
            isr: self.isr,
            lowest_priority: self.lowest,
            request: self.request(),
            poll: self.poll_pending().then(|| self.peek(false)),
            acknowledge: (self.inta != Inta::Idle).then_some(self.inta_line),
            spurious: self.inta == Inta::Default,
        }
    }

    /// Reports the current active-high interrupt output (quirks 2–5, 7).
    #[must_use]
    pub fn int_output(&self) -> bool {
        self.request().is_some()
    }

    /// First INTA pulse, for a master or an already selected slave: freezes
    /// the request and takes it into service (quirk 6). Returns the slave that
    /// the cascade lines select for the second pulse, if any (quirk 7).
    ///
    /// INT can fall here and rise again at [`Self::second_pulse`], so a board
    /// that wires it to another chip drives [`Self::int_output`] there after
    /// each of the two.
    pub fn first_pulse(&mut self) -> Option<u8> {
        if self.init != Init::Ready || self.icw4 & ICW4_8086 == 0 {
            return None;
        }
        if let Some(line) = self.request() {
            self.enter_service(line);
            if self.poll == Poll::Frozen && self.poll_line == line {
                self.poll = Poll::Reselect;
                self.poll_line = NO_LINE;
                self.poll_new_edges = 0;
            } else {
                self.poll_new_edges &= !(1 << line);
            }
            self.inta = Inta::Served;
            self.inta_line = line;
        } else {
            self.inta = Inta::Default;
            self.inta_line = LINE_MASK;
        }
        (self.slave_inputs() & (1 << self.inta_line) != 0).then_some(self.inta_line)
    }

    /// Second INTA pulse: supplies the vector of the request that
    /// [`Self::first_pulse`] froze and does the automatic end of interrupt
    /// (quirk 6).
    pub fn second_pulse(&mut self) -> Acknowledge {
        if self.init != Init::Ready {
            return Acknowledge::Initializing;
        }
        if self.icw4 & ICW4_8086 == 0 {
            return Acknowledge::Mcs80Mode;
        }
        let line = self.inta_line;
        match self.inta {
            Inta::Idle => return Acknowledge::NotStarted,
            Inta::Default => {}
            Inta::Served => {
                if self.icw4 & ICW4_AEOI != 0 {
                    self.end_service(line, self.rotate_aeoi);
                }
            }
        }
        self.clear_inta();
        if self.slave_inputs() & (1 << line) != 0 {
            Acknowledge::Slave(line)
        } else {
            Acknowledge::Vector(self.vector_base | line)
        }
    }

    /// Whether this chip is the slave with the given ID on the cascade lines
    /// (quirk 7).
    #[must_use]
    pub fn selected_by(&self, id: u8) -> bool {
        self.role() == Role::Slave && self.icw1 & ICW1_SINGLE == 0 && self.icw3 & LINE_MASK == id
    }

    fn start_initialization(&mut self, value: u8) {
        self.init = Init::Icw2;
        self.icw1 = value & ICW1_MODE_BITS;
        self.edges = 0;
        self.isr = 0;
        self.imr = 0;
        self.lowest = LINE_MASK;
        self.icw3 = LINE_MASK;
        self.special_mask = false;
        self.rotate_aeoi = false;
        self.status = StatusRead::Irr;
        self.clear_poll();
        self.clear_inta();
        if value & ICW1_NEEDS_ICW4 == 0 {
            self.icw4 = 0;
        }
    }

    fn clear_poll(&mut self) {
        self.poll = Poll::Idle;
        self.poll_line = NO_LINE;
        self.poll_new_edges = 0;
    }

    fn clear_inta(&mut self) {
        self.inta = Inta::Idle;
        self.inta_line = NO_LINE;
    }

    fn write_data(&mut self, value: u8) {
        match self.init {
            Init::AwaitIcw1 => (),
            Init::Icw2 => {
                self.vector_base = value & VECTOR_MASK;
                self.init = if self.icw1 & ICW1_SINGLE == 0 {
                    Init::Icw3
                } else {
                    self.after_icw3()
                };
            }
            Init::Icw3 => {
                self.icw3 = value;
                self.init = self.after_icw3();
            }
            Init::Icw4 => {
                self.icw4 = value & ICW4_MODE_BITS;
                self.init = Init::Ready;
            }
            Init::Ready => self.imr = value,
        }
    }

    fn after_icw3(&self) -> Init {
        if self.icw1 & ICW1_NEEDS_ICW4 != 0 {
            Init::Icw4
        } else {
            Init::Ready
        }
    }

    fn write_ocw2(&mut self, value: u8) {
        let rotate = value & OCW2_ROTATE != 0;
        let specific = value & OCW2_SPECIFIC != 0;
        let line = value & LINE_MASK;
        let eoi = value & OCW2_EOI != 0;
        match (eoi, specific, rotate) {
            (false, false, rotate) => self.rotate_aeoi = rotate,
            (false, true, false) => (),
            (false, true, true) => self.lowest = line,
            (true, true, rotate) => self.end_service(line, rotate),
            (true, false, rotate) => {
                if let Some(active) = self.highest(self.blocking_isr()) {
                    self.end_service(active, rotate);
                }
            }
        }
    }

    fn write_ocw3(&mut self, value: u8) {
        if value & OCW3_ENABLE_SMM != 0 {
            self.special_mask = value & OCW3_SMM != 0;
        }
        if value & OCW3_SELECT_READ != 0 {
            self.status = if value & OCW3_READ_ISR == 0 {
                StatusRead::Irr
            } else {
                StatusRead::Isr
            };
        }
        if value & OCW3_POLL != 0 {
            self.poll_line = self.request().unwrap_or(NO_LINE);
            self.poll = Poll::Frozen;
            self.poll_new_edges = 0;
        }
    }

    fn irr(&self) -> u8 {
        if self.icw1 & ICW1_LEVEL != 0 {
            self.levels
        } else {
            self.edges
        }
    }

    fn role(&self) -> Role {
        if self.icw4 & ICW4_BUFFERED == 0 {
            self.sp
        } else if self.icw4 & ICW4_MASTER != 0 {
            Role::Master
        } else {
            Role::Slave
        }
    }

    fn slave_inputs(&self) -> u8 {
        if self.icw1 & ICW1_SINGLE == 0 && self.role() == Role::Master {
            self.icw3
        } else {
            0
        }
    }

    fn request(&self) -> Option<u8> {
        if self.init != Init::Ready {
            return None;
        }
        let line = self.highest(self.irr() & !self.imr)?;
        let mut blocking = self.blocking_isr();
        if self.icw4 & ICW4_SFNM != 0 {
            blocking &= !(self.slave_inputs() & (1 << line));
        }
        match self.highest(blocking) {
            Some(active) if self.rank(active) <= self.rank(line) => None,
            Some(_) | None => Some(line),
        }
    }

    fn blocking_isr(&self) -> u8 {
        if self.special_mask {
            self.isr & !self.imr
        } else {
            self.isr
        }
    }

    fn highest(&self, bits: u8) -> Option<u8> {
        let first = (self.lowest + 1) & LINE_MASK;
        (0..=LINE_MASK)
            .map(|offset| (first + offset) & LINE_MASK)
            .find(|&line| bits & (1 << line) != 0)
    }

    fn rank(&self, line: u8) -> u8 {
        line.wrapping_sub(self.lowest + 1) & LINE_MASK
    }

    fn enter_service(&mut self, line: u8) {
        let bit = 1 << line;
        self.edges &= !bit;
        self.isr |= bit;
    }

    fn end_service(&mut self, line: u8, rotate: bool) {
        self.isr &= !(1 << line);
        if rotate {
            self.lowest = line;
        }
    }
}

/// First INTA pulse on a master and one slave (quirks 6–7).
/// `input` is the master input that the board wires to the slave's INT; the
/// programmed cascade line can differ from it. A selected slave takes its own
/// request into service, and that input follows its INT down. The board drives
/// it when the slave's INT changes at other times, also between the pulses.
///
/// A master without a request still signals IR7 on the cascade lines
/// (quirk 6), so a slave with that ID acknowledges its own request.
pub fn first_cascade_pulse(master: &mut I8259, slave: &mut I8259, input: u8) {
    let selection = master.first_pulse();
    if selection.is_some_and(|id| slave.selected_by(id)) {
        slave.first_pulse();
        master.set_line(input, slave.int_output());
    }
}

/// Second INTA pulse on a master and one slave (quirks 6–7): the vector, and
/// the automatic end of interrupt of each chip that is programmed for it.
/// `input` then gets the slave's INT, which can rise here for a request that
/// waited. A selection that the slave cannot answer is returned as-is.
///
/// The slave sees the pulse whatever the master answers, so a service that it
/// began at the first pulse always ends as programmed.
pub fn second_cascade_pulse(master: &mut I8259, slave: &mut I8259, input: u8) -> Acknowledge {
    let answer = master.second_pulse();
    let slave_answer = slave.second_pulse();
    master.set_line(input, slave.int_output());
    match answer {
        Acknowledge::Slave(id) if slave.selected_by(id) => slave_answer,
        _ => answer,
    }
}
