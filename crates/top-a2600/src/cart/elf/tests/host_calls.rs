// SPDX-License-Identifier: MPL-2.0
//! Host-call, queue and timing tests (header section 10, "Host call tests"). A hand-driven 6507
//! stands in for the console: the tests feed the cartridge one bus cycle at a time with a fixed
//! address script and compare the queue, the drive and the bytes on the bus with the lists of
//! header section 4.4. The program is the scripted caller `caller.s`, whose script the tests
//! write into its data before the first cycle.

use alloc::{vec, vec::Vec};
use top_state::file::PowerOn;

use super::{CALLER, EXIDX_T0, RELOC_T0};
use crate::cart::elf::host::{FUNCTIONS, OVERBLANK};
use crate::cart::elf::run::{
    BLOCK_READ, ElfOptions, FaultCause, READ_DONE, READ_WAITING, Runtime, Stage,
};
use top_cortexm::Access;

const NTSC: u64 = 161_079_525;
const PAL: u64 = 159_610_272;
const PATH: [u8; 4] = [4, 0, 0, 0];
/// Address of the first result word of the caller.
const RESULTS: u32 = 0x0020_0500;

type Call = (u32, [u32; 4]);
/// (address, mask, value, release)
type Row = (u16, u16, u8, bool);

fn slot(name: &str) -> u32 {
    FUNCTIONS
        .iter()
        .position(|(known, _)| *known == name.as_bytes())
        .unwrap() as u32
}

fn call(name: &str, args: [u32; 4]) -> Call {
    ((0x1000 + 4 * slot(name)) | 1, args)
}

fn spin(count: u32) -> Call {
    (1, [count, 0, 0, 0])
}

fn drive(address: u16, value: u8) -> Row {
    (address, 0x1fff, value, false)
}

fn release(address: u16) -> Row {
    (address, 0x1fff, 0, true)
}

#[derive(Clone, Copy)]
enum Cycle {
    /// An opcode or operand fetch.
    Fetch,
    /// The data read of an instruction.
    Read,
    /// A write.
    Write,
}

#[derive(Debug, PartialEq, Eq)]
struct Out {
    drive: Option<u8>,
    byte: u8,
}

struct Rig {
    rt: Runtime,
    n: u64,
    tps: u64,
    residue: u8,
}

impl Rig {
    fn new(script: &[Call], fast: bool, tps: u64) -> Self {
        Self::with(CALLER, script, fast, tps)
    }

    fn with(image: &[u8], script: &[Call], fast: bool, tps: u64) -> Self {
        let options = ElfOptions { fast, tier1: true };
        let mut rt = Runtime::new(image, options, PATH, PowerOn::default()).unwrap();
        // Without the console-side start-up, so that the queue shows only the program's entries.
        rt.bare();
        let mut bytes = Vec::new();
        for (function, args) in script {
            bytes.extend_from_slice(&function.to_le_bytes());
            for word in args {
                bytes.extend_from_slice(&word.to_le_bytes());
            }
        }
        bytes.extend_from_slice(&[0; 20]);
        if image == CALLER {
            assert!(rt.data.write(0, &bytes));
        }
        Self {
            rt,
            n: 0,
            tps,
            residue: 0xff,
        }
    }

    /// Strobe tick of the next cycle: the first is the last tick of the first CPU cycle.
    fn at(&self) -> u64 {
        134 + 135 * self.n
    }

    /// One 6507 cycle at `address`, as the board runs it (`clock`, `address`, the drive, `read`
    /// or the device byte, `data`).
    fn cycle(&mut self, address: u16, kind: Cycle, device: u8) -> Out {
        self.rt.clock(self.at(), self.tps);
        self.rt.address(address);
        let drive = self.rt.drive();
        let answered = address & 0x1000 != 0 && !matches!(kind, Cycle::Write);
        let byte = if answered {
            self.rt.read(self.residue)
        } else {
            device | drive.unwrap_or(0)
        };
        self.rt.data(address, matches!(kind, Cycle::Read), byte);
        self.residue = byte;
        self.n += 1;
        Out { drive, byte }
    }

    /// A cycle that matches no queued address.
    fn idle(&mut self) -> Out {
        self.cycle(0x0800, Cycle::Write, 0)
    }

    fn rows(&self) -> Vec<Row> {
        (0..self.rt.queue.len())
            .map(|i| {
                let e = self.rt.queue.get(i).unwrap();
                (e.address, e.mask, e.value, e.release)
            })
            .collect()
    }

