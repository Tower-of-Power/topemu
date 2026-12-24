// SPDX-License-Identifier: MPL-2.0
//! SH7750 direct memory access controller (DMAC): four channels.
//!
//! # Overview
//!
//! **Official · \[2] chapter 14; high unless stated.** Each channel moves
//! DMATCR units of 1, 2, 4, 8 or 32 bytes from SAR to DAR. A unit needs an
//! enabled channel and a request, which comes from the controller itself
//! (auto-request), an external device or an on-chip module.
//!
//! The owner moves the data and charges the time. It calls [`Dmac::start`] to
//! get the next [`Unit`], does the bus cycles, then calls [`Dmac::finish`],
//! which steps the registers. Between two units a channel of higher priority
//! can take over, in either bus mode.
//!
//! # Register map
//!
//! | Register | Bits | Meaning |
//! |---|---|---|
//! | SARn, DARn | 31:0 | next source and destination address |
//! | DMATCRn | 23:0 | units left; 0 is 2^24 |
//! | CHCRn | 31:24 | PCMCIA space attributes, stored only |
//! | | 19 | DS: request on the falling edge (1) or low level (0) |
//! | | 18:16 | RL, AM, AL: acknowledge pins, stored only; RL and AL are absent in channels 2 and 3 |
//! | | 15:14, 13:12 | DM, SM: address fixed (0), up (1), down (2) |
//! | | 11:8 | RS: request source, below |
//! | | 7 | TM: burst (1) or cycle steal (0) |
//! | | 6:4 | TS: 8, 1, 2, 4, 32 bytes |
//! | | 2, 1, 0 | IE, TE, DE: interrupt enable, transfer end, channel enable |
//! | DMAOR | 15 | DDT: on-demand mode |
//! | | 9:8 | PR: priority 0123, 0231, 2013, round robin |
//! | | 2, 1, 0 | AE address error, NMIF, DME master enable |
//!
//! | RS | Request | Transfer |
//! |---|---|---|
//! | 0 | external | memory to memory |
//! | 2, 3 | external | memory to device, device to memory: one address |
//! | 4, 5, 6 | auto | memory to memory, to a module, from a module |
//! | 8, 9 | SCI transmit, receive | to, from its data register |
//! | 10, 11 | SCIF transmit, receive | to, from its data register |
//! | 12, 13, 14 | TMU2 input capture | as 4, 5, 6 |
//!
//! # Behaviour and quirks
//!
//! 1. **Enable.** A channel runs while DE and DME are set and TE, AE and NMIF
//!    are clear. A request made before that is held.
//! 2. **Flags** (TE, AE, NMIF) clear only when zero is written after the
//!    program has read them as one, so a blind write of CHCR leaves TE set.
//!    [`Dmac::read`] is the program's read; [`Dmac::peek`] has no effect.
//! 3. **End.** The last unit sets TE, and the DMTE interrupt stays requested
//!    while TE and IE are both set. Clearing DE or DME stops a channel after
//!    the current unit and does not set TE.
//! 4. **Address errors** stop every channel, set AE and request DMAE. They are
//!    an address that is not a multiple of the unit size, an external address
//!    in area 7, and a module address that does not exist; the last one is the
//!    owner's to report ([`Dmac::address_error`]). The check runs when a write
//!    leaves a channel enabled.
//! 5. **NMI.** Every NMI edge sets NMIF, also while no channel runs. AE and
//!    NMIF drop the held requests and refuse new ones.
//! 6. **Request life.** An edge or an on-demand request pays for one unit; in
//!    burst mode with DS set it pays for the whole transfer. A module request
//!    pays for one unit in cycle steal mode and for the transfer in burst mode.
//! 7. **Round robin.** The channel that moved a unit gets the lowest priority
//!    and the ones above it move with it. With no request left the order
//!    returns to 0123.
//! 8. **On-demand mode.** The external device names the channel:
//!    [`Dmac::demand`] for a bare request, [`Dmac::demand_format`] for the
//!    64-bit request format on the data bus, [`Dmac::demand_again`] for a
//!    repeat. Channels 1 to 3 queue four requests each and drop the fifth;
//!    channel 0 holds one. The console's graphics chip feeds channel 2 this
//!    way (\[3]; medium).
//! 9. **Channel 0 in on-demand mode** gets its registers from the request
//!    format and the program can only read them. The later SH7750S lets the
//!    program write them; that the console part follows the SH7750 is
//!    **medium** (U-5203).
//!
//! # Known unknowns
//!
//! - U-5226: how long the units of channel 2 take in the console.
//! - Prohibited settings: a reserved RS or TS never runs here, and address
//!   mode 3 keeps the address.
//! - The freeze that \[2] warns of when DDT changes during a transfer, or when
//!   a repeat request meets TE in channel 0, is not modelled.
//! - DREQ sampling takes some bus clocks on the chip and none here.
//!
//! # References
//!
//! See the crate root header: \[2] chapter 14, table 19.5.
use top_state::pod_struct;

