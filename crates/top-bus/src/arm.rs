// SPDX-License-Identifier: MPL-2.0
//! ARM cycle metadata, 32-bit bus lanes and resumable internal work.

use top_state::pod_struct;
use top_time::Time;

use crate::{Bus, CycleKind, CycleReq, Limit, MasterId, Size};

/// Byte order on the 32-bit bus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArmEndian {
    Little,
    Big,
}

/// The N, S and I cycle classes of an ARM master.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArmCycleKind {
    NonSequential,
    Sequential,
    Internal,
}

/// ARM pins carried in [`CycleReq::fc`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArmMeta {
    pub cycle: ArmCycleKind,
    pub privileged: bool,
}

impl ArmMeta {
    /// Pack `SEQ`, `nTRANS` and `nMREQ` into bits 0, 1 and 2.
    #[must_use]
    pub const fn to_fc(self) -> u8 {
        let cycle = match self.cycle {
            ArmCycleKind::NonSequential => 0,
            ArmCycleKind::Sequential => 0x1,
            ArmCycleKind::Internal => 0x4,
        };
        cycle | if self.privileged { 0x2 } else { 0 }
    }

    /// Decode the six ARM encodings in `fc`. Values 5 and 7 (`nMREQ = 1`,
    /// `SEQ = 1`, the coprocessor combination) and values outside the
    /// three-bit field return `None`.
    #[must_use]
    pub const fn from_fc(fc: u8) -> Option<Self> {
        let cycle = match fc {
            0 | 2 => ArmCycleKind::NonSequential,
            1 | 3 => ArmCycleKind::Sequential,
            4 | 6 => ArmCycleKind::Internal,
            _ => return None,
        };
        Some(Self {
            cycle,
            privileged: fc & 0x2 != 0,
        })
    }
}

const fn data_mask(size: Size) -> u32 {
    match size {
        Size::Byte => 0xFF,
        Size::Word => 0xFFFF,
        Size::Long => u32::MAX,
    }
}

/// Form the physical beat from the low bytes of a write payload.
/// A byte is repeated four times, a halfword twice, and a full word once.
#[must_use]
pub const fn bus_write_word(size: Size, data: u32) -> u32 {
    let data = data & data_mask(size);
    match size {
        Size::Byte => data * 0x0101_0101,
        Size::Word => data * 0x0001_0001,
        Size::Long => data,
    }
}

/// Extract a right-justified value from the aligned 32-bit beat containing
/// `addr`. The selection uses the address rounded down to the access width.
/// The CPU applies any required rotation or sign extension.
#[must_use]
pub const fn extract_read(word: u32, size: Size, addr: u32, endian: ArmEndian) -> u32 {
    let byte_shift = match (size, endian) {
        (Size::Byte, ArmEndian::Little) => addr & 3,
        (Size::Byte, ArmEndian::Big) => 3 - (addr & 3),
        (Size::Word, ArmEndian::Little) => addr & 2,
        (Size::Word, ArmEndian::Big) => 2 - (addr & 2),
        (Size::Long, _) => 0,
    };
    (word >> (8 * byte_shift)) & data_mask(size)
}

/// Expand the low four lane bits to byte masks, with bit 0 selecting `D[7:0]`.
#[must_use]
pub const fn lane_write_mask(lanes: u8) -> u32 {
    u32::from_le_bytes([
        0_u8.wrapping_sub(lanes & 1),
        0_u8.wrapping_sub((lanes >> 1) & 1),
        0_u8.wrapping_sub((lanes >> 2) & 1),
        0_u8.wrapping_sub((lanes >> 3) & 1),
    ])
}

/// Replace the enabled bytes of `old` with the corresponding bytes of `bus_word`.
#[must_use]
pub const fn merge_lanes(old: u32, bus_word: u32, lanes: u8) -> u32 {
    let mask = lane_write_mask(lanes);
    (old & !mask) | (bus_word & mask)
}