    fn word(&self, address: u32) -> u32 {
        let byte = |i| u32::from(self.rt.memory(address + i).unwrap());
        byte(0) | byte(1) << 8 | byte(2) << 16 | byte(3) << 24
    }
}

#[test]
#[allow(clippy::too_many_lines, reason = "one table lists every function")]
fn every_function_queues_the_bytes_of_its_instruction() {
    let jsr_release: Row = (0, 0x1000, 0, true);
    let cases: Vec<(&str, [u32; 4], Vec<Row>, u16)> = vec![
        (
            "vcsLda2",
            [5, 0, 0, 0],
            vec![drive(0x1000, 0xa9), drive(0x1001, 5)],
            0x1002,
        ),
        (
            "vcsLdx2",
            [6, 0, 0, 0],
            vec![drive(0x1000, 0xa2), drive(0x1001, 6)],
            0x1002,
        ),
        (
            "vcsLdy2",
            [7, 0, 0, 0],
            vec![drive(0x1000, 0xa0), drive(0x1001, 7)],
            0x1002,
        ),
        (
            "vcsLdaForBusStuff2",
            [9, 9, 9, 9],
            vec![drive(0x1000, 0xa9), drive(0x1001, 0)],
            0x1002,
        ),
        (
            "vcsLdxForBusStuff2",
            [9, 9, 9, 9],
            vec![drive(0x1000, 0xa2), drive(0x1001, 0)],
            0x1002,
        ),
        (
            "vcsLdyForBusStuff2",
            [9, 9, 9, 9],
            vec![drive(0x1000, 0xa0), drive(0x1001, 0)],
            0x1002,
        ),
        (
            "vcsSta3",
            [0x09, 0, 0, 0],
            vec![drive(0x1000, 0x85), drive(0x1001, 9), release(9)],
            0x1002,
        ),
        (
            "vcsStx3",
            [0x80, 0, 0, 0],
            vec![drive(0x1000, 0x86), drive(0x1001, 0x80), release(0x80)],
            0x1002,
        ),
        (
            "vcsSty3",
            [0x80, 0, 0, 0],
            vec![drive(0x1000, 0x84), drive(0x1001, 0x80), release(0x80)],
            0x1002,
        ),
        (
            "vcsSax3",
            [0x80, 0, 0, 0],
            vec![drive(0x1000, 0x87), drive(0x1001, 0x80), release(0x80)],
            0x1002,
        ),
        (
            "vcsSta4",
            [0x0296, 0, 0, 0],
            vec![
                drive(0x1000, 0x8d),
                drive(0x1001, 0x96),
                drive(0x1002, 2),
                release(0x0296),
            ],
            0x1003,
        ),
        (
            "vcsStx4",
            [0x0296, 0, 0, 0],
            vec![
                drive(0x1000, 0x8e),
                drive(0x1001, 0x96),
                drive(0x1002, 2),
                release(0x0296),
            ],
            0x1003,
        ),
        (
            "vcsSty4",
            [0x0296, 0, 0, 0],
            vec![
                drive(0x1000, 0x8c),
                drive(0x1001, 0x96),
                drive(0x1002, 2),
                release(0x0296),
            ],
            0x1003,
        ),
        (
            "vcsWrite5",
            [0x80, 0x5a, 0, 0],
            vec![
                drive(0x1000, 0xa9),
                drive(0x1001, 0x5a),
                drive(0x1002, 0x85),
                drive(0x1003, 0x80),
                release(0x80),
            ],
            0x1004,
        ),
        (
            "vcsWrite6",
            [0x0296, 7, 0, 0],
            vec![
                drive(0x1000, 0xa9),
                drive(0x1001, 7),
                drive(0x1002, 0x8d),
                drive(0x1003, 0x96),
                drive(0x1004, 2),
                release(0x0296),
            ],
            0x1005,
        ),
        // Write stuffing: the value is driven at the write address and nothing is released.
        (
            "vcsWrite3",
            [0x09, 0x2e, 0, 0],
            vec![drive(0x1000, 0x85), drive(0x1001, 9), drive(9, 0x2e)],
            0x1002,
        ),
        (
            "vcsWrite4",
            [0x0296, 7, 0, 0],
            vec![
                drive(0x1000, 0x8d),
                drive(0x1001, 0x96),
                drive(0x1002, 2),
                drive(0x0296, 7),
            ],
            0x1003,
        ),
        (
            "vcsJmp3",
            [0; 4],
            vec![drive(0x1000, 0x4c), drive(0x1001, 0), drive(0x1002, 0x10)],
            0x1000,
        ),
        ("vcsNop2", [0; 4], vec![drive(0x1000, 0xea)], 0x1001),
        ("vcsNop2n", [3, 0, 0, 0], vec![drive(0x1000, 0xea)], 0x1003),
        ("vcsNop2n", [0, 0, 0, 0], vec![], 0x1000),
        ("vcsTxs2", [0; 4], vec![drive(0x1000, 0x9a)], 0x1001),
        (
            "vcsJsr6",
            [0x1234, 0, 0, 0],
            vec![
                drive(0x1000, 0x20),
                drive(0x1001, 0x34),
                jsr_release,
                drive(0x1002, 0x12),
            ],
            0x1234,
        ),
        (
            "vcsPha3",
            [0; 4],
            vec![drive(0x1000, 0x48), jsr_release],
            0x1001,
        ),
        (
            "vcsPhp3",
            [0; 4],
            vec![drive(0x1000, 0x08), jsr_release],
            0x1001,
        ),
        (
            "vcsPla4",
            [0; 4],
            vec![drive(0x1000, 0x68), jsr_release],
            0x1001,
        ),
        (
            "vcsPlp4",
            [0; 4],
            vec![drive(0x1000, 0x28), jsr_release],
            0x1001,
        ),
        (
            "vcsJmpToRam3",
            [0x0080, 0, 0, 0],
            vec![
                drive(0x1000, 0x4c),
                drive(0x1001, 0x80),
                drive(0x1002, 0),
                release(0x80),
            ],
            0x1003,
        ),
        (
            "vcsStartOverblank",
            [0; 4],
            vec![
                drive(0x1000, 0x4c),
                drive(0x1001, 0x80),
                drive(0x1002, 0),
                release(0x80),
            ],
            0x1003,
        ),
        // The polling read of $FFFF finds the $00, and the release is at the branch after it.
        (
            "vcsEndOverblank",
            [0; 4],
            vec![drive(0x1fff, 0), release(0x00ac)],
            0x1000,
        ),
    ];
    for (name, args, rows, next) in cases {
        let mut rig = Rig::new(&[call(name, args)], false, NTSC);
        let out = rig.idle();
        assert_eq!(out.drive, None, "{name}");
        assert_eq!(rig.rows(), rows, "{name}");
        assert_eq!(rig.rt.st.next, next, "{name}: next sequential address");
    }
}

