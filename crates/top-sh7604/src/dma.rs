// SPDX-License-Identifier: MPL-2.0
//! DMA channels and board DREQ recipes (H §9).
//!
//! The DMAC is an independent bus requester; the composition drives its
//! frontier even while its CPU executes from cache or sleeps.
//!
//! #### DMA and peripherals
//!
//! **Official · \[2] §9, \[3] pp. 85–87.** Each CPU has two channels. For channel c, base FFFFFF80+16c contains SAR, DAR, TCR, CHCR at offsets 0,4,8,12. VCRDMA at FFFFFFA0+8c. Access these as longs. DRCR byte at FFFFFE71+c. Global DMAOR at FFFFFFB0. SAR and DAR are undefined at reset. TCR's low 24 bits are undefined and its upper 8 bits read 0. VCRDMA's initial image is H'000000XX: the upper 24 bits are 0 and the low 8 are undefined. Vectors 0–127 are legal and VC7 must be written 0 (\[2] §9.2.5). Control and request selectors reset to zero.
//!
//! | State or control | Transition and observable action |
//! |---|---|
//! | Eligible | DMAOR.DME (0) and CHCR.DE (0) set, TE clear, DMAOR.AE/NMIF clear. AR=1 provides internal auto-request, else DRCR chooses external (0), SCI RXI (1) or TXI (2). External DS selects level/edge, DL selects low/high or falling/rising (bit layout below) |
//! | Transfer | CHCR[11:10] selects byte, word, long or 16 bytes. [15:14] and [13:12] select destination/source fixed, increment, decrement, prohibited. Dual-address transfer reads source then writes destination. Four-long mode reads all four first, source always advances 16, destination follows its mode. TCR uses low 24 bits, zero initially means 2^24 transfers. Four-long mode consumes four counts. On a final short block of 1–3 counts all four source reads occur but only the remaining writes occur (\[2] §9.3.8) |
//! | Bus grant | TB=0 gives up bus after a **unit** (including its write), TB=1 retains until transfer ends or qualifying request is withdrawn as specified for level request. DMAOR.PR chooses fixed (0 first) or rotating priority. Time each granted read/write at its region cost. No universal cycles/byte. CPU cache hits can continue |
//! | Terminate | On count exhausted set TE, request interrupt if IE. Clear TE by reading set then writing zero. NMI/address error latch DMAOR flags, suspend transfer without TE. Disabling DE/DME interrupts operation. DMA writes do not invalidate cache |
//! | DREQ0 on 32X | 68K fills FIFO, check full every four words. Channel 0 reads fixed 20004012, write incrementing memory, word size, CHCR=44E0 plus low controls, DRCR=0. TCR matches length at 20004010. DS=DL=1 requests rising edge |
//! | DREQ1 on 32X | Memory to fixed PWM port 20004034/36/38 on channel 1, CHCR pattern 00xx 0100 1110 0xxx (word) or 00xx 1000 1110 0xxx (long), DRCR=0. S restricts simultaneous auto-request, PWM and H-handler use because DMA delays exception service |
//!
//! **Official · \[2] §9.2.4, printed pp. 237–240, and table 9.5, p. 248.** CHCR bit 7 is AL (DACK level), bit 6 is DS (0 level, 1 edge) and bit 5 is DL (0 low level or falling edge, 1 high level or rising edge). DACK is not modelled, so AL has no effect. The prose on p. 248 gives the two edge polarities the other way round. It contradicts table 9.5 on the same page and the DL description on p. 240, so the table and the bit description are used here. Sega's 44E0 recipe sets all three bits.
//!
//! **Official · \[2] §§10–14, S interrupt and CPU precautions.**
//!
//! | Module | Registers and externally observable behaviour |
//! |---|---|
//! | DIVU | See the division-unit window contract below; documented operation is **official**, undocumented addresses have separately qualified evidence |
//! | FRT | Byte registers FFFFFE10–19: TIER, FTCSR, FRC hi/lo, selected OCR hi/lo, TCR, TOCR, ICR hi/lo. Reset 01,00,0000,FFFF for each compare,00,E0,0000 respectively. FRC increments at φ/8,/32,/128 or external rising edge. Compare A/B, wrap and capture latch flags, enabled flags request interrupt. FTCSR.CCLRA clears FRC on A match. TOCR.OCRS selects compare A/B. Capture latches FRC on selected input edge. Read flag set then write zero to clear. S requires TIER=01,OCRA=2,FTCSR=01 and “TOCR”=E2. This disables interrupts but does not itself stop FRC |
//! | WDT | Read WTCSR/WTCNT/RSTCSR at FFFFFE80/81/83, byte. Word write to FE80 high byte A5 selects control, 5A selects count. At FE82 A500 clears WOVF, 5Axx programs reset enable/type. WTCSR.TME starts eight-bit count, CKS selects φ divided by 2,64,128,256,512,1024,4096,8192. Interval mode overflow sets OVF and requests interrupt. Watchdog mode overflow sets WOVF and can initiate reset via RSTE/RSTS. RSTCSR is initialized only by the RES pin and by standby, never by the WDT's own internal reset (\[2] §12.2.3). Overflow behaviour is in the Watchdog row below. S prohibits relying on watchdog reset |
//! | SCI | Six bytes at FFFFFE00..05: SMR, BRR, SCR, TDR, SSR, RDR. Reset 00,FF,00,FF,84,00. SCR enables transmit/receive and IRQs. Transfer TDR to shifter on transmit, set TDRE when buffer empty and TEND when shift complete. Completed receive enters RDR and sets RDRF, unread data on next reception raises overrun. SSR also latches parity/framing errors. Software clears status by read-set then write-zero. SMR chooses framing and synchronous/asynchronous operation. Master TX drives slave RX and conversely, SCK linked. Select one internal clock source for synchronous operation and receive that clock on peer. No independent external board clock |
//! | UBC | \[2] §6 table 6.1. At FFFFFF40/44/48 are A address, address mask and bus condition, corresponding B registers at 60/64/68. B also compares data/mask at 70/74. BRCR at 78 controls independent or sequential A then B, before/after execution timing and match flags. Compare unmasked address bits, cycle class, size and direction, and enabled data conditions on B. Match requests user break vector 12. Power-on clears configuration. External debug connection remains open |
//!
//! Manual citations: \[1] P (SH-1/SH-2 Programming Manual), \[2] H (SH7604 Hardware
//! Manual), \[3] S (Sega MAR-32-R4); the numbered reference list is in the crate
//! root header (`crates/top-sh7604/src/lib.rs`). Board-specific bus behaviour
//! owned by the 32X system is in `crates/top-core/src/x32/mod.rs` and its
//! sibling module headers.