/// Pending nominal I cycles and the pins held while they execute.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ArmInternalWork {
    remaining: u16,
    next_addr: u32,
    privileged: bool,
}

pod_struct!(ArmInternalWork { 1 => remaining: u16, 2 => next_addr: u32, 3 => privileged: bool });

/// The result of attempting one nominal I cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArmInternalStep {
    /// There was no pending work.
    Done,
    /// One cycle was charged. `clocks` is the scaled cost from the bus.
    Charged { clocks: u32, remaining: u16 },
    /// The start edge or the step budget barred the charge.
    Stopped,
}

impl ArmInternalWork {
    /// Schedule `cycles` nominal clocks while broadcasting `next_addr`.
    #[must_use]
    pub const fn new(cycles: u16, next_addr: u32, privileged: bool) -> Self {
        Self {
            remaining: cycles,
            next_addr,
            privileged,
        }
    }

    /// Nominal I cycles still pending.
    #[must_use]
    pub const fn remaining(self) -> u16 {
        self.remaining
    }

    /// The unmasked address of the next cycle, broadcast during the I cycles.
    #[must_use]
    pub const fn next_addr(self) -> u32 {
        self.next_addr
    }

    /// Whether the master is privileged during the I cycles.
    #[must_use]
    pub const fn privileged(self) -> bool {
        self.privileged
    }

    /// Whether every nominal I cycle has been charged.
    #[must_use]
    pub const fn is_done(self) -> bool {
        self.remaining == 0
    }

    /// The ARM pins that identify an internal cycle.
    #[must_use]
    pub const fn meta(self) -> ArmMeta {
        ArmMeta {
            cycle: ArmCycleKind::Internal,
            privileged: self.privileged,
        }
    }

    /// Charge one nominal clock if its start is within both exclusive bounds
    /// and a stop point remains. After [`ArmInternalStep::Charged`], the caller
    /// spends one stop point and advances by the returned clocks on the master's
    /// clock grid.
    #[must_use]
    pub fn step<B: Bus>(&mut self, bus: &mut B, now: u64, limit: Limit) -> ArmInternalStep {
        if self.is_done() {
            return ArmInternalStep::Done;
        }
        if limit.steps == 0 || now >= limit.until || now >= bus.until() {
            return ArmInternalStep::Stopped;
        }
        let clocks = bus.charge(1);
        self.remaining -= 1;
        ArmInternalStep::Charged {
            clocks,
            remaining: self.remaining,
        }
    }
}

/// Build an ARM transfer request with its full address and right-justified data.
/// The payload is masked to the transfer width. Use [`ArmInternalWork`] to
/// execute internal cycles through [`Bus::charge`].
#[must_use]
#[allow(clippy::too_many_arguments)] // The signature mirrors the request and its ARM pins.
pub const fn arm_cycle_req(
    master: MasterId,
    seq: u32,
    kind: CycleKind,
    addr: u32,
    size: Size,
    data: u32,
    request: Time,
    meta: ArmMeta,
) -> CycleReq {
    CycleReq {
        master,
        seq,
        kind,
        addr,
        size,
        data: data & data_mask(size),
        request,
        fc: meta.to_fc(),
        refresh: None,
        extra_clocks: 0,
    }
}

#[cfg(test)]
mod tests {
    use top_state::{Pod, Put};
    use top_time::Time;

    use super::{
        ArmCycleKind, ArmEndian, ArmInternalStep, ArmInternalWork, ArmMeta, arm_cycle_req,
        bus_write_word, extract_read, lane_write_mask, merge_lanes,
    };
    use crate::{Access, Bus, CycleKind, CycleReq, Finish, Limit, MasterId, Size, Transaction};