use crate::exception::Interrupt;
use crate::intc::Intc;
use crate::peripherals::dmac::{
    CHANNEL_STRIDE, CHANNELS, CHCR_AL, CHCR_AM, CHCR_DE, CHCR_DM, CHCR_DS, CHCR_DSA, CHCR_DTC,
    CHCR_IE, CHCR_RL, CHCR_RS, CHCR_SM, CHCR_SSA, CHCR_STC, CHCR_TE, CHCR_TM, CHCR_TS, CHCR0, DAR0,
    DMAOR, DMAOR_AE, DMAOR_DDT, DMAOR_DME, DMAOR_NMIF, DMAOR_PR, DMATCR_MASK, DMATCR0, SAR0,
};

/// Writable bits of CHCR2 and CHCR3, without the flag.
const CHCR_WRITABLE: u32 = CHCR_SSA
    | CHCR_STC
    | CHCR_DSA
    | CHCR_DTC
    | CHCR_DS
    | CHCR_AM
    | CHCR_DM
    | CHCR_SM
    | CHCR_RS
    | CHCR_TM
    | CHCR_TS
    | CHCR_IE
    | CHCR_DE;
/// Bits that only CHCR0 and CHCR1 have.
const CHCR_PINS: u32 = CHCR_RL | CHCR_AL;
const DMAOR_WRITABLE: u32 = DMAOR_DDT | DMAOR_PR | DMAOR_DME;
const DMAOR_FLAGS: u32 = DMAOR_AE | DMAOR_NMIF;
/// On-demand requests that channels 1 to 3 queue.
const QUEUE: u32 = 4;
/// Channel orders of DMAOR.PR 0 to 2.
const FIXED_ORDER: [[usize; CHANNELS]; 3] = [[0, 1, 2, 3], [0, 2, 3, 1], [2, 0, 1, 3]];

/// An on-chip module that can request transfers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Module {
    /// SCI transmit data empty.
    SciTransmit,
    /// SCI receive data full.
    SciReceive,
    /// SCIF transmit data empty.
    ScifTransmit,
    /// SCIF receive data full.
    ScifReceive,
    /// Input capture of timer channel 2.
    Capture,
}

/// What makes a channel move a unit.
#[derive(Clone, Copy, Eq, PartialEq)]
enum Source {
    Auto,
    External,
    Module(Module),
}

/// One end of a transfer.
#[derive(Clone, Copy, Eq, PartialEq)]
enum End {
    /// An address on the external bus.
    Memory,
    /// The register of an on-chip module.
    Register,
    /// The external device, selected by its acknowledge pin.
    Device,
}

/// Meaning of CHCR.RS; `None` for the prohibited values.
const fn resource(chcr: u32) -> Option<(Source, End, End)> {
    use End::{Device, Memory, Register};
    Some(match (chcr & CHCR_RS) >> 8 {
        0 => (Source::External, Memory, Memory),
        2 => (Source::External, Memory, Device),
        3 => (Source::External, Device, Memory),
        4 => (Source::Auto, Memory, Memory),
        5 => (Source::Auto, Memory, Register),
        6 => (Source::Auto, Register, Memory),
        8 => (Source::Module(Module::SciTransmit), Memory, Register),
        9 => (Source::Module(Module::SciReceive), Register, Memory),
        10 => (Source::Module(Module::ScifTransmit), Memory, Register),
        11 => (Source::Module(Module::ScifReceive), Register, Memory),
        12 => (Source::Module(Module::Capture), Memory, Memory),
        13 => (Source::Module(Module::Capture), Memory, Register),
        14 => (Source::Module(Module::Capture), Register, Memory),
        _ => return None,
    })
}