#[test]
fn the_overblank_copy_writes_every_byte_to_riot_ram() {
    let mut rig = Rig::new(&[call("vcsCopyOverblankToRiotRam", [0; 4])], false, NTSC);
    rig.idle();
    let rows = rig.rows();
    assert_eq!(rows.len(), 49 * 5);
    for (i, byte) in OVERBLANK.into_iter().enumerate() {
        let at = 0x1000 + 4 * i as u16;
        let zp = 0x80 + i as u16;
        assert_eq!(
            rows[5 * i..5 * i + 5],
            [
                drive(at, 0xa9),
                drive(at + 1, byte),
                drive(at + 2, 0x85),
                drive(at + 3, zp as u8),
                release(zp),
            ],
            "byte {i}"
        );
    }
    assert_eq!(rig.rt.st.next, 0x1000 + 196);
}

#[test]
fn the_sequential_counter_restarts_after_a_jump() {
    // vcsJmp3 leaves the counter at $1000, so the NOP lands on the address of the JMP's first
    // byte, not the last: no coalescing. A second Nop2n(1) after Nop2n(1) is the same address
    // only when the counter did not move, which it did.
    let mut rig = Rig::new(
        &[
            call("vcsNop2", [0; 4]),
            call("vcsJmp3", [0; 4]),
            call("vcsNop2", [0; 4]),
        ],
        false,
        NTSC,
    );
    rig.idle();
    assert_eq!(
        rig.rows(),
        [
            drive(0x1000, 0xea),
            drive(0x1001, 0x4c),
            drive(0x1002, 0),
            drive(0x1003, 0x10),
            // The counter is $1000 again, after the JMP, and the last entry is $1003.
            drive(0x1000, 0xea),
        ]
    );
}

