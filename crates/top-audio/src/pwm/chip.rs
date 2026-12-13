// SPDX-License-Identifier: MPL-2.0
//! Sega 32X stereo PWM ports and period timer
//!
//! **Used in** 32X and 32X CD.
//!
//! **Overview.** Two three-entry FIFOs supply widths to the stereo outputs.
//! The timer runs on SH-2 ticks, each seven reference ticks apart.
//!
//! **Register map** (offsets from MD $A15130 or SH-2 $4030).
//!
//! | Offset | Access | Function |
//! |---|---|---|
//! | 0 | R/W | Interrupt/DREQ divider and output routing |
//! | 2 | R/W | Period (cycle minus one, modulo 4096) |
//! | 4, 6, 8 | R/W | Left, right and both FIFO ports / status |
//!
//! **Behaviour and quirks**
//!
//! 1. Each period drains both FIFOs; the last width is held on underflow.
//!    A fourth pending write evicts the oldest entry. \[1]
//! 2. MD byte writes pair high then low. The SH-2 ports accept atomic words.
//!    At a period edge the scheduler supplies pre-pop occupancy for reads. \[1]
//! 3. The canonical audio feed uses signed raw width from the selected output
//!    route (single-source), with the filter in [`super::PwmReconstruction`]. \[2]
//!
//! **Known unknowns.** U-0204 tracks register and FIFO edge cases, and
//! U-0054 tracks pulse width and running timer behaviour.
//!
//! **References**
//!
//! \[1] `docs/specs/32x/system.md`, R4 pp. 26–27, 34, 57–59.
//! \[2] `docs/specs/32x/pwm.md`, ref. A, ares 99a40a48,
//! `ares/md/m32x/pwm.cpp:12–60,70–96`.
use top_bus::{AdapterObservation as Unknown, CycleKind, CycleReq, Size};
use top_state::pod_struct;
use top_time::SH2_TICKS;