/// Bytes in a unit; `None` for the prohibited sizes.
const fn unit_bytes(chcr: u32) -> Option<u32> {
    Some(match (chcr & CHCR_TS) >> 4 {
        0 => 8,
        1 => 1,
        2 => 2,
        3 => 4,
        4 => 32,
        _ => return None,
    })
}

/// An address after one unit. `mode` is SM or DM.
const fn step(address: u32, mode: u32, bytes: u32) -> u32 {
    match mode & 3 {
        1 => address.wrapping_add(bytes),
        2 => address.wrapping_sub(bytes),
        _ => address,
    }
}

/// One transfer unit for the owner to carry out.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Unit {
    /// Channel, 0 to 3.
    pub channel: usize,
    /// Source address, or `None` when the external device drives the data.
    pub source: Option<u32>,
    /// Destination address, or `None` when the external device takes the data.
    pub destination: Option<u32>,
    /// Size: 1, 2, 4, 8 or 32.
    pub bytes: u32,
    /// Burst mode: the processor does not get the bus before the next unit.
    pub burst: bool,
}

/// One channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Channel {
    sar: u32,
    dar: u32,
    count: u32,
    chcr: u32,
    /// Held external requests.
    requests: u32,
}
pod_struct!(Channel {
    1 => sar: u32,
    2 => dar: u32,
    3 => count: u32,
    4 => chcr: u32,
    5 => requests: u32,
});

impl Channel {
    const fn new() -> Self {
        Self {
            sar: 0,
            dar: 0,
            count: 0,
            chcr: 0,
            requests: 0,
        }
    }

    /// True when an address breaks the rules of quirk 4.
    const fn illegal(&self) -> bool {
        let (Some((_, from, to)), Some(bytes)) = (resource(self.chcr), unit_bytes(self.chcr))
        else {
            return false;
        };
        illegal_address(self.sar, from, bytes) || illegal_address(self.dar, to, bytes)
    }
}

const fn illegal_address(address: u32, end: End, bytes: u32) -> bool {
    match end {
        End::Device => false,
        End::Register => address & (bytes - 1) != 0,
        End::Memory => address & (bytes - 1) != 0 || (address >> 26) & 7 == 7,
    }
}

/// The DMA controller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Dmac {
    channels: [Channel; CHANNELS],
    dmaor: u32,
    /// Requesting modules, one bit per [`Module`].
    modules: u32,
    /// Asserted DREQ pins, one bit each.
    dreq: u32,
    /// Channel of highest priority in round robin mode.
    first: u32,
    /// Channel of the last on-demand request plus one; 0 before any.
    last_demand: u32,
    /// Flags the program has read as one: TE of channel n in bit n, then the
    /// flags of DMAOR in their places above bit 3.
    seen: u32,
}
pod_struct!(Dmac {
    1 => channels: [Channel; CHANNELS],
    2 => dmaor: u32,
    3 => modules: u32,
    4 => dreq: u32,
    5 => first: u32 => 0..4,
    6 => last_demand: u32 => 0..5,
    7 => seen: u32,
});

/// What an address selects.
enum Register {
    Source(usize),
    Destination(usize),
    Count(usize),
    Control(usize),
    Operation,
}

const fn register(address: u32) -> Option<Register> {
    if address == DMAOR {
        return Some(Register::Operation);
    }
    let mut n = 0;
    while n < CHANNELS {
        #[allow(clippy::cast_possible_truncation)]
        let base = n as u32 * CHANNEL_STRIDE;
        if address == SAR0 + base {
            return Some(Register::Source(n));
        }
        if address == DAR0 + base {
            return Some(Register::Destination(n));
        }
        if address == DMATCR0 + base {
            return Some(Register::Count(n));
        }
        if address == CHCR0 + base {
            return Some(Register::Control(n));
        }
        n += 1;
    }
    None
}