#[test]
fn the_drive_follows_the_queue_and_a_release_comes_before_the_data() {
    // LDA #5, STA COLUBK.
    let mut rig = Rig::new(
        &[call("vcsLda2", [5, 0, 0, 0]), call("vcsSta3", [9, 0, 0, 0])],
        false,
        NTSC,
    );
    let steps = [
        (0x1000, Cycle::Fetch, 0xa9),
        (0x1001, Cycle::Fetch, 0x05),
        (0x1002, Cycle::Fetch, 0x85),
        (0x1003, Cycle::Fetch, 0x09),
    ];
    for (address, kind, expected) in steps {
        let out = rig.cycle(address, kind, 0xff);
        assert_eq!(out.drive, Some(expected), "{address:#x}");
        assert_eq!(out.byte, expected, "{address:#x}");
    }
    // The write cycle: the release is consumed before the data is formed, so the console's own
    // byte reaches the bus untouched.
    let out = rig.cycle(0x0009, Cycle::Write, 0x2e);
    assert_eq!(
        out,
        Out {
            drive: None,
            byte: 0x2e
        }
    );
    assert!(rig.rows().is_empty());
    assert_eq!(rig.rt.debug().late_cycles, 0);
}

#[test]
fn a_nop_sled_keeps_driving_without_matching_entries() {
    let mut rig = Rig::new(&[call("vcsNop2n", [3, 0, 0, 0])], false, NTSC);
    // One entry for three NOPs: the drive persists over the two addresses that match nothing.
    for address in [0x1000, 0x1001, 0x1002, 0x1003, 0x1004] {
        let out = rig.cycle(address, Cycle::Fetch, 0xff);
        assert_eq!(out.byte, 0xea, "{address:#x}");
    }
    // Open bus with no drive: the previous byte stays on the bus.
    let mut quiet = Rig::new(&[], false, NTSC);
    let first = quiet.cycle(0x1000, Cycle::Fetch, 0xff);
    assert_eq!(
        first,
        Out {
            drive: None,
            byte: 0xff
        }
    );
}

#[test]
fn the_stack_functions_release_on_the_first_access_with_a12_low() {
    let mut rig = Rig::new(&[call("vcsJsr6", [0x1234, 0, 0, 0])], false, NTSC);
    let mut seen = Vec::new();
    // JSR: opcode, low byte, the stack dummy read, two pushes, the high byte.
    for (address, kind, device) in [
        (0x1000, Cycle::Fetch, 0xff),
        (0x1001, Cycle::Fetch, 0xff),
        (0x01ff, Cycle::Read, 0x77),
        (0x01ff, Cycle::Write, 0x10),
        (0x01fe, Cycle::Write, 0x02),
        (0x1002, Cycle::Fetch, 0xff),
    ] {
        seen.push(rig.cycle(address, kind, device).byte);
    }
    assert_eq!(seen, [0x20, 0x34, 0x77, 0x10, 0x02, 0x12]);
    assert_eq!(rig.rt.st.next, 0x1234);
}

#[test]
fn reads_block_the_arm_until_the_6507_has_read_the_address() {
    for (name, cycles) in [("vcsRead6", 6), ("vcsRead4", 4)] {
        let mut rig = Rig::new(&[call(name, [0x0080, 0, 0, 0])], false, NTSC);
        rig.idle();
        assert_eq!(rig.rt.st.block, BLOCK_READ, "{name}");
        assert_eq!(rig.rt.st.read_state, READ_WAITING);
        assert_eq!(
            rig.rows(),
            [
                drive(0x1000, 0xad),
                drive(0x1001, 0x80),
                drive(0x1002, 0),
                release(0x80)
            ]
        );
        // LDA $0080: the three bytes, then the read of RAM, which the queue's release freed.
        let mut count = 1;
        for (address, kind, device) in [
            (0x1000, Cycle::Fetch, 0xff),
            (0x1001, Cycle::Fetch, 0xff),
            (0x1002, Cycle::Fetch, 0xff),
        ] {
            rig.cycle(address, kind, device);
            count += 1;
        }
        assert_eq!(
            rig.rt.st.read_state, READ_WAITING,
            "still waiting before the read"
        );
        let out = rig.cycle(0x0080, Cycle::Read, 0x5a);
        count += 1;
        assert_eq!(
            out,
            Out {
                drive: None,
                byte: 0x5a
            }
        );
        assert_eq!(rig.rt.st.read_state, READ_DONE);
        assert_eq!(rig.rt.st.block, 0);
        if name == "vcsRead6" {
            // The NOP: queued when the Arm resumes, driven at the next sequential address.
            let out = rig.cycle(0x1003, Cycle::Fetch, 0xff);
            count += 1;
            assert_eq!(out.byte, 0xea);
            rig.cycle(0x1004, Cycle::Fetch, 0xff);
            count += 1;
        } else {
            rig.cycle(0x1003, Cycle::Fetch, 0xff);
            count += 1;
            assert!(rig.rows().is_empty());
        }
        assert_eq!(
            rig.word(RESULTS),
            0x5a,
            "{name}: the byte on the bus is the result"
        );
        assert!(count >= cycles, "{name}: {count} cycles driven");
    }
}

