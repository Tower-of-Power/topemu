// SPDX-License-Identifier: MPL-2.0
//! Sega 32X stereo PWM ports and period timer
//!
//! **Used in** 32X and 32X CD (composition in `crates/top-core/src/x32/mod.rs`).
//!
//! **Overview.** Two three-entry FIFOs supply pulse widths to the stereo outputs.
//! The timer runs on SH-2 ticks (`S`), each seven reference ticks apart.
//! Output reconstruction (signed sample conversion, DC removal, resampling and
//! stream gain) is specified separately in `crates/top-audio/src/pwm.rs` ([`super::PwmReconstruction`]);
//! it adopts the owner-selected ares baseline, superseding the provisional
//! rectangular-pin audio projection while the unsigned pulse-count description
//! below remains the official register interpretation.
//!
//! The adapter exposes two pulse generators with independent sample FIFOs and
//! a common period. The outputs are integrated and mixed into the audio path;
//! integration/filter gain depends on the board, and \[2] item 20 describes a
//! resistor revision to change the PWM/FM level balance
//! (\[1] pp. 13, 57–59, \[2] item 20, \[3], `official`).
//!
//! **Register map** (offsets from MD `$A15130` or SH-2 `$20004030` / `$4030`).
//!
//! | MD / SH-2 (Offset) | Register | Defined behavior | Evidence |
//! |---|---|---|---|
//! | `$A15130` / `$20004030` (`+0`) | Control B/W | Bits 11:8 `TM` timer divisor (0 means 16). Bit 7 `RTP` enables channel-1 DMA request. `TM` and `RTP` are writable from SH-2 only. Bits 3:2 `RMD`, 1:0 `LMD` select output routing: 0 disables, 1 selects own sample FIFO, 2 selects opposite sample FIFO, 3 is prohibited. Routing both outputs to the same FIFO is prohibited. | \[1] pp. 26, 34, 58 `official` |
//! | `$A15132` / `$20004032` (`+2`) | Cycle B/W | Bits 11:0 raw cycle `C`. Period `P = (C − 1) mod 4096`, in SH-2 clock periods. `C=0` gives 4095 clocks and `C=1` stops operation. Example `C=1047` yields about 22.0 kHz NTSC and 21.8 kHz PAL. | \[1] pp. 54, 58–59 `official` (period example derived from clocks) |
//! | `$A15134` / `$20004034` (`+4`) | Left pulse | Read bit 15 `FULL` and 14 `EMPTY` for left FIFO. Write bits 11:0 for one sample. Unwritten read fields are undefined. | \[1] pp. 27, 34, 59 `official` |
//! | `$A15136` / `$20004036` (`+6`) | Right pulse | Same as left for right FIFO. | \[1] pp. 27, 34, 59 `official` |
//! | `$A15138` / `$20004038` (`+8`) | Mono pulse | Push the same sample to both FIFOs. Bits 15:14 are status, but hardware reduction with unequal occupancy is U-0204. A and J implement `FULL` as either FIFO full and `EMPTY` as both empty; \[6] instead treats mono as a mode that drives both outputs from the right FIFO and returns the right FIFO's status here (`IF.sv:446–448,698–699`). | \[1] pp. 27, 34 `official` for "same value to both"; reduction and mechanism `unknown` (\[5] `io-internal.cpp:108–112` and \[4] `pwm.rs:320–326` agree with each other, \[6] differs) |
//!
//! **Behaviour and quirks**
//!
//! 1. **FIFOs and held widths.** The two FIFOs each hold three samples,
//!    excluding the active pulse width. On a sampling boundary consume one from
//!    each nonempty queue, and retain the prior width for an empty queue. Both
//!    queues advance even when only one output is enabled. With both disabled
//!    there is no period count or queue drain. A push at full discards (evicts)
//!    the oldest queued sample. After reset both FIFOs are empty, the held
//!    width is zero and `RTP` is off. For in-range sample `W`, the nominal
//!    count is `W−1` S clocks. \[1] calls zero the maximum positive setting
//!    (4095 clocks in the 12-bit width domain). The physical comparator's
//!    output when that count exceeds `P`, including `W=0` with a shortened
//!    cycle, is U-0054. The MD reset button (VRES) and an adapter RES write
//!    do not reach this block: queues, held widths, programming and timer
//!    phase are kept, as the DREQ FIFO is. VRES is only an SH-2 interrupt
//!    request in \[1] (pp. 29, 83–87, `official`), and A leaves PWM alone on a
//!    RES write (`single-source`, composition note 6 in
//!    `crates/top-core/src/x32cd/mod.rs`). Hardware retention is U-0205.
//!    (\[1] pp. 26–27, 57–59, `official`; above-period waveform `unknown`.)
//! 2. **Timer, DREQ1, byte pairing and period edges.** Every `TM` periods, or
//!    16 when `TM=0`, the timer produces a PWM interrupt event and requests
//!    SH-2 DMAC channel 1 when `RTP=1`. The interrupt mask and clear register
//!    are local to each CPU. Sega describes a fixed PWM destination in
//!    `$4034–$4038`, with the choice of source and transfer count left to
//!    software. \[1] p. 86 gives two channel-1 control patterns, word (`TS=01`)
//!    and longword (`TS=10`); a longword transfer reaches the 16-bit port as
//!    two word writes, consistent with SH7604 DREQ1. \[2] item 19 supersedes
//!    the \[1] access table for pulse writes: use atomic words on SH-2, while
//!    MD byte writes pair in high-then-low order. The later ares byte-write
//!    model latches the high nibble, committing only on a low-byte write even
//!    from SH-2. Control and cycle accept byte writes on both sides. At a
//!    period edge the scheduler supplies pre-pop occupancy for reads. A push
//!    on a period edge lands after that edge's pop, and two pushes into one
//!    FIFO on the same edge (one from each side) apply in the board's lane
//!    order; strict inspection reports both cases, since no source gives
//!    the ASIC's order. Timer
//!    phase after a rewrite, DREQ1 request duration and receiver arbitration,
//!    and out-of-range routing/waveform remain in U-0054.
//!    (\[1] pp. 34, 58–59, 86 and \[2] item 19, `official`; \[5]
//!    `io-external.cpp:277–322`, `io-internal.cpp:246–294` `single-source` for
//!    the byte-latch model.)
//! 3. **Output reconstruction.** The canonical audio feed uses signed raw width
//!    from the selected output route (`single-source`), with the filter and DC
//!    removal specified in [`super::PwmReconstruction`]
//!    (`crates/top-audio/src/pwm.rs`). \[7]
//!
//! **Known unknowns.** U-0054 (exact timing, pulse width, running timer
//! behaviour, and above-period waveform), U-0204 (mono register status
//! reduction and FIFO edge cases), U-0007 (analogue gain).
//!
//! **References**
//!
//! \[1] Sega, [32X Hardware Manual MAR-32-R4, July 1994](https://consolemods.org/wiki/images/e/e9/32X_Hardware_Manual_1994_Sega_text.pdf), pp. 13, 26–27, 34, 54, 57–59, 86 (`crates/top-core/src/x32/mod.rs` ref. \[1]).
//! \[2] Sega Technical Information MAR-41-R8 (TI), items 19–20, indexed in [Exodus tech docs](https://techdocs.exodusemulator.com/Console/SegaMegaDrive/Documentation.html#32x-documentation) (`crates/top-core/src/x32/mod.rs` ref. \[5]).
//! \[3] Sega, [32X Service Manual 012, 1995-06](https://segaretro.org/images/b/bd/Genesis32XUSManual.pdf) (SM) (`crates/top-core/src/x32/mod.rs` ref. \[8]).
//! \[4] jgenesis at `c00da91eaf406d7bef8775a498646b2e2db51d6c`, `backend/s32x-core/src/pwm.rs:320–326`.
//! \[5] ares at `1875ec6ec4942e162b1ac84ed482dc8d960ed69f`, `ares/md/m32x/io-external.cpp:277–322`, `ares/md/m32x/io-internal.cpp:108–112,246–294`.
//! \[6] `S32X_MiSTer` at `28ab9a4b5e6807d339f5996fe9acc069a0879989`, `rtl/32X/IF.sv:446–448,698–699`.
//! \[7] Level-stream reconstruction contract, `crates/top-audio/src/pwm.rs` (ares at `99a40a48677075c4b6b120ef69c656fe48fbed98`, `ares/md/m32x/pwm.cpp:12–60,70–96`).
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
    /// `sampled` is the occupancy from before a period edge at `at`, or `None`
    /// away from one. A read reports it; a push on that edge is reported as a
    /// timing unknown.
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
                    // The caller popped at this edge before the push. No
                    // source orders the two on the ASIC (U-0054).
                    if sampled.is_some() && unknown.is_none() {
                        unknown = Some(Unknown::PwmTiming);
                    }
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

    // A push on a period edge lands after that edge's pop and is reported
    // (U-0054). Away from an edge the same push is silent.
    #[test]
    fn push_on_a_period_edge_follows_the_pop_and_is_reported() {
        let mut p = Pwm::POWER;
        port(&mut p, 0x4032, Some(5), None);
        port(&mut p, 0x4030, Some(0x105), None);
        for word in [10, 20, 30] {
            assert_eq!(port(&mut p, 0x4034, Some(word), None).1, None);
        }
        let edge = p.deadline();
        let sampled = p.occupancy();
        assert_eq!(sampled, [3, 0]);
        p.tick(edge);
        assert_eq!(
            port(&mut p, 0x4034, Some(40), Some(sampled)).1,
            Some(Unknown::PwmTiming)
        );
        // The pop made room, so nothing was evicted.
        assert_eq!((p.len, p.held), ([3, 0], [10, 0]));
        assert_eq!(p.queue[0], [20, 30, 40]);
        // A status read on the edge still reports the occupancy before the pop.
        assert_eq!(port(&mut p, 0x4036, None, Some(sampled)), (0x40, None));
    }

    // A cycle write of 1 stops the timer (R4 pp. 58-59). The queues and the
    // held widths stay, and a later cycle write resumes the drain in order.
    // The divider after a restart is the provisional U-0054 choice and is
    // left unpinned on purpose: TM=1 fires on every period either way.
    #[test]
    fn stop_mid_stream_keeps_queue_and_width_until_restart() {
        let write = |p: &mut Pwm, addr: u32, word: u16, at: u64| {
            p.access(
                &CycleReq {
                    addr,
                    kind: Write,
                    size: Size::Word,
                    data: u32::from(word),
                    ..CycleReq::default()
                },
                at,
                None,
            )
            .1
        };
        let mut p = Pwm::POWER;
        write(&mut p, 0x4032, 5, 0);
        write(&mut p, 0x4030, 0x105, 0);
        for word in [10, 20, 30] {
            write(&mut p, 0x4034, word, 0);
        }
        let first = p.deadline();
        assert_eq!(first, 4 * S);
        p.tick(first);
        assert_eq!((p.len, p.held), ([2, 0], [10, 0]));

        // Stop two SH clocks into the second period.
        let stop = first + 2 * S;
        assert_eq!(write(&mut p, 0x4032, 1, stop), Some(Unknown::PwmTiming));
        assert!(!p.running() && p.valid(stop));
        assert_eq!(p.deadline(), u64::MAX);
        assert!(!p.period_due(first + 4 * S));
        assert_eq!((p.len, p.held), ([2, 0], [10, 0]));
        assert_eq!(p.audio_source(), [10, 0]);

        let restart = stop + 100 * S;
        write(&mut p, 0x4032, 5, restart);
        assert!(p.running() && p.valid(restart));
        let next = p.deadline();
        assert_eq!(next, restart + 4 * S);
        p.tick(next);
        assert_eq!((p.len, p.held), ([1, 0], [20, 0]));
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