impl Dmac {
    /// State after a power-on reset. The addresses and counts are undefined
    /// then; zero is a deterministic choice.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            channels: [Channel::new(); CHANNELS],
            dmaor: 0,
            modules: 0,
            dreq: 0,
            first: 0,
            last_demand: 0,
            seen: 0,
        }
    }

    /// Either kind of reset. Addresses, counts and pins keep their value.
    pub fn reset(&mut self) {
        for channel in &mut self.channels {
            channel.chcr = 0;
        }
        self.dmaor = 0;
        self.first = 0;
        self.last_demand = 0;
        self.seen = 0;
        self.drop_requests();
    }

    /// The value at a P4 address, without the effect of a read; `None` when
    /// there is no register.
    #[must_use]
    pub const fn peek(&self, address: u32) -> Option<u32> {
        Some(match register(address) {
            Some(Register::Source(n)) => self.channels[n].sar,
            Some(Register::Destination(n)) => self.channels[n].dar,
            Some(Register::Count(n)) => self.channels[n].count,
            Some(Register::Control(n)) => self.channels[n].chcr,
            Some(Register::Operation) => self.dmaor,
            None => return None,
        })
    }

    /// The program's read of a register: a flag read as one can be cleared.
    pub const fn read(&mut self, address: u32) -> Option<u32> {
        match register(address) {
            Some(Register::Control(n)) if self.channels[n].chcr & CHCR_TE != 0 => {
                self.seen |= 1 << n;
            }
            Some(Register::Operation) => {
                self.seen |= (self.dmaor & DMAOR_FLAGS) << 4;
            }
            _ => {}
        }
        self.peek(address)
    }

    /// Writes a register at its P4 address. False when there is none.
    pub fn write(&mut self, address: u32, value: u32) -> bool {
        let Some(register) = register(address) else {
            return false;
        };
        let locked = self.on_demand();
        match register {
            Register::Operation => {
                let cleared = (self.seen >> 4) & DMAOR_FLAGS & !value;
                self.dmaor = (value & DMAOR_WRITABLE) | (self.dmaor & DMAOR_FLAGS & !cleared);
                self.seen &= !(cleared << 4);
            }
            Register::Source(0)
            | Register::Destination(0)
            | Register::Count(0)
            | Register::Control(0)
                if locked => {}
            Register::Source(n) => self.channels[n].sar = value,
            Register::Destination(n) => self.channels[n].dar = value,
            Register::Count(n) => self.channels[n].count = value & DMATCR_MASK,
            Register::Control(n) => {
                let pins = if n < 2 { CHCR_PINS } else { 0 };
                let mut flag = self.channels[n].chcr & CHCR_TE;
                if value & CHCR_TE == 0 && self.seen & (1 << n) != 0 {
                    flag = 0;
                    self.seen &= !(1 << n);
                }
                self.channels[n].chcr = (value & (CHCR_WRITABLE | pins)) | flag;
            }
        }
        self.check_addresses();
        true
    }

    const fn on_demand(&self) -> bool {
        self.dmaor & DMAOR_DDT != 0
    }

    const fn halted(&self) -> bool {
        self.dmaor & DMAOR_FLAGS != 0
    }

    const fn enabled(&self, n: usize) -> bool {
        self.dmaor & (DMAOR_DME | DMAOR_FLAGS) == DMAOR_DME
            && self.channels[n].chcr & (CHCR_DE | CHCR_TE) == CHCR_DE
    }

    fn check_addresses(&mut self) {
        if (0..CHANNELS).any(|n| self.enabled(n) && self.channels[n].illegal()) {
            self.address_error();
        }
    }

    fn drop_requests(&mut self) {
        self.modules = 0;
        for channel in &mut self.channels {
            channel.requests = 0;
        }
    }

    /// Reports a DMA cycle to an address where nothing answers. Call it
    /// instead of [`Dmac::finish`]: the registers keep naming that unit.
    pub fn address_error(&mut self) {
        self.dmaor |= DMAOR_AE;
        self.drop_requests();
    }

    /// Reports an NMI edge.
    pub fn nmi(&mut self) {
        self.dmaor |= DMAOR_NMIF;
        self.drop_requests();
    }

    /// Makes or withdraws the request of an on-chip module. The controller
    /// ends a request it has served, so a module that still wants data asks
    /// again after each unit.
    pub const fn set_request(&mut self, module: Module, requests: bool) {
        let bit = 1 << module as u32;
        if !requests {
            self.modules &= !bit;
        } else if !self.halted() {
            self.modules |= bit;
        }
    }

    /// Sets the pin DREQ0 or DREQ1; `low` is asserted. The pins have another
    /// use in on-demand mode and do nothing here then.
    pub const fn set_dreq(&mut self, pin: usize, low: bool) {
        if pin >= 2 {
            return;
        }
        let bit = 1 << pin;
        let falling = low && self.dreq & bit == 0;
        if low {
            self.dreq |= bit;
        } else {
            self.dreq &= !bit;
        }
        let channel = &mut self.channels[pin];
        if falling
            && channel.chcr & (CHCR_DS | CHCR_TE) == CHCR_DS
            && self.dmaor & (DMAOR_DDT | DMAOR_FLAGS) == 0
        {
            channel.requests = 1;
        }
    }

    /// An on-demand request of the external device for a channel. False when
    /// the controller drops it: outside on-demand mode, after an error, after
    /// the end of the transfer or with a full queue.
    pub const fn demand(&mut self, channel: usize) -> bool {
        if !self.on_demand() || channel >= CHANNELS {
            return false;
        }
        #[allow(clippy::cast_possible_truncation)] // Below four.
        let last = channel as u32 + 1;
        self.last_demand = last;
        let room = if channel == 0 { 1 } else { QUEUE };
        let c = &mut self.channels[channel];
        if self.dmaor & DMAOR_FLAGS != 0 || c.chcr & CHCR_TE != 0 || c.requests >= room {
            return false;
        }
        c.requests += 1;
        true
    }

    /// A request that names no channel: it repeats the last one, and does
    /// nothing before the first.
    pub const fn demand_again(&mut self) -> bool {
        self.last_demand != 0 && self.demand(self.last_demand as usize - 1)
    }

    /// The 64-bit request format on the data bus: size 63:61, write 60,
    /// channel 59:58, mode 57:56, count 55:48, address 31:0. Channels 1 to 3
    /// use only the channel field. False when the controller drops it.
    #[allow(clippy::cast_possible_truncation)] // Fields are masked.
    pub fn demand_format(&mut self, format: u64) -> bool {
        if !self.on_demand() {
            return false;
        }
        let size = (format >> 61) as u32;
        let write = (format >> 60) as u32 & 1;
        let id = (format >> 58) as usize & 3;
        let mode = (format >> 56) as u32 & 3;
        if id != 0 {
            return self.demand(id);
        }
        // Size as CHCR.TS. The other sizes are commands, or not allowed.
        let ts = match (size, mode) {
            (5 | 6, 0) => return false,
            (_, 0) => return self.demand(0),
            (0..=2, _) => size + 1,
            (3, _) => 0,
            (4, _) => 4,
            (6, 2) => {
                self.drop_external();
                return true;
            }
            (7, _) => return self.end_channel_0(),
            _ => return false,
        };
        let channel = &mut self.channels[0];
        // Mode 1 is burst by edge, 2 burst by level, 3 cycle steal.
        channel.chcr = (u32::from(mode == 1) * CHCR_DS)
            | (1 << 14)
            | (1 << 12)
            | ((2 | write) << 8)
            | (u32::from(mode != 3) * CHCR_TM)
            | (ts << 4)
            | CHCR_DE;
        self.seen &= !1;
        channel.count = (format >> 48) as u32 & 0xFF;
        if write == 0 {
            channel.sar = format as u32;
        } else {
            channel.dar = format as u32;
        }
        self.check_addresses();
        self.demand(0)
    }

    /// Drops every held external request.
    fn drop_external(&mut self) {
        for channel in &mut self.channels {
            channel.requests = 0;
        }
    }

    /// The end command. A burst by edge cannot be ended midway.
    const fn end_channel_0(&mut self) -> bool {
        let channel = &mut self.channels[0];
        if channel.requests != 0 && channel.chcr & (CHCR_TM | CHCR_DS) == CHCR_TM | CHCR_DS {
            return false;
        }
        channel.chcr &= !CHCR_DE;
        channel.requests = 0;
        true
    }

    /// True when channel `n` can move a unit now.
    fn ready(&self, n: usize) -> bool {
        let channel = &self.channels[n];
        if !self.enabled(n) || unit_bytes(channel.chcr).is_none() {
            return false;
        }
        match resource(channel.chcr) {
            None => false,
            Some((Source::Auto, ..)) => true,
            Some((Source::Module(module), ..)) => self.modules & (1 << module as u32) != 0,
            Some((Source::External, ..)) if self.on_demand() || channel.chcr & CHCR_DS != 0 => {
                channel.requests != 0
            }
            Some((Source::External, ..)) => self.dreq & (1 << n) != 0,
        }
    }

    /// The channel that goes next.
    fn select(&self) -> Option<usize> {
        let order = match (self.dmaor & DMAOR_PR) >> 8 {
            3 => core::array::from_fn(|n| (self.first as usize + n) % CHANNELS),
            fixed => FIXED_ORDER[fixed as usize],
        };
        order.into_iter().find(|&n| self.ready(n))
    }

    /// True when [`Dmac::start`] has a unit to give.
    #[must_use]
    pub fn pending(&self) -> bool {
        self.select().is_some()
    }

    /// Picks the next unit and uses up its request. The caller carries it out
    /// and then calls [`Dmac::finish`] or [`Dmac::address_error`].
    pub fn start(&mut self) -> Option<Unit> {
        let n = self.select()?;
        let channel = &mut self.channels[n];
        let (source, from, to) = resource(channel.chcr)?;
        let bytes = unit_bytes(channel.chcr)?;
        let burst = channel.chcr & CHCR_TM != 0;
        let last = channel.count == 1;
        match source {
            Source::Auto => {}
            Source::Module(module) => {
                if !burst || last {
                    self.modules &= !(1 << module as u32);
                }
            }
            Source::External => {
                if !(burst && channel.chcr & CHCR_DS != 0) || last {
                    channel.requests = channel.requests.saturating_sub(1);
                }
            }
        }
        Some(Unit {
            channel: n,
            source: (from != End::Device).then_some(channel.sar),
            destination: (to != End::Device).then_some(channel.dar),
            bytes,
            burst,
        })
    }

    /// Ends the unit that [`Dmac::start`] gave: steps the addresses and the
    /// count, sets TE after the last one and moves the round robin order.
    pub fn finish(&mut self, unit: Unit) {
        let channel = &mut self.channels[unit.channel];
        if unit.source.is_some() {
            channel.sar = step(channel.sar, channel.chcr >> 12, unit.bytes);
        }
        if unit.destination.is_some() {
            channel.dar = step(channel.dar, channel.chcr >> 14, unit.bytes);
        }
        channel.count = channel.count.wrapping_sub(1) & DMATCR_MASK;
        if channel.count == 0 {
            channel.chcr |= CHCR_TE;
            self.seen &= !(1 << unit.channel);
        }
        #[allow(clippy::cast_possible_truncation)] // Below four.
        let next = (unit.channel as u32 + 1) % CHANNELS as u32;
        self.first = if self.pending() { next } else { 0 };
    }

    /// Drives the five request lines of the interrupt controller.
    pub fn drive(&self, intc: &mut Intc) {
        let ends = [
            Interrupt::Dmte0,
            Interrupt::Dmte1,
            Interrupt::Dmte2,
            Interrupt::Dmte3,
        ];
        for (channel, source) in self.channels.iter().zip(ends) {
            let both = CHCR_TE | CHCR_IE;
            intc.set_source(source, channel.chcr & both == both);
        }
        intc.set_source(Interrupt::Dmae, self.dmaor & DMAOR_AE != 0);
    }
}

impl Default for Dmac {
    fn default() -> Self {
        Self::new()
    }
}