#[test]
fn a_queue_of_ten_stops_the_arm() {
    let script: Vec<Call> = (0..7).map(|i| call("vcsLda2", [i, 0, 0, 0])).collect();
    let mut rig = Rig::new(&script, false, NTSC);
    rig.idle();
    assert_eq!(rig.rt.queue.len(), 10, "five calls fill the queue");
    // A consumed entry lets the Arm run once more, and it stops again at ten or more.
    rig.cycle(0x1000, Cycle::Fetch, 0xff);
    assert_eq!(rig.rt.queue.len(), 9);
    rig.cycle(0x1001, Cycle::Fetch, 0xff);
    assert_eq!(rig.rt.queue.len(), 10);
}

#[test]
fn a_late_arm_loses_the_bus_until_its_entry_is_due() {
    // Fast profile: one instruction is one cycle at 300 MHz, so the stamp is exact. The script
    // is the spin and the call, and the host call is reached after 22 + 2n instructions.
    for tps in [NTSC, PAL] {
        let n = 1000_u32;
        let mut rig = Rig::new(&[spin(n), call("vcsLda2", [5, 0, 0, 0])], true, tps);
        let stamp = (22 + 2 * i128::from(n)) * i128::from(tps);
        let mut consumed = None;
        for k in 0..64_u64 {
            let out = rig.cycle(0x1000, Cycle::Fetch, 0xff);
            if out.drive.is_some() {
                consumed = Some(k);
                break;
            }
            // The head that exists but is not due leaves the bus as it was.
            assert_eq!(out.byte, 0xff);
        }
        let k = consumed.expect("the entry becomes due");
        let strobe = |cycle: u64| i128::from(134 + 135 * cycle) * 300_000_000;
        assert!(strobe(k) >= stamp, "{tps}: due");
        assert!(strobe(k - 1) < stamp, "{tps}: not due one cycle earlier");
        // The Arm's clock now reads the bus time of the consumption.
        assert_eq!(rig.rt.offset_units(), strobe(k) - stamp, "{tps}: offset");
        assert!(rig.rt.debug().late_cycles >= 1, "{tps}: late cycles");
    }
}

#[test]
fn arm_time_counts_retired_cycles_in_exact_units_at_both_clocks() {
    for (fast, hz) in [(false, 168_000_000_i128), (true, 300_000_000)] {
        for tps in [NTSC, PAL] {
            let mut rig = Rig::new(&[spin(100), call("vcsLda2", [1, 0, 0, 0])], fast, tps);
            rig.idle();
            let debug = rig.rt.debug();
            assert!(debug.arm_cycles > 100);
            // core_time is the cycles the core retired times H, with no rounding.
            assert_eq!(
                rig.rt.core_time_units(),
                i128::from(debug.arm_cycles) * i128::from(tps)
            );
            // A 6507 cycle is 135 x ARM_HZ units: the run ends with the Arm six cycles ahead of
            // the strobe, or at the first instruction past it.
            let strobe = i128::from(rig.at() - 135) * hz;
            assert!(rig.rt.arm_time_units() >= strobe + 6 * 135 * hz || rig.rt.queue.len() >= 10);
        }
    }
}