    #[test]
    fn lanes_follow_endianness_and_width() {
        for (size, little, big) in [
            (Size::Byte, [1, 2, 4, 8], [8, 4, 2, 1]),
            (Size::Word, [3, 3, 12, 12], [12, 12, 3, 3]),
            (Size::Long, [15; 4], [15; 4]),
        ] {
            for (addr, (le, be)) in (0x1234_5670..).zip(little.into_iter().zip(big)) {
                let mut req = CycleReq {
                    addr,
                    size,
                    ..CycleReq::default()
                };
                assert_eq!(req.lanes_le(), le);
                assert_eq!(req.lanes_be(), be);
                assert_eq!(req.lanes(ArmEndian::Little), le);
                assert_eq!(req.lanes(ArmEndian::Big), be);
                req.kind = CycleKind::Pin;
                assert_eq!(req.lanes_le(), 0);
                assert_eq!(req.lanes_be(), 0);
            }
        }
    }

    #[test]
    fn arm_metadata_packs_only_the_six_arm_encodings() {
        for (cycle, user_fc) in [
            (ArmCycleKind::NonSequential, 0),
            (ArmCycleKind::Sequential, 1),
            (ArmCycleKind::Internal, 4),
        ] {
            for (privileged, privilege_bit) in [(false, 0), (true, 2)] {
                let meta = ArmMeta { cycle, privileged };
                let fc = meta.to_fc();
                assert!(fc < 8);
                assert_eq!(fc, user_fc | privilege_bit);
                assert_eq!(ArmMeta::from_fc(fc), Some(meta));

                let req = CycleReq {
                    fc: 7,
                    refresh: Some(0x4567),
                    extra_clocks: 10,
                    ..CycleReq::default()
                };
                assert_eq!(req.with_arm_meta(meta), CycleReq { fc, ..req });
                assert_eq!(req.with_arm_meta(meta).arm_meta(), Some(meta));
            }
        }
        for fc in [5, 7, 8, 255] {
            assert_eq!(ArmMeta::from_fc(fc), None);
        }
    }

    #[test]
    fn request_preserves_the_full_address_and_right_justifies_the_payload() {
        let meta = ArmMeta {
            cycle: ArmCycleKind::Sequential,
            privileged: true,
        };
        let addr = 0x1234_567B;
        let request = Time::tdo(21);
        for (size, data) in [
            (Size::Byte, 0xFE),
            (Size::Word, 0xDCFE),
            (Size::Long, 0x98BA_DCFE),
        ] {
            assert_eq!(
                arm_cycle_req(
                    2,
                    7,
                    CycleKind::Write,
                    addr,
                    size,
                    0x98BA_DCFE,
                    request,
                    meta
                ),
                CycleReq {
                    master: 2,
                    seq: 7,
                    kind: CycleKind::Write,
                    addr,
                    size,
                    data,
                    request,
                    fc: 3,
                    refresh: None,
                    extra_clocks: 0,
                }
            );
        }
    }

    #[test]
    fn aligned_beats_route_reads_and_writes_at_every_offset() {
        let old = 0x1234_5678;
        let data = 0xABCD_9EF0;
        let byte_reads = [0x78, 0x56, 0x34, 0x12];
        let byte_writes = [0x1234_56F0, 0x1234_F078, 0x12F0_5678, 0xF034_5678];
        let half_reads = [0x5678, 0x5678, 0x1234, 0x1234];
        let half_writes = [0x1234_9EF0, 0x1234_9EF0, 0x9EF0_5678, 0x9EF0_5678];

        assert_eq!(bus_write_word(Size::Byte, data), 0xF0F0_F0F0);
        assert_eq!(bus_write_word(Size::Word, data), 0x9EF0_9EF0);
        assert_eq!(bus_write_word(Size::Long, data), data);

        for (size, reads, writes) in [
            (Size::Byte, byte_reads, byte_writes),
            (Size::Word, half_reads, half_writes),
            (Size::Long, [old; 4], [data; 4]),
        ] {
            for endian in [ArmEndian::Little, ArmEndian::Big] {
                let indexes = match endian {
                    ArmEndian::Little => [0, 1, 2, 3],
                    ArmEndian::Big => [3, 2, 1, 0],
                };
                for (addr, index) in (0xABCD_1230..).zip(indexes) {
                    let req = CycleReq {
                        addr,
                        size,
                        kind: CycleKind::Write,
                        ..CycleReq::default()
                    };
                    assert_eq!(extract_read(old, size, addr, endian), reads[index]);
                    let lanes = req.lanes(endian);
                    assert_eq!(
                        merge_lanes(old, bus_write_word(size, data), lanes),
                        writes[index]
                    );
                }
            }
        }
    }