const S: u64 = SH2_TICKS as u64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PwmPort {
    Control,
    Cycle,
    Left,
    Right,
    Mono,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Pwm {
    control: u16,
    cycle: u16,
    queue: [[u16; 3]; 2],
    len: [u8; 2],
    held: [u16; 2],
    upper: [Option<u8>; 3],
    divider: u8,
    next: Option<u64>,
    request: Option<u64>,
    pin: bool,
}
pod_struct!(Pwm {
    1 => control: u16, 2 => cycle: u16, 3 => queue: [[u16;3];2], 4 => len: [u8;2],
    5 => held: [u16;2], 6 => upper: [Option<u8>;3], 7 => divider: u8,
    8 => next: Option<u64>, 9 => request: Option<u64>, 10 => pin: bool,
});

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Programming {
    control: u16,
    cycle: u16,
    next: Option<u64>,
    divider: u8,
}
pod_struct!(Programming {1 => control: u16, 2 => cycle: u16, 3 => next: Option<u64>, 4 => divider: u8});

impl Programming {
    #[must_use]
    pub fn valid(self, at: u64) -> bool {
        self.control & !0xf8f == 0
            && self.cycle < 4096
            && self.divider < 16
            && (self.control & 15 != 0 && self.cycle.wrapping_sub(1) & 4095 != 0)
                == self.next.is_some()
            && self
                .next
                .is_none_or(|t| t >= at && t % S == 0 && t != u64::MAX)
    }
}

impl Pwm {
    #[must_use]
    pub fn programming(self) -> Programming {
        Programming {
            control: self.control,
            cycle: self.cycle,
            next: self.next,
            divider: self.divider,
        }
    }
    /// Synchronize a receiver with valid programming delivered at this cut.
    /// # Panics
    /// Panics if timestamps exceed the representable timer range.
    pub fn adopt(&mut self, p: Programming, at: u64) {
        self.control = p.control;
        self.cycle = p.cycle;
        let mut skipped = 0;
        self.next = p.next.map(|next| {
            let period = u64::from(self.period().max(1)) * S;
            if next < at {
                skipped = (at - next).div_ceil(period);
                next + skipped * period
            } else {
                next
            }
        });
        let tm = u64::from((self.control >> 8) & 15);
        self.divider =
            u8::try_from((u64::from(p.divider) + skipped) % if tm == 0 { 16 } else { tm }).unwrap();
    }
    pub const POWER: Self = Self {
        control: 0,
        cycle: 0,
        queue: [[0; 3]; 2],
        len: [0; 2],
        held: [0; 2],
        upper: [None; 3],
        divider: 0,
        next: None,
        request: None,
        pin: false,
    };

    #[must_use]
    pub fn occupancy(&self) -> [u8; 2] {
        self.len
    }
    #[must_use]
    pub fn md(req: &CycleReq) -> bool {
        (0xa1_5130..=0xa1_5139).contains(&req.addr)
    }
    #[must_use]
    pub fn sh(req: &CycleReq) -> bool {
        (0x4030..=0x4039).contains(&(req.addr & !0x2000_0000))
    }
    fn period(&self) -> u16 {
        self.cycle.wrapping_sub(1) & 4095
    }
    #[must_use]
    pub fn audio_period(&self) -> u16 {
        self.period().max(1)
    }
    #[must_use]
    /// Routed, signed widths used by the canonical reconstruction.
    /// # Panics
    /// Panics if the chip was restored with invalid FIFO state.
    pub fn audio_source(&self) -> [i16; 2] {
        core::array::from_fn(|i| {
            let source = match self.control >> (2 * i) & 3 {
                1 => i,
                2 => 1 - i,
                _ => return 0,
            };
            // reference 603: signed raw 12-bit width; no W-1 or duty clipping.
            let raw = self.held[source];
            i16::try_from(i32::from(raw) - if raw & 2048 != 0 { 4096 } else { 0 }).unwrap()
        })
    }
    #[must_use]
    pub fn audio_next(&self) -> Option<u64> {
        self.next
    }
    #[must_use]
    pub fn running(&self) -> bool {
        self.control & 15 != 0 && self.period() != 0
    }
    #[must_use]
    pub fn valid(&self, edge: u64) -> bool {
        self.control & !0xf8f == 0
            && self.cycle < 4096
            && self.divider < 16
            && self.len.iter().all(|&n| n <= 3)
            && self
                .queue
                .iter()
                .flatten()
                .chain(&self.held)
                .all(|&w| w < 4096)
            && self.upper.iter().flatten().all(|&v| v < 16)
            && self.running() == self.next.is_some()
            && (!self.pin || self.request.is_some())
            && [self.next, self.request]
                .into_iter()
                .flatten()
                .all(|t| t >= edge && t % S == 0 && t != u64::MAX)
    }
    #[must_use]
    pub fn deadline(&self) -> u64 {
        self.next
            .unwrap_or(u64::MAX)
            .min(self.request.unwrap_or(u64::MAX))
    }
    pub fn sample_request(&mut self, at: u64) -> Option<bool> {
        if self.request != Some(at) {
            return None;
        }
        self.pin = !self.pin;
        self.request = self.pin.then_some(at + S);
        Some(self.pin)
    }
    #[must_use]
    pub fn period_due(&self, at: u64) -> bool {
        self.next == Some(at)
    }
    pub fn tick(&mut self, at: u64) -> bool {
        self.next = Some(at + u64::from(self.period()) * S);
        for i in 0..2 {
            if self.len[i] != 0 {
                self.held[i] = self.queue[i][0];
                self.queue[i].rotate_left(1);
                self.len[i] -= 1;
            }
        }
        self.divider += 1;
        let tm = (self.control >> 8) as u8;
        if self.divider < if tm == 0 { 16 } else { tm } {
            return false;
        }
        self.divider = 0;
        if self.control & 128 != 0 && self.request.is_none() {
            self.request = Some(at + S);
        }
        true
    }
    #[must_use]
    pub fn pulse(&self) -> ([Option<u16>; 2], bool) {
        let mut clipped = false;
        let widths = core::array::from_fn(|i| {
            let route = self.control >> (2 * i) & 3;
            let source = match route {
                1 => i,
                2 => 1 - i,
                _ => return None,
            };
            let width = self.held[source].wrapping_sub(1) & 4095;
            clipped |= width > self.period();
            Some(width.min(self.period()))
        });
        (widths, clipped)
    }
    fn push(&mut self, i: usize, word: u16) {
        if self.len[i] == 3 {
            self.queue[i].rotate_left(1);
            self.len[i] -= 1;
        }
        self.queue[i][usize::from(self.len[i])] = word & 4095;
        self.len[i] += 1;
    }
    fn configure(
        &mut self,
        req: &CycleReq,
        reg: u32,
        old: u16,
        lane: u16,
        bits: u16,
        at: u64,
    ) -> Option<Unknown> {
        let mut unknown = None;
        let mask = lane
            & if reg == 2 {
                4095
            } else if Self::md(req) {
                15
            } else {
                0xf8f
            };
        let value = (old & !mask) | (bits & mask);
        let running = self.running();
        if reg == 2 {
            self.cycle = value;
        } else {
            self.control = value;
        }
        if (running || self.running()) && old != value {
            unknown = Some(Unknown::PwmTiming);
        }
        if reg == 0 && matches!(value & 15, 3 | 6 | 7 | 9 | 11..=15) {
            unknown = Some(Unknown::PwmTiming);
        }
        if reg == 0 && bits & lane & 16 != 0 {
            unknown = Some(Unknown::PwmRegister);
        }
        if old != value && (!running || !self.running() || reg == 2) {
            self.divider = 0;
            self.next = self
                .running()
                .then(|| (at / S + u64::from(self.period())) * S);
        }
        unknown
    }
    /// Apply a word write from the MD or SH-2 port at its effect tick.
    /// The caller has already settled a coincident timer edge.
    pub fn write_word(&mut self, port: PwmPort, value: u16, at: u64, md: bool) {
        self.access(
            &CycleReq {
                addr: (if md { 0xa1_5130 } else { 0x4030 }) + 2 * port as u32,
                kind: CycleKind::Write,
                size: Size::Word,
                data: u32::from(value),
                ..CycleReq::default()
            },
            at,
            None,
        );
    }

    /// Access one of the PWM ports selected by [`Self::md`] or [`Self::sh`].
    /// # Panics
    /// Panics if the request does not address a PWM port.
    pub fn access(
        &mut self,
        req: &CycleReq,
        at: u64,
        sampled: Option<[u8; 2]>,
    ) -> (u32, Option<Unknown>) {
        let offset = req.addr & 15;
        let md = Self::md(req);
        let write = req.kind.is_write();
        let byte = req.size == Size::Byte;
        let mut unknown = None;
        let [lo, hi, ..] = req.data.to_le_bytes();
        let data = u16::from_le_bytes([lo, hi]);
        let lane = if !byte {
            u16::MAX
        } else if offset & 1 == 0 {
            0xff00
        } else {
            0xff
        };
        let bits = if lane == 0xff00 { data << 8 } else { data };
        let reg = offset & !1;
        let result = if reg < 4 {
            let old = if reg == 0 { self.control } else { self.cycle };
            if write {
                unknown = self.configure(req, reg, old, lane, bits, at);
            }
            old
        } else {
            let port = ((reg - 4) / 2) as usize;
            if write {
                let word = if !byte {
                    if self.upper[port].take().is_some() {
                        unknown = Some(Unknown::PwmRegister);
                    }
                    Some(data)
                } else if !md {
                    unknown = Some(Unknown::PwmRegister);
                    None
                } else if offset & 1 == 0 {
                    if self.upper[port].is_some() {
                        unknown = Some(Unknown::PwmRegister);
                    }
                    self.upper[port] = Some((data & 15) as u8);
                    None
                } else if let Some(upper) = self.upper[port].take() {
                    Some(u16::from(upper) << 8 | (data & 255))
                } else {
                    unknown = Some(Unknown::PwmRegister);
                    None
                };
                if let Some(word) = word {
                    for i in 0..2 {
                        if port == 2 || port == i {
                            self.push(i, word);
                        }
                    }
                }
            }
            if !write && lane != 0xff00 {
                unknown = Some(Unknown::PwmRegister);
            }
            let len = sampled.unwrap_or(self.len);
            let status = |i: usize| (u16::from(len[i] == 3) << 15) | (u16::from(len[i] == 0) << 14);
            if port == 2 {
                if !write && len[0] != len[1] {
                    unknown = Some(Unknown::PwmRegister);
                }
                ((status(0) | status(1)) & 0x8000) | (status(0) & status(1) & 0x4000)
            } else {
                status(port)
            }
        };
        (
            if write {
                req.data
            } else if lane == 0xff00 {
                u32::from(result >> 8)
            } else {
                u32::from(result & lane)
            },
            unknown,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_bus::CycleKind::{Read, Write};

    #[test]
    fn register_lanes_routing_and_timer() {
        let mut p = Pwm::POWER;
        let access = |p: &mut Pwm, addr, kind, size, data| {
            p.access(
                &CycleReq {
                    addr,
                    kind,
                    size,
                    data,
                    ..CycleReq::default()
                },
                0,
                None,
            )
        };
        for n in 1..=4 {
            access(&mut p, 0xa1_5134, Write, Size::Byte, 1);
            access(&mut p, 0xa1_5135, Write, Size::Byte, n);
        }
        assert_eq!(access(&mut p, 0x4034, Read, Size::Byte, 0), (128, None));
        assert_eq!(
            access(&mut p, 0x4038, Read, Size::Byte, 0).1,
            Some(Unknown::PwmRegister)
        );
        assert_eq!(
            access(&mut p, 0x4036, Write, Size::Byte, 3).1,
            Some(Unknown::PwmRegister)
        );
        access(&mut p, 0x4038, Write, Size::Word, 300);
        access(&mut p, 0x4032, Write, Size::Word, 4095);
        // Right output selects the left FIFO. Both queues drain.
        access(&mut p, 0xa1_5130, Write, Size::Word, 0xf88);
        assert_eq!(p.control, 8);
        for n in 1u64..=16 {
            let at = n * 4094 * S;
            assert!(p.period_due(at));
            assert_eq!(p.tick(at), n == 16);
            assert_eq!(
                p.pulse(),
                (
                    [
                        None,
                        Some(match n {
                            1 => 258,
                            2 => 259,
                            _ => 299,
                        })
                    ],
                    false
                )
            );
        }
        assert_eq!(p.len, [0, 0]);
        access(&mut p, 0x4032, Write, Size::Word, 1);
        assert_eq!(p.deadline(), u64::MAX);
    }

    fn port(
        p: &mut Pwm,
        addr: u32,
        write: Option<u16>,
        sampled: Option<[u8; 2]>,
    ) -> (u32, Option<Unknown>) {
        let (kind, size, data) = match write {
            Some(word) => (Write, Size::Word, u32::from(word)),
            None => (Read, Size::Byte, 0),
        };
        p.access(
            &CycleReq {
                addr,
                kind,
                size,
                data,
                ..CycleReq::default()
            },
            0,
            sampled,
        )
    }

    // Status bytes from R4 pp. 27, 34: FULL bit 15 at three queued samples,
    // EMPTY bit 14 at none. Mono follows the A/J reduction (U-0204).
    #[test]
    fn status_flags_follow_queue_depth() {
        let mut p = Pwm::POWER;
        let status = |p: &mut Pwm| [0x4034, 0x4036, 0x4038].map(|a| port(p, a, None, None).0);
        assert_eq!(status(&mut p), [0x40, 0x40, 0x40]);
        for (n, expected) in [
            (1, [0, 0x40, 0]),
            (2, [0, 0x40, 0]),
            (3, [0x80, 0x40, 0x80]),
            (4, [0x80, 0x40, 0x80]),
        ] {
            port(&mut p, 0x4034, Some(n), None);
            assert_eq!(status(&mut p), expected, "{n} left pushes");
        }
        assert_eq!(
            port(&mut p, 0x4038, None, None).1,
            Some(Unknown::PwmRegister)
        );
        for n in 1..=2 {
            port(&mut p, 0x4036, Some(n), None);
            assert_eq!(status(&mut p), [0x80, 0, 0x80]);
        }
        port(&mut p, 0x4036, Some(3), None);
        assert_eq!(status(&mut p), [0x80, 0x80, 0x80]);
        assert_eq!(port(&mut p, 0x4038, None, None), (0x80, None));
        // A read on a period edge reports the occupancy sampled before the pop.
        let mut empty = Pwm::POWER;
        assert_eq!(port(&mut empty, 0x4034, None, Some([3, 0])).0, 0x80);
        assert_eq!(port(&mut empty, 0x4036, None, Some([3, 0])).0, 0x40);
    }

    // Every TM periods, or 16 when TM=0, the timer fires (R4 pp. 26, 34).
    #[test]
    fn timer_fires_every_tm_periods() {
        for tm in [1u16, 2, 3, 7, 15, 0] {
            let mut p = Pwm::POWER;
            port(&mut p, 0x4032, Some(5), None);
            port(&mut p, 0x4030, Some(tm << 8 | 0x85), None);
            let every = if tm == 0 { 16 } else { u64::from(tm) };
            for n in 1..=3 * every {
                let at = p.deadline();
                assert_eq!(at, n * 4 * S);
                assert!(p.period_due(at));
                assert_eq!(p.tick(at), n % every == 0, "TM={tm} period {n}");
                assert_eq!(
                    p.request == Some(at + S),
                    n % every == 0,
                    "TM={tm} period {n}"
                );
                while p.sample_request(p.deadline()).is_some() {}
            }
        }
    }
}

#[derive(Clone, Copy)]
pub struct PwmView {
    pub control: u16,
    pub cycle: u16,
    pub queue: [[u16; 3]; 2],
    pub len: [u8; 2],
    pub held: [u16; 2],
    pub upper: [Option<u8>; 3],
    pub divider: u8,
    pub next: Option<u64>,
    pub request: Option<u64>,
    pub pin: bool,
    pub first_read: Option<u16>,
}
impl Pwm {
    #[must_use]
    pub fn inspect(&self, first_read: Option<u16>) -> PwmView {
        PwmView {
            control: self.control,
            cycle: self.cycle,
            queue: self.queue,
            len: self.len,
            held: self.held,
            upper: self.upper,
            divider: self.divider,
            next: self.next,
            request: self.request,
            pin: self.pin,
            first_read,
        }
    }
}