#[test]
fn a_new_tick_rate_keeps_every_time_a_duration() {
    let mut rig = Rig::new(&[call("vcsLda2", [5, 0, 0, 0])], true, NTSC);
    rig.idle();
    let cycles = i128::from(rig.rt.debug().arm_cycles);
    let stamp = rig.rt.queue.front().unwrap().stamp;
    assert_eq!(stamp % i128::from(NTSC), 0);
    // Only the clock call: a change of H rescales core time, offset and the queued stamps.
    rig.rt.clock(rig.at(), PAL);
    assert_eq!(rig.rt.core_time_units(), cycles * i128::from(PAL));
    assert_eq!(rig.rt.offset_units(), 0);
    assert_eq!(
        rig.rt.queue.front().unwrap().stamp,
        stamp / i128::from(NTSC) * i128::from(PAL)
    );
}

#[test]
fn unsupported_host_functions_are_program_faults() {
    for name in [
        "vcsPla4Ex",
        "vcsPlp4Ex",
        "vcsWaitForAddress",
        "injectDmaData",
    ] {
        let mut rig = Rig::new(
            &[call("vcsLda2", [1, 0, 0, 0]), call(name, [0; 4])],
            false,
            NTSC,
        );
        rig.idle();
        let debug = rig.rt.debug();
        let fault = debug.fault.expect(name);
        assert_eq!(
            fault.cause,
            FaultCause::UnsupportedHostFunction(slot(name) as u8)
        );
        assert_eq!(debug.stage, Stage::Faulted);
        // The drive is released, the queue is emptied, the 6507 continues on open bus.
        assert!(!debug.driving);
        assert_eq!(debug.queue_len, 0);
        // Open bus: a read with A12 high returns the previous bus value, which the idle cycle
        // left as the console's own byte.
        let previous = rig.residue;
        let out = rig.cycle(0x1000, Cycle::Fetch, 0xff);
        assert_eq!(
            out,
            Out {
                drive: None,
                byte: previous
            }
        );
    }
}

#[test]
fn library_functions_work_on_the_program_memory() {
    let data = 0x0020_0700;
    let mut rig = Rig::new(
        &[
            call("memset", [data, 0xab, 4, 0]),
            call("memcpy", [data + 0x10, data, 4, 0]),
            // A store into text is ignored and counted, and does not fault.
            call("memset", [0x0010_0000, 1, 3, 0]),
            call("vcsIsNvBusy", [0; 4]),
            call("vcsInitNvStore", [0; 4]),
            call("vcsWriteNvChunk", [0; 4]),
            call("vcsProcessNvStoreEvents", [0; 4]),
        ],
        false,
        NTSC,
    );
    rig.idle();
    assert_eq!(rig.rt.debug().fault, None);
    for i in 0..4 {
        assert_eq!(rig.rt.memory(data + i), Some(0xab));
        assert_eq!(rig.rt.memory(data + 0x10 + i), Some(0xab));
    }
    assert_eq!(rig.rt.memory(data + 4), Some(0));
    assert_eq!(rig.rt.debug().ignored_writes, 3);
    assert_eq!(rig.word(RESULTS), data, "memset returns its destination");
    assert_eq!(
        rig.word(RESULTS + 4),
        data + 0x10,
        "memcpy returns its destination"
    );
    assert_eq!(rig.word(RESULTS + 12), 0, "the storage stays idle");
    // Nothing was queued for the 6507.
    assert!(rig.rows().is_empty());
}

#[test]
fn a_library_call_outside_the_regions_faults() {
    let mut rig = Rig::new(&[call("memset", [0x0050_0000, 1, 4, 0])], false, NTSC);
    rig.idle();
    assert_eq!(
        rig.rt.debug().fault.unwrap().cause,
        FaultCause::Unmapped {
            address: 0x0050_0000,
            access: Access::Write
        }
    );
    let mut rig = Rig::new(
        &[call("memcpy", [0x0020_0700, 0xf000_0010, 4, 0])],
        false,
        NTSC,
    );
    rig.idle();
    assert_eq!(
        rig.rt.debug().fault.unwrap().cause,
        FaultCause::Peripheral {
            address: 0xf000_0010
        }
    );
}

