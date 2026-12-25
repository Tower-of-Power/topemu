// SPDX-License-Identifier: MPL-2.0
//! CPU-fed DREQ0 FIFO (68000 to SH-2).
//!
//! Two four-word blocks; mutations occur at adapter effects. The SH-2-side
//! FULL/EMPTY status meaning is U-0200 (see the composition header).
//!
//! #### DREQ0, 68000 to SH-2
//!
//! Use two four-word blocks. The producer fills a block in order; a partial
//! block cannot be consumed. After four writes the block becomes readable and
//! the MD write selector toggles. FULL becomes true when the selected write
//! block is still occupied. The 68000 checks FULL before every group of four.
//! A write at FULL has undefined hardware results. A ready read block asserts
//! active-high DREQ0; a word read consumes one entry and DREQ0 goes low before
//! the next request. After four reads the block becomes reusable and the read
//! selector toggles. Whether the SH-2 $4006 EMPTY/FULL bits report this
//! FIFO at all is U-0200;
//! where implementations do report it, A uses word granularity, J block
//! granularity and \[12] an eight-word occupancy count. Do not build
//! software-visible behaviour on them until that is settled.
//! Use channel 0 external rising-edge request, fixed source $20004012, 16-bit dual-address
//! transfers, incrementing destination for a linear copy and a programmed DMAC
//! word count; the interface does not use DACK. The request concerns the shared
//! FIFO; designate one receiving DMAC. \[3] describes producer completion
//! independently of consumer completion: on the last accepted MD word, clear
//! 68S and ignore further MD pushes, while continuing DREQ0 until the queued
//! words drain. Signal consumer completion explicitly through COMM if required.
//! (\[1] pp. 23–24, 32–33, 67, 85–86; \[3] §2, `official`.)
//!
//! A FIFO write while 68S=0 is ignored (\[3] §2 `official`; \[11] memory.c:382–385
//! reports it "tested"). Writing 68S=0 during a transfer forces DREQ0 low and invalidates the producer
//! position according to \[3]. At reset the software initialization can use this
//! force-clear path before arming both sides again. The clear depends only on
//! the 68S bit of the value written: any write with 68S=0 after the producer has
//! finished also throws away the words the SH-2 has not read yet, even when the
//! program only meant to change RV. Strict inspection reports it as U-0203.
//! Writing the length while 68S=1 replaces the live count without touching the
//! blocks; no source describes that case, so strict inspection reports U-0203.
//! Power-on and reset initialize the length and the four metadata registers
//! (`$A15108`–`$A1510E` / `$4008`–`$400E`) to zero. Reading the length or a
//! metadata register before the 68000 has written it returns zero and reports
//! U-0205 in strict inspection without changing the returned value.
//! When a 68000 access and an SH-2 pop take effect on the same edge, the 68000
//! sees the FIFO as it was before the pop: a status read still reports FULL and
//! a write to a full FIFO is still lost. The phase and pulse width
//! of DREQ0, behavior of two active receivers, a CPU pop from an empty block,
//! and recovery after mid-block abort are U-0056
//! and U-0203, `unknown`. [SpritesMind t=3206](https://gendev.spritesmind.net/forum/viewtopic.php?t=3206)
//! reports missed requests and a launch-delay workaround (11 NOPs in two
//! emulators, `single-source` for emulator behavior). That delay is no hardware
//! constant. The \[13]'s CD boot section reports an earlier ares build stalling
//! and a later master build successfully transferring the same class of
//! payload. Preserve that distinction when choosing differential oracles.

use top_bus::{AdapterObservation as Unknown, CycleReq, Size};
use top_state::pod_struct;
use top_time::SH2_TICKS;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Fifo {
    metadata: [u16; 4],
    count: u16,
    armed: bool,
    programmed: bool,
    metadata_written: u8,
    blocks: [[u16; 4]; 2],
    ready: u8,
    write: u8,
    read: u8,
    pin: bool,
    sample: Option<u64>,
}
pod_struct!(Fifo {
    1 => metadata: [u16;4], 2 => count: u16, 3 => armed: bool, 4 => blocks: [[u16;4];2],
    5 => ready: u8, 6 => write: u8, 7 => read: u8, 8 => pin: bool, 9 => sample: Option<u64>, 10 => programmed: bool,
    11 => metadata_written: u8,
});