use crate::ubc::{Sample, Ubc};
use top_bus::{Access, Bus, Cycle, CycleKind, CycleReq, Finish, Limit, Size, Stop};
use top_state::pod_struct;
use top_time::{DomainId, SH2_TICKS, Time};
/// CHCR bit 6, DREQ select: 0 level, 1 edge.
const DS: u32 = 0x40;
/// CHCR bit 5, DREQ level: 0 low or falling, 1 high or rising.
const DL: u32 = 0x20;

#[derive(Clone, Copy, Debug)]
struct Channel {
    src: u32,
    dst: u32,
    count: u32,
    control: u32,
    vector: u8,
    request: u8,
    seen_te: bool,
    pin: bool,
    pending: bool,
    eligible: u64,
}
pod_struct!(Channel {
    1 => src: u32,
    2 => dst: u32,
    3 => count: u32,
    4 => control: u32,
    5 => vector: u8,
    6 => request: u8,
    7 => seen_te: bool,
    8 => pin: bool,
    9 => pending: bool,
    10 => eligible: u64,
});
impl Channel {
    const POWER: Self = Self {
        src: 0,
        dst: 0,
        count: 0,
        control: 0,
        vector: 0,
        request: 0,
        seen_te: false,
        pin: false,
        pending: false,
        eligible: 0,
    };
    fn width(self) -> Size {
        match self.control >> 10 & 3 {
            0 => Size::Byte,
            1 => Size::Word,
            _ => Size::Long,
        }
    }
    fn block(self) -> bool {
        self.control >> 10 & 3 == 3
    }
    fn length(self) -> u8 {
        if self.block() { 4 } else { 1 }
    }
    fn writes(self) -> u8 {
        if self.count == 0 {
            self.length()
        } else {
            u8::try_from(self.count.min(u32::from(self.length()))).unwrap_or(4)
        }
    }
    fn address(base: u32, mode: u32, delta: u32) -> u32 {
        match mode & 3 {
            1 => base.wrapping_add(delta),
            2 => base.wrapping_sub(delta),
            _ => base,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Dma {
    class_rev: u16,
    channels: [Channel; 2],
    operation: u8,
    rotor: u8,
    selected: u8,
    unit: Channel,
    burst_owner: Option<u8>,
    active: bool,
    beat: u8,
    buffer: [u32; 4],
    seq: u32,
    req: Option<CycleReq>,
    granted: bool,
    master: Option<u8>,
    pub now: u64,
    break_at: Option<u64>,
}
pod_struct!(Dma {
    1 => channels: [Channel; 2],
    2 => operation: u8,
    3 => rotor: u8,
    4 => selected: u8 => 0..2,
    5 => active: bool,
    6 => beat: u8 => 0..8,
    7 => buffer: [u32; 4],
    8 => seq: u32,
    9 => req: Option<CycleReq>,
    10 => granted: bool,
    11 => now: u64,
    12 => unit: Channel,
    13 => burst_owner: Option<u8>,
    14 => class_rev: u16,
    15 => break_at: Option<u64>,
    16 => master: Option<u8>,
});
/// Derived piecewise answer, owned by the chip outside its serialized scalars.
/// A ready channel follows the caller's floor; the next eligibility edge ends
/// the interval even if it belongs to a currently ineligible channel.
#[derive(Clone, Copy)]
pub(crate) struct Selection {
    pub(crate) serial: [bool; 2],
    pub(crate) lower: u64,
    pub(crate) upper: u64,
    pub(crate) answer: Option<(u64, u8)>,
}
impl Selection {
    pub(crate) fn at(self, floor: u64) -> Option<(u64, u8)> {
        self.answer.map(|(at, slot)| (at.max(floor), slot))
    }
}
impl Dma {
    pub(crate) const POWER: Self = Self {
        channels: [Channel::POWER; 2],
        class_rev: crate::revision::DMA_REV,
        operation: 0,
        rotor: 0,
        selected: 0,
        unit: Channel::POWER,
        burst_owner: None,
        active: false,
        beat: 0,
        buffer: [0; 4],
        seq: 0,
        req: None,
        granted: false,
        master: None,
        now: 0,
        break_at: None,
    };
    /// Revoke the outstanding record using the identity that posted it.
    pub(crate) fn abandon(&mut self, bus: &mut impl Bus, edge: u64) {
        let free = self.master.map_or(edge, |master| bus.abandon(master, edge));
        *self = Self {
            seq: self.seq,
            master: self.master,
            now: self.now.max(free),
            ..Self::POWER
        };
    }
    pub(crate) fn access(&mut self, addr: u32, write: bool, value: u32) -> Option<u32> {
        let off = addr.wrapping_sub(0xffff_ff80);
        if off < 32 {
            let c = &mut self.channels[(off / 16) as usize];
            let register = match off & 15 {
                0 => &mut c.src,
                4 => &mut c.dst,
                8 => &mut c.count,
                12 => &mut c.control,
                _ => return None,
            };
            if write {
                *register = match off & 15 {
                    8 => value & 0xff_ffff,
                    12 => {
                        let te = *register & 2;
                        if c.seen_te && value & 2 == 0 {
                            c.seen_te = false;
                            value & 0xfffd
                        } else {
                            (value & 0xfffd) | te
                        }
                    }
                    _ => value,
                };
            } else if off & 15 == 12 {
                c.seen_te = *register & 2 != 0;
            }
            return Some(*register);
        }
        let reg = match addr {
            0xffff_fe71 => &mut self.channels[0].request,
            0xffff_fe72 => &mut self.channels[1].request,
            0xffff_ffa0 => &mut self.channels[0].vector,
            0xffff_ffa8 => &mut self.channels[1].vector,
            0xffff_ffb0 => &mut self.operation,
            _ => return None,
        };
        if write {
            let val = value.to_le_bytes()[0];
            *reg = if addr == 0xffff_ffb0 {
                val & 9 | (*reg & val & 6)
            } else {
                val
            };
        }
        Some(u32::from(*reg))
    }
    pub(crate) fn address_error(&self) -> bool {
        self.operation & 4 != 0
    }
    pub(crate) fn nmi(&mut self) {
        self.operation |= 2;
    }
    pub(crate) fn valid(&self) -> bool {
        self.class_rev == crate::revision::DMA_REV
            && self.selected < 2
            && self.rotor < 2
            && self.beat <= 8
            && (!self.active || self.beat < self.unit.length() + self.unit.writes())
            && (!self.granted || self.req.is_some())
    }
    pub(crate) fn synchronize(&mut self, at: u64) {
        if !self.active {
            self.now = self.now.max(at);
        }
    }
    pub fn sample_dreq(&mut self, channel: usize, pin: bool, at: u64) {
        if let Some(c) = self.channels.get_mut(channel) {
            let rising = c.control & DL != 0;
            let asserted = pin == rising;
            if asserted && pin != c.pin {
                c.pending = true;
                c.eligible = at.saturating_add(3 * u64::from(SH2_TICKS));
            }
            c.pin = pin;
        }
    }
    pub(crate) fn irq(&self) -> Option<u8> {
        self.channels
            .iter()
            .find(|c| c.control & 6 == 6)
            .map(|c| c.vector & 127)
    }
    #[cfg(test)]
    pub(crate) fn next_start(&self, not_before: u64, serial: [bool; 2]) -> Option<u64> {
        self.next_start_with_queries(not_before, serial, ())
    }
    pub(crate) fn next_start_with_queries(
        &self,
        not_before: u64,
        serial: [bool; 2],
        queries: impl top_bus::diagnostic::Queries,
    ) -> Option<u64> {
        let selection = self.next_selection(not_before, serial);
        queries.answer(
            "dma.next_selection",
            selection.map_or([u64::MAX, 0, 0, 0], |(at, slot)| {
                [at, u64::from(slot), 1, 0]
            }),
        );
        selection.map(|(at, _)| at)
    }

    pub(crate) fn next_selection(&self, not_before: u64, serial: [bool; 2]) -> Option<(u64, u8)> {
        if self.req.is_some() || self.operation & 7 != 1 {
            return None;
        }
        let floor = self.now.max(not_before);
        if self.active && self.channels[usize::from(self.selected)].control & 1 != 0 {
            return Some((floor, self.selected));
        }

        if let Some(channel) = self.select(floor, serial) {
            return Some((floor, channel));
        }

        // Pin history can contain an earlier timestamp on an ineligible
        // channel. Test selection at every candidate edge before choosing.
        self.channels
            .iter()
            .map(|c| c.eligible)
            .filter(|&edge| edge > floor)
            .filter_map(|edge| self.select(edge, serial).map(|channel| (edge, channel)))
            .min_by_key(|&(edge, _)| edge)
    }

    pub(crate) fn calendar(&self, not_before: u64, serial: [bool; 2]) -> Selection {
        let lower = self.now.max(not_before);
        Selection {
            serial,
            lower,
            upper: self
                .channels
                .iter()
                .map(|c| c.eligible)
                .filter(|&edge| edge > lower)
                .min()
                .unwrap_or(u64::MAX),
            answer: self.next_selection(not_before, serial),
        }
    }

    pub(crate) fn synchronize_external<B: Bus>(&mut self, bus: &mut B, req: &CycleReq) {
        assert!(self.granted && self.req == Some(*req));
        let Access::Granted(timing) = bus.cycle(req) else {
            unreachable!("external DMA ready must reissue its own grant");
        };
        self.now = timing
            .effect
            .expect("ready DMA cycle has a scheduled effect");
    }

    /// A granted or posted beat survives channel reprogramming. For new
    /// starts, reject disabled or completed channels before polling pins.
    pub(crate) fn needs_service(&self) -> bool {
        self.req.is_some()
            || (self.operation & 7 == 1
                && (self.active || self.channels.iter().any(|c| c.control & 3 == 1)))
    }

    pub(crate) fn pending_transfer(&self) -> Option<crate::PendingTransfer> {
        self.req.map(|req| crate::PendingTransfer {
            req,
            granted: self.granted,
            next: self.now,
        })
    }

    pub(crate) fn retains_bus(&self) -> bool {
        self.active || self.burst_owner.is_some()
    }

    fn select(&self, at: u64, serial: [bool; 2]) -> Option<u8> {
        if self.operation & 7 != 1 {
            return None;
        }
        let first = if let Some(owner) = self.burst_owner {
            owner & 1
        } else if self.operation & 8 != 0 {
            self.rotor & 1
        } else {
            0
        };
        [first, first ^ 1].into_iter().find(|&i| {
            let c = self.channels[usize::from(i)];
            c.control & 3 == 1
                && (c.control & 0x200 != 0
                    || match c.request & 3 {
                        0 => {
                            at >= c.eligible
                                && if c.control & DS != 0 {
                                    c.pending
                                } else {
                                    c.pin == (c.control & DL != 0)
                                }
                        }
                        1 => serial[0],
                        2 => serial[1],
                        _ => false,
                    })
        })
    }
    fn next_request(&mut self, id: u8, domain: DomainId) {
        let c = self.unit;
        let size = c.width();
        let len = c.length();
        let writing = self.beat >= len;
        let i = self.beat % len;
        let delta = u32::from(i) * size as u32;
        let addr = if writing {
            Channel::address(c.dst, c.control >> 14, delta)
        } else if c.block() {
            c.src.wrapping_add(delta)
        } else {
            c.src
        };
        if addr & (size as u32 - 1) != 0 {
            self.operation |= 4;
            self.active = false;
            return;
        }
        self.master = Some(id);
        self.seq = self.seq.wrapping_add(1);
        self.req = Some(CycleReq {
            master: id,
            seq: self.seq,
            kind: if writing {
                CycleKind::Write
            } else {
                CycleKind::Read
            },
            size,
            addr,
            data: if writing {
                self.buffer[usize::from(i)]
            } else {
                0
            },
            request: Time {
                domain,
                edge: self.now,
            },
            fc: 0,
            refresh: None,
            extra_clocks: 0,
        });
    }
    pub(crate) fn next_break(&self) -> u64 {
        self.break_at.unwrap_or(u64::MAX)
    }
    pub(crate) fn take_break(&mut self, edge: u64) -> bool {
        if self.break_at.is_some_and(|at| at <= edge) {
            self.break_at = None;
            true
        } else {
            false
        }
    }
    fn complete(&mut self, req: CycleReq, cycle: Cycle, ubc: &mut Ubc) {
        let value = if req.kind.is_write() {
            req.data
        } else {
            cycle.data
        };
        let data = Sample::Transfer(value);
        // SPEC-QUESTION: the bus effect is the earliest common comparison
        // edge for a DMA read or write. The CPU samples a match at Idle.
        if ubc.compare(req.addr, req.kind, req.size, data, true, false)
            | ubc.compare(req.addr, req.kind, req.size, data, true, true)
        {
            self.break_at.get_or_insert(cycle.effect);
        }
        self.now = cycle.end;
        self.req = None;
        self.granted = false;
        let unit = self.unit;
        let c = &mut self.channels[usize::from(self.selected)];
        let len = unit.length();
        if self.beat < len {
            self.buffer[usize::from(self.beat)] = cycle.data;
        }
        self.beat += 1;
        if self.beat == len + unit.writes() {
            let writes = u32::from(unit.writes());
            let size = unit.width() as u32;
            c.src = if c.block() {
                c.src.wrapping_add(16)
            } else {
                Channel::address(c.src, c.control >> 12, size)
            };
            c.dst = Channel::address(c.dst, c.control >> 14, size * writes);
            c.count = c.count.wrapping_sub(writes) & 0xff_ffff;
            if c.count == 0 {
                c.control |= 2;
            }
            self.burst_owner = if c.control & 0x10 != 0 && c.control & 3 == 1 {
                Some(self.selected)
            } else {
                None
            };
            self.rotor = self.selected ^ 1;
            self.active = false;
        }
    }
    pub(crate) fn run<B: Bus>(
        &mut self,
        bus: &mut B,
        id: u8,
        serial: [bool; 2],
        limit: Limit,
        ubc: &mut Ubc,
        not_before: Time,
    ) -> Stop {
        for _ in 0..limit.steps {
            let bound = limit.until.min(bus.until());
            if self.req.is_none() {
                if self.active
                    && (self.operation & 7 != 1
                        || self.channels[usize::from(self.selected)].control & 1 == 0)
                {
                    self.active = false;
                }
                let Some((at, i)) = self.next_selection(not_before.edge, serial) else {
                    return if self.now >= bound {
                        Stop::Bound
                    } else {
                        Stop::Dormant
                    };
                };
                if at >= bound {
                    return if self.now >= bound {
                        Stop::Bound
                    } else {
                        Stop::Dormant
                    };
                }
                self.now = at;
                if !self.active {
                    self.selected = i;
                    self.unit = self.channels[usize::from(i)];
                    self.channels[usize::from(i)].pending = false;
                    self.beat = 0;
                    self.active = true;
                }
                self.next_request(id, not_before.domain);
            }
            let Some(req) = self.req else {
                return Stop::Dormant;
            };
            if self.granted {
                match bus.finish(req.master, req.seq) {
                    Finish::Done(c) => self.complete(req, c, ubc),
                    Finish::Pending => {
                        return if self.now >= bound {
                            Stop::Bound
                        } else {
                            Stop::Blocked
                        };
                    }
                }
            } else {
                if self.now >= bound {
                    return Stop::Bound;
                }
                match bus.cycle(&req) {
                    Access::Posted => return Stop::Blocked,
                    Access::Done(c) => self.complete(req, c, ubc),
                    Access::Granted(t) => {
                        self.granted = true;
                        self.now = t.effect.unwrap_or(t.grant);
                    }
                }
            }
            #[cfg(feature = "phase-measurement")]
            bus.phase_step(not_before.edge);
            if B::COUNT_STEPS {
                bus.step();
            }
        }
        Stop::Bound
    }
}

// Instruction-end scan for cartridge Play. A blocked channel 0 owns the
// scan even when channel 1 could otherwise transfer. No pin edge history.
impl Dma {
    #[inline]
    pub(crate) fn play_enabled(&self) -> bool {
        self.operation & 7 == 1
    }
    pub(crate) fn play_select(&self, from: u8, requests: [bool; 2]) -> Option<u8> {
        for i in from..2 {
            let channel = &self.channels[usize::from(i)];
            if channel.control & 3 == 1 {
                return (channel.control & 0x200 != 0 || requests[usize::from(i)]).then_some(i);
            }
        }
        None
    }
    pub(crate) fn play_operand(&self, i: u8, beat: u8, data: u32) -> crate::isa::Operand {
        let channel = &self.channels[usize::from(i)];
        let write = beat & 1 != 0;
        crate::isa::Operand {
            kind: if write {
                CycleKind::Write
            } else {
                CycleKind::Read
            },
            size: channel.width(),
            address: (if write { channel.dst } else { channel.src })
                .wrapping_add(u32::from(beat / 2) * 4),
            data,
        }
    }
    pub(crate) fn play_complete(&mut self, i: u8, beat: u8) -> bool {
        let c = &mut self.channels[usize::from(i)];
        if beat < 2 * c.length() {
            return false;
        }
        let bytes = c.width() as u32 * u32::from(c.length());
        c.src = if c.block() {
            c.src.wrapping_add(16)
        } else {
            Channel::address(c.src, c.control >> 12, bytes)
        };
        c.dst = Channel::address(c.dst, c.control >> 14, bytes);
        c.count = c.count.wrapping_sub(u32::from(c.length())) & 0xff_ffff;
        if c.count == 0 {
            c.control |= 2;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_bus::{CycleStatus, SampleAt};

    struct TestBus {
        request: Option<CycleReq>,
        complete: bool,
    }

    impl Bus for TestBus {
        fn cycle(&mut self, req: &CycleReq) -> Access {
            assert!(self.request.replace(*req).is_none());
            if !self.complete {
                return Access::Posted;
            }
            let at = req.request.edge;
            Access::Done(Cycle {
                grant: at,
                effect: at + 7,
                end: at + 7,
                sample: SampleAt::None,
                data: req.data,
                status: CycleStatus::Ok,
            })
        }
        fn finish(&mut self, _: u8, _: u32) -> Finish {
            Finish::Pending
        }
        fn abandon(&mut self, _: u8, at: u64) -> u64 {
            at
        }
        fn dismiss(&mut self, _: u8, _: u64) {}
        fn granted(&self, _: u8, _: u32) -> bool {
            false
        }
        fn until(&self) -> u64 {
            u64::MAX
        }
        fn charge(&mut self, clocks: u16) -> u32 {
            u32::from(clocks)
        }
    }

    fn step(dma: &mut Dma, bus: &mut TestBus, serial: [bool; 2], until: u64, floor: u64) {
        let mut ubc = Ubc::POWER;
        dma.run(
            bus,
            2,
            serial,
            Limit { until, steps: 1 },
            &mut ubc,
            Time::md(floor),
        );
    }

    #[test]
    fn seeded_query_then_step_matches_independent_channel_edges() {
        let mut rng = 0xc36d_1ea5_u32;
        let mut random = || {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            rng
        };
        let mut starts = 0;
        let mut dormant = 0;
        for seed in 0..10_000 {
            let mut dma = Dma {
                operation: [0, 1, 1, 1, 3, 5, 9, 9][(random() & 7) as usize],
                now: u64::from(random() & 63),
                ..Dma::POWER
            };
            dma.rotor = (random() & 1).to_le_bytes()[0];
            let serial = [random() & 1 != 0, random() & 1 != 0];
            let floor = u64::from(random() & 127);
            for (i, channel) in dma.channels.iter_mut().enumerate() {
                let flags = random();
                channel.src = 0x100 + u32::try_from(i).unwrap() * 0x40;
                channel.dst = 0x300 + u32::try_from(i).unwrap() * 0x40;
                channel.count = 4;
                channel.control = flags & 0x0ef3;
                channel.request = (random() & 3).to_le_bytes()[0];
                channel.pin = random() & 1 != 0;
            }
            for _ in 0..6 {
                let i = (random() & 1) as usize;
                let pin = random() & 1 != 0;
                let at = 7 * u64::from(random() & 31);
                dma.sample_dreq(i, pin, at);
            }

            // Independent time oracle: compute each active wire's deadline
            // from the latched pins, then take the earliest eligible channel.
            let expected = if dma.operation & 7 == 1 {
                dma.channels
                    .iter()
                    .filter(|ch| ch.control & 3 == 1)
                    .filter_map(|ch| {
                        let earliest = dma.now.max(floor);
                        match (ch.control & 0x200 != 0, ch.request) {
                            (true, _) => Some(earliest),
                            (false, 0)
                                if if ch.control & 0x40 == 0 {
                                    ch.pin == (ch.control & 0x20 != 0)
                                } else {
                                    ch.pending
                                } =>
                            {
                                Some(earliest.max(ch.eligible))
                            }
                            (false, 1) if serial[0] => Some(earliest),
                            (false, 2) if serial[1] => Some(earliest),
                            _ => None,
                        }
                    })
                    .min()
            } else {
                None
            };
            assert_eq!(dma.next_start(floor, serial), expected, "seed {seed}");
            assert!(expected.is_none() || dma.needs_service(), "seed {seed}");

            let mut bus = TestBus {
                request: None,
                complete: false,
            };
            for at in 0..=expected.unwrap_or(252) {
                step(&mut dma, &mut bus, serial, at, floor);
                assert!(
                    bus.request.is_none(),
                    "request before the bound at {at}, seed {seed}"
                );
            }
            step(
                &mut dma,
                &mut bus,
                serial,
                expected.unwrap_or(252) + 1,
                floor,
            );
            assert_eq!(
                bus.request.map(|req| req.request.edge),
                expected,
                "seed {seed}"
            );
            if expected.is_some() {
                starts += 1;
            } else {
                dormant += 1;
            }
        }
        assert!(starts > 1000 && dormant > 1000);
    }

    #[test]
    fn burst_owner_beats_a_new_fixed_priority_channel_until_its_last_write() {
        let mut dma = Dma {
            operation: 1,
            ..Dma::POWER
        };
        dma.channels[0] = Channel {
            control: 0x200,
            src: 0x100,
            dst: 0x200,
            count: 1,
            ..Channel::POWER
        };
        dma.channels[1] = Channel {
            control: 0x211,
            src: 0x10,
            dst: 0x20,
            count: 2,
            ..Channel::POWER
        };
        let mut bus = TestBus {
            request: None,
            complete: true,
        };
        for (i, addr) in [0x10, 0x20, 0x10, 0x20, 0x100].into_iter().enumerate() {
            if i == 2 {
                // A burst keeps ownership between units, after the write.
                assert!(!dma.active);
                assert!(dma.retains_bus());
                dma.channels[0].control |= 1;
            }
            let at = 7 * u64::try_from(i).unwrap();
            assert_eq!(dma.next_start(at, [false; 2]), Some(at));
            step(&mut dma, &mut bus, [false; 2], at + 1, at);
            let request = bus.request.take().unwrap();
            assert_eq!((request.request.edge, request.addr), (at, addr));
        }
    }

    #[test]
    fn disabled_channel_history_does_not_hide_a_later_level_dreq() {
        let mut dma = Dma {
            operation: 1,
            ..Dma::POWER
        };
        dma.channels[1] = Channel {
            control: 0x21,
            src: 0xa2,
            ..Channel::POWER
        };
        dma.sample_dreq(0, true, 0);
        dma.sample_dreq(0, false, 7); // falling edge while DE=0
        dma.sample_dreq(1, true, 21); // valid high-level request at 42
        let mut bus = TestBus {
            request: None,
            complete: false,
        };
        assert_eq!(dma.next_start(0, [false; 2]), Some(42));
        step(&mut dma, &mut bus, [false; 2], u64::MAX, 0);
        let req = bus.request.unwrap();
        assert_eq!((req.request.edge, req.addr), (42, 0xa2));
    }

    /// H table 9.5 (p. 248) and the DS/DL descriptions (pp. 239-240).
    #[test]
    fn dreq_select_and_level_follow_the_manual() {
        // The pin leaves `from` at 21. A pulse returns to it at 28.
        let start = |select: u32, from: bool, pulse: bool| {
            let mut dma = Dma {
                operation: 1,
                ..Dma::POWER
            };
            dma.channels[1] = Channel {
                control: 1 | select,
                pin: from,
                ..Channel::POWER
            };
            dma.sample_dreq(1, !from, 21);
            if pulse {
                dma.sample_dreq(1, from, 28);
            }
            dma.next_start(0, [false; 2])
        };
        for ack_level in [0, 0x80] {
            for (name, select, active, latched) in [
                ("low level", 0, false, false),
                ("high level", 0x20, true, false),
                ("falling edge", 0x40, false, true),
                ("rising edge", 0x60, true, true),
            ] {
                let select = select | ack_level;
                let request = Some(42);
                assert_eq!(start(select, !active, false), request, "{name}, held");
                assert_eq!(
                    start(select, !active, true),
                    request.filter(|_| latched),
                    "{name}, pulse"
                );
                assert_eq!(start(select, active, false), None, "{name}, other way");
            }
        }
    }

    #[test]
    fn runner_honors_the_floor_for_sci_and_level_requests() {
        for request in [0, 1] {
            let mut dma = Dma {
                operation: 1,
                ..Dma::POWER
            };
            dma.channels[1] = Channel {
                control: 1,
                request,
                src: 0xa2,
                ..Channel::POWER
            };
            let mut bus = TestBus {
                request: None,
                complete: false,
            };
            assert_eq!(dma.next_start(140, [true, false]), Some(140));
            step(&mut dma, &mut bus, [true, false], 140, 140);
            assert!(bus.request.is_none());
            step(&mut dma, &mut bus, [true, false], 141, 140);
            assert_eq!(bus.request.unwrap().request.edge, 140);
        }
    }
}