#[test]
fn randint_is_deterministic_and_never_negative() {
    let run = |seed: u64| {
        let power = PowerOn {
            seed,
            ..PowerOn::default()
        };
        let mut rt = Runtime::new(CALLER, ElfOptions::default(), PATH, power).unwrap();
        rt.bare();
        let mut bytes = Vec::new();
        for _ in 0..3 {
            let (function, args) = call("randint", [0; 4]);
            bytes.extend_from_slice(&function.to_le_bytes());
            for word in args {
                bytes.extend_from_slice(&word.to_le_bytes());
            }
        }
        assert!(rt.data.write(0, &bytes));
        let mut rig = Rig {
            rt,
            n: 0,
            tps: NTSC,
            residue: 0xff,
        };
        rig.idle();
        [
            rig.word(RESULTS),
            rig.word(RESULTS + 4),
            rig.word(RESULTS + 8),
        ]
    };
    let a = run(1);
    assert_eq!(a, run(1));
    assert_ne!(a, run(2));
    assert!(a.iter().all(|&v| v <= 0x7fff_ffff));
    assert!(a[0] != a[1] && a[1] != a[2]);
}

#[test]
fn elf_main_gets_the_argument_block_and_the_return_sentinel() {
    for (tps, video) in [(NTSC, 0_u32), (PAL, 1)] {
        let mut rig = Rig::with(EXIDX_T0, &[], false, tps);
        rig.idle();
        // `elf_main` is BX LR: it returns to the sentinel, which is a program fault.
        let fault = rig.rt.debug().fault.unwrap();
        assert_eq!(fault.cause, FaultCause::ReturnedFromMain);
        // SP is the stack top minus 24, R0 points at the block, LR is the sentinel.
        assert_eq!(fault.registers[13], 0xbfe8);
        assert_eq!(fault.registers[0], 0xbfe8);
        assert_eq!(fault.registers[14], 0xffff_dead);
        // Block: type, Arm clock in Hz, feature flags and three reserved words.
        assert_eq!(rig.word(0xbfe8), video);
        assert_eq!(rig.word(0xbfec), 168_000_000);
        for offset in [8, 12, 16, 20] {
            assert_eq!(rig.word(0xbfe8 + offset), 0);
        }
    }
}

#[test]
fn init_functions_run_before_main_and_a_zero_entry_is_skipped() {
    // pre-init `first`, init `second`, a zero pointer, then `elf_main`: BL vcsNop2, BL helper
    // (which sets R0 to 1), BX LR (the return from main). A fault empties the queue, so the
    // evidence that every call ran is the register file at the fault.
    let mut rig = Rig::with(RELOC_T0, &[], false, NTSC);
    rig.idle();
    assert_eq!(rig.rt.init_functions(), [0x0010_0011, 0x0010_0013, 0]);
    let fault = rig.rt.debug().fault.unwrap();
    assert_eq!(fault.cause, FaultCause::ReturnedFromMain);
    assert_eq!(fault.registers[0], 1);
}

#[test]
fn a_restored_cartridge_continues_like_the_original() {
    let script = [
        call("vcsLda2", [5, 0, 0, 0]),
        spin(50),
        call("vcsSta3", [9, 0, 0, 0]),
        call("vcsRead6", [0x80, 0, 0, 0]),
        call("vcsLda2", [7, 0, 0, 0]),
    ];
    let mut original = Rig::new(&script, false, NTSC);
    original.idle();
    original.cycle(0x1000, Cycle::Fetch, 0xff);
    let mut saved = Vec::new();
    original
        .rt
        .blocks(|block| saved.push(block.bytes().to_vec()));
    let mut copy = Rig::new(&script, false, NTSC);
    let mut blocks = saved.iter();
    copy.rt
        .blocks_mut(|block| assert!(block.write(0, blocks.next().unwrap())));
    copy.rt.restore();
    copy.n = original.n;
    copy.residue = original.residue;
    assert_eq!(original.rt.debug(), copy.rt.debug());
    assert_eq!(original.rows(), copy.rows());
    for (address, kind, device) in [
        (0x1001, Cycle::Fetch, 0xff),
        (0x1002, Cycle::Fetch, 0xff),
        (0x1003, Cycle::Fetch, 0xff),
        (0x0009, Cycle::Write, 0x05),
        (0x1004, Cycle::Fetch, 0xff),
        (0x1005, Cycle::Fetch, 0xff),
        (0x1006, Cycle::Fetch, 0xff),
        (0x0080, Cycle::Read, 0x33),
        (0x1007, Cycle::Fetch, 0xff),
        (0x1008, Cycle::Fetch, 0xff),
    ] {
        assert_eq!(
            original.cycle(address, kind, device),
            copy.cycle(address, kind, device),
            "{address:#x}"
        );
        assert_eq!(original.rt.debug(), copy.rt.debug(), "{address:#x}");
    }
}