/// Legacy ten-field FIFO image retained solely for `SERX` v13 File migration.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct LegacyFifo {
    metadata: [u16; 4],
    count: u16,
    armed: bool,
    programmed: bool,
    blocks: [[u16; 4]; 2],
    ready: u8,
    write: u8,
    read: u8,
    pin: bool,
    sample: Option<u64>,
}
pod_struct!(LegacyFifo {
    1 => metadata: [u16;4], 2 => count: u16, 3 => armed: bool, 4 => blocks: [[u16;4];2],
    5 => ready: u8, 6 => write: u8, 7 => read: u8, 8 => pin: bool, 9 => sample: Option<u64>, 10 => programmed: bool,
});

impl LegacyFifo {
    #[must_use]
    pub fn into_current(self) -> Fifo {
        let mut metadata_written = 0;
        for i in 0u8..4 {
            if self.metadata[usize::from(i)] != 0 {
                metadata_written |= 1 << i;
            }
        }
        Fifo {
            metadata: self.metadata,
            count: self.count,
            armed: self.armed,
            programmed: self.programmed,
            metadata_written,
            blocks: self.blocks,
            ready: self.ready,
            write: self.write,
            read: self.read,
            pin: self.pin,
            sample: self.sample,
        }
    }
}

impl Fifo {
    pub const POWER: Self = Self {
        metadata: [0; 4],
        count: 0,
        armed: false,
        programmed: false,
        metadata_written: 0,
        blocks: [[0; 4]; 2],
        ready: 0,
        write: 0,
        read: 0,
        pin: false,
        sample: None,
    };

    pub fn reset(&mut self) {
        *self = Self::POWER;
    }

    #[must_use]
    pub fn to_legacy(self) -> LegacyFifo {
        LegacyFifo {
            metadata: self.metadata,
            count: self.count,
            armed: self.armed,
            programmed: self.programmed,
            blocks: self.blocks,
            ready: self.ready,
            write: self.write,
            read: self.read,
            pin: self.pin,
            sample: self.sample,
        }
    }

    #[must_use]
    pub fn valid(&self, edge: u64) -> bool {
        self.write < 8
            && self.read < 8
            && self.ready < 4
            && self.metadata_written < 16
            && match self.ready {
                0 => self.read % 4 == 0 && self.read / 4 == self.write / 4,
                3 => self.write % 4 == 0 && self.read / 4 == self.write / 4,
                _ => self.readable() && self.read / 4 != self.write / 4,
            }
            && (self.sample.is_some() || self.pin == self.readable())
            && self.metadata[0] <= 255
            && self.metadata[2] <= 255
            && self.metadata[1] & 1 == 0
            && self.metadata[3] & 1 == 0
            && self
                .sample
                .is_none_or(|t| t >= edge && t % u64::from(SH2_TICKS) == 0)
    }

    #[must_use]
    pub fn md(req: &CycleReq) -> bool {
        (0xa1_5106..=0xa1_5113).contains(&req.addr)
    }
    #[must_use]
    pub fn sh(req: &CycleReq) -> bool {
        (0x4006..=0x4013).contains(&(req.addr & !0x2000_0000))
    }
    #[must_use]
    pub fn full(&self) -> bool {
        self.ready & (1 << (self.write / 4)) != 0
    }
    fn readable(&self) -> bool {
        self.ready & (1 << (self.read / 4)) != 0
    }
    #[must_use]
    pub fn request_state(&self) -> (u8, u8, Option<u64>) {
        (self.ready, self.read, self.sample)
    }
    #[must_use]
    pub fn level(&self) -> bool {
        self.pin
    }
    #[must_use]
    pub fn deadline(&self) -> Option<u64> {
        self.sample
    }