    #[test]
    fn all_lane_masks_expand_in_physical_byte_order() {
        let masks = [
            0x0000_0000,
            0x0000_00FF,
            0x0000_FF00,
            0x0000_FFFF,
            0x00FF_0000,
            0x00FF_00FF,
            0x00FF_FF00,
            0x00FF_FFFF,
            0xFF00_0000,
            0xFF00_00FF,
            0xFF00_FF00,
            0xFF00_FFFF,
            0xFFFF_0000,
            0xFFFF_00FF,
            0xFFFF_FF00,
            0xFFFF_FFFF,
        ];
        for (lanes, mask) in (0..).zip(masks) {
            assert_eq!(lane_write_mask(lanes), mask);
            assert_eq!(lane_write_mask(lanes | 0xF0), mask);
            assert_eq!(merge_lanes(0, u32::MAX, lanes), mask);
            assert_eq!(merge_lanes(u32::MAX, 0, lanes), !mask);
        }
    }

    struct Writer<'a> {
        bytes: &'a mut [u8],
        written: usize,
    }

    impl Put for Writer<'_> {
        fn put(&mut self, bytes: &[u8]) {
            let end = self.written + bytes.len();
            self.bytes[self.written..end].copy_from_slice(bytes);
            self.written = end;
        }
    }

    #[test]
    fn legacy_wire_lengths_function_codes_and_strobes_are_unchanged() {
        assert_eq!(CycleReq::WIRE_LEN, 30);
        assert_eq!(Transaction::WIRE_LEN, 80);

        for (size, strobes) in [
            (Size::Byte, [(true, false), (false, true)]),
            (Size::Word, [(true, true); 2]),
            (Size::Long, [(true, true); 2]),
        ] {
            for (addr, expected) in (0xABCD_1230..).zip(strobes) {
                let mut req = CycleReq {
                    addr,
                    size,
                    ..CycleReq::default()
                };
                assert_eq!(req.strobes(), expected);
                req.kind = CycleKind::Pin;
                assert_eq!(req.strobes(), (false, false));
            }
        }

        for fc in 0..8 {
            let record = Transaction::posted(CycleReq {
                fc,
                ..CycleReq::default()
            });
            let mut bytes = [0; Transaction::WIRE_LEN];
            let mut writer = Writer {
                bytes: &mut bytes,
                written: 0,
            };
            record.put(&mut writer);
            assert_eq!(writer.written, Transaction::WIRE_LEN);
            let mut restored = Transaction::default();
            let mut reader = bytes.as_slice();
            restored.get(&mut reader).unwrap();
            assert!(reader.is_empty());
            assert!(restored.is_valid());
            assert_eq!(restored, record);
            assert_eq!(restored.req().arm_meta(), ArmMeta::from_fc(fc));
        }
    }

    #[derive(Clone, Copy)]
    struct ChargeBus {
        until: u64,
        charges: u32,
    }

    impl Bus for ChargeBus {
        fn cycle(&mut self, _: &CycleReq) -> Access {
            panic!("internal work issued a transfer");
        }

        fn finish(&mut self, _: MasterId, _: u32) -> Finish {
            panic!("internal work retired a transfer");
        }

        fn abandon(&mut self, _: MasterId, _: u64) -> u64 {
            panic!("internal work abandoned a transfer");
        }

        fn dismiss(&mut self, _: MasterId, _: u64) {
            panic!("internal work dismissed a reset");
        }

        fn granted(&self, _: MasterId, _: u32) -> bool {
            false
        }

        fn until(&self) -> u64 {
            self.until
        }

        fn charge(&mut self, nominal: u16) -> u32 {
            assert_eq!(nominal, 1);
            self.charges += 1;
            3 + self.charges % 2
        }
    }

    #[test]
    fn internal_work_resumes_from_a_cut() {
        let start = ArmInternalWork::new(4, 0x1234_567B, true);
        let mut bus = ChargeBus {
            until: 30,
            charges: 0,
        };
        let budget = Limit {
            until: 30,
            steps: 4,
        };
        let mut uninterrupted = start;
        let mut uninterrupted_bus = bus;
        let mut end = 10;
        for (remaining, clocks) in [(3, 4), (2, 3), (1, 4), (0, 3)] {
            assert_eq!(
                uninterrupted.step(&mut uninterrupted_bus, end, budget),
                ArmInternalStep::Charged { clocks, remaining }
            );
            end += u64::from(clocks);
        }

        let mut work = start;
        let cut = Limit {
            until: 14,
            steps: 1,
        };
        assert_eq!(
            work.step(&mut bus, 10, cut),
            ArmInternalStep::Charged {
                clocks: 4,
                remaining: 3
            }
        );
        assert_eq!(work.step(&mut bus, 14, cut), ArmInternalStep::Stopped);
        assert_eq!(
            work.step(&mut bus, 14, Limit { steps: 0, ..budget }),
            ArmInternalStep::Stopped
        );
        bus.until = 14;
        assert_eq!(work.step(&mut bus, 14, budget), ArmInternalStep::Stopped);
        assert_eq!(bus.charges, 1);
        assert_eq!(
            work,
            ArmInternalWork::new(3, start.next_addr(), start.privileged())
        );

        let mut positional = [0; ArmInternalWork::WIRE_LEN];
        let mut file = [0; ArmInternalWork::FILE_LEN];
        work.put(&mut Writer {
            bytes: &mut positional,
            written: 0,
        });
        work.put_file(&mut Writer {
            bytes: &mut file,
            written: 0,
        });
        let mut from_positional = ArmInternalWork::default();
        let mut input = positional.as_slice();
        from_positional.get(&mut input).unwrap();
        assert!(input.is_empty());
        let mut from_file = ArmInternalWork::default();
        let mut input = file.as_slice();
        from_file.get_file(&mut input).unwrap();
        assert!(input.is_empty());

        bus.until = budget.until;
        for mut restored in [work, from_positional, from_file] {
            assert_eq!(restored, work);
            assert_eq!(restored.remaining(), 3);
            assert_eq!(restored.next_addr(), 0x1234_567B);
            assert!(restored.privileged());
            assert_eq!(restored.meta().to_fc(), 6);
            let mut resumed_bus = bus;
            let mut now = 14;
            for (remaining, clocks) in [(2, 3), (1, 4), (0, 3)] {
                assert_eq!(
                    restored.step(&mut resumed_bus, now, budget),
                    ArmInternalStep::Charged { clocks, remaining }
                );
                now += u64::from(clocks);
            }
            assert_eq!(now, end);
            assert_eq!(restored, uninterrupted);
            assert!(restored.is_done());
            assert_eq!(
                restored.step(
                    &mut resumed_bus,
                    now,
                    Limit {
                        until: now,
                        steps: 0
                    }
                ),
                ArmInternalStep::Done
            );
            assert_eq!(resumed_bus.charges, uninterrupted_bus.charges);
        }
    }
}

/// CPU context captured at an ARM7TDMI debugger observation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ArmDebugContext {
    pub pc: u32,
    pub cpsr: u32,
    pub sp: u32,
    pub args: [u32; 4],
}

/// Architectural flow observed by the GBA debugger. The observer never modifies
/// guest registers or substitutes for the firmware.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArmDebugEvent {
    Instruction {
        context: ArmDebugContext,
        opcode: u32,
    },
    Retired(ArmDebugContext),
    Call {
        caller: ArmDebugContext,
        target: u32,
        return_pc: u32,
    },
    Exception {
        caller: ArmDebugContext,
        vector: u32,
        return_pc: u32,
        swi: Option<u8>,
    },
}