    fn clock_after(at: u64) -> u64 {
        (at / u64::from(SH2_TICKS) + 1) * u64::from(SH2_TICKS)
    }
    /// U-0056 profile: sample on the next SH clock, holding high until a
    /// pop, with at least one sampled low before requesting the next word.
    pub fn sample(&mut self, at: u64) -> bool {
        self.pin = !self.pin && self.readable();
        self.sample = (!self.pin && self.readable()).then(|| Self::clock_after(at));
        self.pin
    }

    fn push(&mut self, word: u16, at: u64) -> Option<Unknown> {
        if !self.armed {
            return None;
        }
        if self.full() {
            return Some(Unknown::DreqSignal);
        }
        let block = self.write / 4;
        self.blocks[block as usize][(self.write % 4) as usize] = word;
        self.write = (self.write + 1) % 8;
        let wrap = self.count == 0;
        self.count = self.count.wrapping_sub(1);
        self.armed = self.count != 0;
        if self.write % 4 == 0 {
            self.ready |= 1 << block;
            if !self.pin && self.sample.is_none() {
                self.sample = Some(Self::clock_after(at));
            }
        }
        wrap.then_some(Unknown::DreqCount)
    }

    pub fn access(&mut self, req: &CycleReq, rv: &mut bool, at: u64) -> (u32, Option<Unknown>) {
        let md = Self::md(req);
        let write = req.kind.is_write();
        let addr = req.addr & 31;
        let [lo, hi, ..] = req.data.to_le_bytes();
        let word = u16::from_le_bytes([lo, hi]);
        let mut unknown = None;
        let value = match addr & !1 {
            6 if req.size != Size::Long => {
                if md && write && (req.size == Size::Word || addr == 7) {
                    if word & !0x85 != 0 {
                        unknown = Some(Unknown::DreqMask);
                    }
                    *rv = word & 1 != 0;
                    let arm = word & 4 != 0;
                    if !arm {
                        if self.armed || self.ready != 0 {
                            unknown = Some(Unknown::DreqCount);
                        }
                        self.write = 0;
                        self.read = 0;
                        self.ready = 0;
                        self.sample = self.pin.then(|| Self::clock_after(at));
                    }
                    self.armed = arm;
                }
                let status = if md {
                    u16::from(self.full()) << 7
                } else {
                    if !write && addr == 6 {
                        unknown = Some(Unknown::DreqStatus);
                    }
                    0
                };
                status | (u16::from(self.armed) << 2) | u16::from(*rv)
            }
            _ if req.size != Size::Word => {
                unknown = Some(Unknown::DreqMask);
                0
            }
            8 | 10 | 12 | 14 => {
                let i = ((addr - 8) / 2) as usize;
                let bit = 1u8 << ((addr - 8) / 2);
                if md && write {
                    let mask = if i % 2 == 0 { 0xff } else { 0xfffe };
                    if word & !mask != 0 {
                        unknown = Some(Unknown::DreqMask);
                    }
                    self.metadata[i] = word & mask;
                    self.metadata_written |= bit;
                } else if !write && self.metadata_written & bit == 0 {
                    unknown = Some(Unknown::DreqReset);
                }
                self.metadata[i]
            }
            16 => {
                if md && write {
                    // The new count applies from the next accepted word.
                    unknown = self.armed.then_some(Unknown::DreqCount);
                    self.count = word & !3;
                    self.programmed = true;
                } else if !write && !self.programmed {
                    unknown = Some(Unknown::DreqReset);
                } else if !write && (self.write % 4 != 0 || self.read % 4 != 0) {
                    unknown = Some(Unknown::DreqCount);
                }
                self.count
            }
            18 if md && write => {
                unknown = self.push(word, at);
                0
            }
            18 if !md && !write && self.readable() => {
                let block = self.read / 4;
                let data = self.blocks[block as usize][(self.read % 4) as usize];
                self.read = (self.read + 1) % 8;
                if self.read % 4 == 0 {
                    self.ready &= !(1 << block);
                }
                self.sample = (self.pin || self.readable()).then(|| Self::clock_after(at));
                data
            }
            _ => {
                unknown = Some(Unknown::DreqSignal);
                0
            }
        };
        let data = if write {
            req.data
        } else if req.size == Size::Byte {
            u32::from(if addr & 1 == 0 {
                value >> 8
            } else {
                value & 255
            })
        } else {
            u32::from(value)
        };
        (data, unknown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec::Vec;
    use top_bus::CycleKind;
    use top_state::{Pod, Put};

    struct Bytes(Vec<u8>);
    impl Put for Bytes {
        fn put(&mut self, bytes: &[u8]) {
            self.0.extend_from_slice(bytes);
        }
    }

    #[test]
    fn md_byte_status_reads_the_low_lane() {
        // The usual FULL poll is a byte test of $A15107 bit 7.
        let mut fifo = Fifo::POWER;
        let mut rv = false;
        let mut access = |addr, size, write, data| {
            let kind = if write {
                CycleKind::Write
            } else {
                CycleKind::Read
            };
            fifo.access(
                &CycleReq {
                    addr,
                    size,
                    kind,
                    data,
                    ..CycleReq::default()
                },
                &mut rv,
                0,
            )
        };
        access(0xa1_5110, Size::Word, true, 8);
        access(0xa1_5107, Size::Byte, true, 5); // 68S and RV
        assert_eq!(access(0xa1_5107, Size::Byte, false, 0), (5, None));
        for i in 0..8 {
            access(0xa1_5112, Size::Word, true, i);
        }
        assert_eq!(access(0xa1_5107, Size::Byte, false, 0), (0x81, None));
        assert_eq!(access(0xa1_5106, Size::Byte, false, 0), (0, None));
        // Bit 1 is U-0201: reported, and RV follows bit 0 alone.
        assert_eq!(
            access(0xa1_5107, Size::Byte, true, 6).1,
            Some(Unknown::DreqMask)
        );
        assert_eq!(access(0xa1_5107, Size::Byte, false, 0), (0x84, None));
    }

    #[test]
    fn cpu_pop_in_the_low_gap_keeps_the_next_request() {
        let mut fifo = Fifo::POWER;
        let mut rv = false;
        let req = |addr, kind, data| CycleReq {
            addr,
            size: Size::Word,
            kind,
            data,
            ..CycleReq::default()
        };
        fifo.access(&req(0xa1_5110, CycleKind::Write, 8), &mut rv, 0);
        fifo.access(&req(0xa1_5106, CycleKind::Write, 4), &mut rv, 0);
        for i in 0..8 {
            fifo.access(&req(0xa1_5112, CycleKind::Write, i), &mut rv, 0);
        }
        let tick = u64::from(SH2_TICKS);
        assert_eq!(fifo.deadline(), Some(tick));
        assert!(fifo.sample(tick));
        assert_eq!(fifo.deadline(), None);
        fifo.access(&req(0x2000_4012, CycleKind::Read, 0), &mut rv, tick + 3);
        assert_eq!(fifo.deadline(), Some(2 * tick));
        assert!(!fifo.sample(2 * tick));
        // A CPU pop inside the low clock leaves a ready word requesting again.
        fifo.access(&req(0x2000_4012, CycleKind::Read, 0), &mut rv, 2 * tick + 1);
        assert_eq!(fifo.deadline(), Some(3 * tick));
        assert!(fifo.sample(3 * tick));
    }

    #[test]
    fn metadata_masks_direction_wrap_pressure_and_cpu_pop() {
        let mut fifo = Fifo::POWER;
        let mut rv = false;
        let mut effect = |addr, write, data| {
            fifo.access(
                &CycleReq {
                    addr,
                    size: Size::Word,
                    kind: if write {
                        CycleKind::Write
                    } else {
                        CycleKind::Read
                    },
                    data,
                    ..CycleReq::default()
                },
                &mut rv,
                0,
            )
        };
        for (off, value) in [(8, 0xff), (10, 0xfffe), (12, 0xff), (14, 0xfffe)] {
            assert_eq!(
                effect(0xa1_5100 + off, true, 0xffff).1,
                Some(Unknown::DreqMask)
            );
            effect(0x2000_4000 + off, true, 0);
            assert_eq!(effect(0x2000_4000 + off, false, 0), (value, None));
            assert_eq!(effect(0xa1_5100 + off, false, 0), (value, None));
        }
        assert_eq!(effect(0x4010, false, 0).1, Some(Unknown::DreqReset));
        effect(0xa1_5110, true, 3); // Length write masks off both low bits.
        effect(0xa1_5106, true, 4);
        for i in 0..8 {
            let expected = (i == 0).then_some(Unknown::DreqCount);
            assert_eq!(effect(0xa1_5112, true, i).1, expected);
        }
        assert_eq!(effect(0xa1_5112, true, 9).1, Some(Unknown::DreqSignal));
        assert_eq!(effect(0x4010, false, 0), (65528, None));
        for i in 0..8 {
            assert_eq!(effect(0x2000_4012, false, 0), (i, None));
            assert_eq!(effect(0xa1_5106, false, 0).0, if i < 3 { 132 } else { 4 });
        }
        assert_eq!(effect(0x4012, false, 0).1, Some(Unknown::DreqSignal));
        assert_eq!(effect(0x4006, false, 0).1, Some(Unknown::DreqStatus));
        effect(0xa1_5112, true, 1);
        assert_eq!(effect(0xa1_5106, true, 0).1, Some(Unknown::DreqCount));
        assert_eq!(effect(0x4012, false, 0).1, Some(Unknown::DreqSignal));
        // U-0203 profile: the mid-block abort reset both cursors, so a
        // re-armed producer fills block 0 from its first slot.
        effect(0xa1_5106, true, 4);
        for i in 0..4 {
            assert_eq!(effect(0xa1_5112, true, 0x10 + i).1, None);
        }
        for i in 0..4 {
            assert_eq!(effect(0x2000_4012, false, 0), (0x10 + i, None));
        }
        assert_eq!(effect(0x4012, false, 0).1, Some(Unknown::DreqSignal));
    }

    #[test]
    fn length_write_during_a_transfer_and_rv_write_after_it_are_reported() {
        let mut fifo = Fifo::POWER;
        let mut rv = false;
        let mut effect = |addr, write, data| {
            fifo.access(
                &CycleReq {
                    addr,
                    size: Size::Word,
                    kind: if write {
                        CycleKind::Write
                    } else {
                        CycleKind::Read
                    },
                    data,
                    ..CycleReq::default()
                },
                &mut rv,
                0,
            )
        };
        // With 68S clear, programming the length is the documented order.
        assert_eq!(effect(0xa1_5110, true, 8).1, None);
        assert_eq!(effect(0xa1_5106, true, 4).1, None);
        assert_eq!(effect(0xa1_5110, true, 4).1, Some(Unknown::DreqCount));
        for i in 0..4 {
            assert_eq!(effect(0xa1_5112, true, 0x20 + i).1, None);
        }
        // The new count of four ended the producer side, so 68S is clear.
        assert_eq!(effect(0xa1_5106, false, 0), (0, None));
        assert_eq!(effect(0x2000_4012, false, 0), (0x20, None));
        // Setting only RV writes 68S=0 again and drops the three unread words.
        assert_eq!(effect(0xa1_5106, true, 1).1, Some(Unknown::DreqCount));
        assert_eq!(effect(0x2000_4012, false, 0).1, Some(Unknown::DreqSignal));
        // Nothing is queued now, so clearing RV reports nothing.
        assert_eq!(effect(0xa1_5106, true, 0).1, None);
        // With the producer finished, a new length needs no report.
        assert_eq!(effect(0xa1_5110, true, 8).1, None);
    }

    #[test]
    fn restore_with_pending_data_continues_the_transfer() {
        const TICK: u64 = SH2_TICKS as u64;
        fn word(fifo: &mut Fifo, addr: u32, write: Option<u32>, at: u64) -> u32 {
            let req = CycleReq {
                addr,
                size: Size::Word,
                kind: if write.is_some() {
                    CycleKind::Write
                } else {
                    CycleKind::Read
                },
                data: write.unwrap_or(0),
                ..CycleReq::default()
            };
            let (data, unknown) = fifo.access(&req, &mut false, at);
            assert_eq!(unknown, None);
            data
        }
        let mut saved = Fifo::POWER;
        word(&mut saved, 0xa1_5110, Some(8), 0);
        word(&mut saved, 0xa1_5106, Some(4), 0);
        // Block 0 is complete, block 1 holds two of its four words.
        for i in 0..6 {
            word(&mut saved, 0xa1_5112, Some(0x100 + i), 0);
        }
        // One word leaves while DREQ0 is high, so its release is still due.
        assert!(saved.sample(TICK));
        assert_eq!(word(&mut saved, 0x2000_4012, None, TICK + 1), 0x100);
        let view = saved.inspect();
        assert_eq!((view.ready, view.read, view.write), (1, 1, 6));
        assert_eq!((view.count, view.armed, view.pin), (2, true, true));
        assert_eq!(view.sample, Some(2 * TICK));

        let mut raw = Bytes(Vec::new());
        saved.put(&mut raw);
        let mut file = Bytes(Vec::new());
        saved.put_file(&mut file);
        let mut from_raw = Fifo::POWER;
        from_raw.get(&mut raw.0.as_slice()).unwrap();
        let mut from_file = Fifo::POWER;
        from_file.get_file(&mut file.0.as_slice()).unwrap();

        for mut fifo in [saved, from_raw, from_file] {
            assert!(fifo == saved);
            assert!(fifo.valid(TICK + 1));
            // The pending sample cannot lie in the past of the restored cut.
            assert!(!fifo.valid(2 * TICK + 1));
            for i in 6..8 {
                word(&mut fifo, 0xa1_5112, Some(0x100 + i), TICK + 2);
            }
            assert!(!fifo.inspect().armed);
            let mut drained = Vec::new();
            let mut edges = Vec::new();
            while let Some(at) = fifo.deadline() {
                if fifo.sample(at) {
                    edges.push(at / TICK);
                    drained.push(word(&mut fifo, 0x2000_4012, None, at + 1));
                }
            }
            assert_eq!(drained, (0x101..0x108).collect::<Vec<_>>());
            // DREQ0 rises every second SH clock, one low clock between words.
            assert_eq!(edges, [3, 5, 7, 9, 11, 13, 15]);
            assert_eq!(fifo.request_state(), (0, 0, None));
            assert!(!fifo.level());
        }
    }

    #[test]
    fn metadata_read_before_md_write_reports_reset_unknown() {
        let mut fifo = Fifo::POWER;
        let mut rv = false;
        let mut access = |addr, write, data| {
            fifo.access(
                &CycleReq {
                    addr,
                    size: Size::Word,
                    kind: if write {
                        CycleKind::Write
                    } else {
                        CycleKind::Read
                    },
                    data,
                    ..CycleReq::default()
                },
                &mut rv,
                0,
            )
        };
        for off in [8, 10, 12, 14] {
            // An SH-2 write is ignored and does not mark the register written.
            assert_eq!(access(0x2000_4000 + off, true, 0x1234), (0x1234, None));
            assert_eq!(
                access(0x2000_4000 + off, false, 0),
                (0, Some(Unknown::DreqReset))
            );
            assert_eq!(
                access(0xa1_5100 + off, false, 0),
                (0, Some(Unknown::DreqReset))
            );
        }
        // Writing one metadata register leaves the other three unwritten.
        assert_eq!(access(0xa1_5108, true, 0x12), (0x12, None));
        assert_eq!(access(0xa1_5108, false, 0), (0x12, None));
        assert_eq!(access(0x2000_4008, false, 0), (0x12, None));
        for off in [10, 12, 14] {
            assert_eq!(
                access(0xa1_5100 + off, false, 0),
                (0, Some(Unknown::DreqReset))
            );
            assert_eq!(
                access(0x2000_4000 + off, false, 0),
                (0, Some(Unknown::DreqReset))
            );
        }
    }

    #[test]
    fn metadata_read_after_md_write_reports_nothing() {
        let mut fifo = Fifo::POWER;
        let mut rv = false;
        let mut access = |fifo: &mut Fifo, addr, write, data| {
            fifo.access(
                &CycleReq {
                    addr,
                    size: Size::Word,
                    kind: if write {
                        CycleKind::Write
                    } else {
                        CycleKind::Read
                    },
                    data,
                    ..CycleReq::default()
                },
                &mut rv,
                0,
            )
        };
        // Writing zero still marks the register as written by the MD.
        for (off, value) in [(8, 0), (10, 0x2468), (12, 0x5a), (14, 0)] {
            assert_eq!(access(&mut fifo, 0xa1_5100 + off, true, value).1, None);
            assert_eq!(access(&mut fifo, 0xa1_5100 + off, false, 0), (value, None));
            assert_eq!(
                access(&mut fifo, 0x2000_4000 + off, false, 0),
                (value, None)
            );
        }
        let mut raw = Bytes(Vec::new());
        fifo.put(&mut raw);
        let mut file = Bytes(Vec::new());
        fifo.put_file(&mut file);
        let mut from_raw = Fifo::POWER;
        from_raw.get(&mut raw.0.as_slice()).unwrap();
        let mut from_file = Fifo::POWER;
        from_file.get_file(&mut file.0.as_slice()).unwrap();
        assert_eq!(from_raw, fifo);
        assert_eq!(from_file, fifo);
        assert!(from_file.valid(0));
        assert!(
            !(Fifo {
                metadata_written: 16,
                ..Fifo::POWER
            })
            .valid(0)
        );
    }

    #[test]
    fn metadata_read_after_reset_reports_reset_unknown_again() {
        let mut fifo = Fifo::POWER;
        let mut rv = false;
        let mut access = |fifo: &mut Fifo, addr, write, data| {
            fifo.access(
                &CycleReq {
                    addr,
                    size: Size::Word,
                    kind: if write {
                        CycleKind::Write
                    } else {
                        CycleKind::Read
                    },
                    data,
                    ..CycleReq::default()
                },
                &mut rv,
                0,
            )
        };
        for (off, value) in [(8, 0x12), (10, 0x3456), (12, 0x78), (14, 0x9abc)] {
            assert_eq!(access(&mut fifo, 0xa1_5100 + off, true, value).1, None);
            assert_eq!(
                access(&mut fifo, 0x2000_4000 + off, false, 0),
                (value, None)
            );
        }
        fifo.reset();
        for off in [8, 10, 12, 14] {
            assert_eq!(
                access(&mut fifo, 0xa1_5100 + off, false, 0),
                (0, Some(Unknown::DreqReset))
            );
            assert_eq!(
                access(&mut fifo, 0x2000_4000 + off, false, 0),
                (0, Some(Unknown::DreqReset))
            );
        }
    }
}

#[derive(Clone, Copy)]
pub struct DreqView {
    pub metadata: [u16; 4],
    pub count: u16,
    pub armed: bool,
    pub programmed: bool,
    pub blocks: [[u16; 4]; 2],
    pub ready: u8,
    pub write: u8,
    pub read: u8,
    pub pin: bool,
    pub sample: Option<u64>,
}
impl Fifo {
    #[must_use]
    pub fn inspect(&self) -> DreqView {
        DreqView {
            metadata: self.metadata,
            count: self.count,
            armed: self.armed,
            programmed: self.programmed,
            blocks: self.blocks,
            ready: self.ready,
            write: self.write,
            read: self.read,
            pin: self.pin,
            sample: self.sample,
        }
    }
}
