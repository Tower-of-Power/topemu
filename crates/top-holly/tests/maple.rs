// SPDX-License-Identifier: MPL-2.0
//! The Maple host, from §5.1 and §8.4.1.2 of the system architecture manual.

use top_holly::maple::{
    DELAY_UNIT_NS, MapleHost, Pattern, SB_MDAPRO, SB_MDEN, SB_MDST, SB_MDSTAR, SB_MDTSEL, SB_MMSEL,
    SB_MSHTCL, SB_MST, SB_MSYS, SB_MTXDAD, Step, TIMEOUT_UNIT_NS,
};
use top_holly::sb::{Interrupts, SB_ISTERR, SB_ISTNRM};

const TABLE: u32 = 0x0C40_0000;
const REPLY: u32 = 0x0C80_0000;
const LAST: u32 = 1 << 31;
const DONE: u32 = 1 << 12;

struct Bench {
    host: MapleHost,
    irq: Interrupts,
    /// The table in main memory, from [`TABLE`] on.
    memory: Vec<u32>,
}

impl Bench {
    /// Main memory permitted, table address set, not enabled.
    fn new(memory: &[u32]) -> Self {
        let mut bench = Self {
            host: MapleHost::default(),
            irq: Interrupts::default(),
            memory: memory.to_vec(),
        };
        bench.set(SB_MDAPRO, 0x6155_407F);
        bench.set(SB_MDSTAR, TABLE);
        bench
    }

    fn set(&mut self, offset: u32, value: u32) {
        self.host.write(offset, value, &mut self.irq);
    }

    fn started(memory: &[u32]) -> Self {
        let mut bench = Self::new(memory);
        bench.set(SB_MDEN, 1);
        bench.set(SB_MDST, 1);
        bench
    }

    /// Reads table words until something else happens.
    fn next(&mut self) -> Option<Step> {
        while let Some(Step::Word { address }) = self.host.step() {
            let index = usize::try_from((address - TABLE) / 4).expect("inside the table");
            self.host.word(self.memory[index], &mut self.irq);
        }
        self.host.step()
    }

    fn done(&mut self) {
        self.host.done(&mut self.irq);
    }

    fn normal(&self) -> Option<u32> {
        self.irq.read(SB_ISTNRM)
    }

    fn error(&self) -> Option<u32> {
        self.irq.read(SB_ISTERR)
    }
}

#[test]
fn reset_values() {
    let host = MapleHost::default();
    assert_eq!(host.read(SB_MSYS), 0x3A98_0000);
    assert_eq!(host.read(SB_MST), 0xFF);
    assert_eq!(host.read(SB_MMSEL), 1);
    assert_eq!(host.read(SB_MDTSEL), 0);
    assert_eq!(host.read(SB_MDEN), 0);
    assert_eq!(host.read(SB_MDST), 0);
    // 20 ns times 3A98 is 300 microseconds.
    assert_eq!(host.timeout() * TIMEOUT_UNIT_NS, 300_000);
    assert_eq!(host.bit_rate(), 2_000_000);
}

#[test]
fn manual_example_of_16_bytes() {
    // Port A, 16 bytes, last entry; the reply goes to 0C800000.
    let mut bench = Bench::started(&[0x8000_0003, REPLY, 1, 2, 3, 4]);
    assert_eq!(bench.host.read(SB_MDST), 1);
    assert_eq!(bench.host.read(SB_MST), LAST | 0xFF);
    assert_eq!(
        bench.next(),
        Some(Step::Frame {
            port: 0,
            address: TABLE + 8,
            words: 4,
            reply: Some(REPLY),
        })
    );
    assert_eq!(bench.normal(), Some(0));
    bench.done();
    assert_eq!(bench.host.step(), None);
    assert_eq!(bench.host.read(SB_MDST), 0);
    assert_eq!(bench.host.read(SB_MST), 0xFF);
    assert_eq!(bench.normal(), Some(DONE));
    assert_eq!(bench.error(), Some(0));
    assert_eq!(bench.host.read(SB_MTXDAD), TABLE);
}

#[test]
fn walks_the_ports_and_the_patterns() {
    let mut bench = Bench::started(&[
        0x0000_0000,
        REPLY,
        0xAA,
        0x0001_0300,
        0x0002_0700,
        0x8003_0001,
        REPLY + 0x20,
        0xBB,
        0xCC,
    ]);
    let frame = |port, word: u32, words, reply| {
        Some(Step::Frame {
            port,
            address: TABLE + word * 4,
            words,
            reply: Some(reply),
        })
    };
    assert_eq!(bench.next(), frame(0, 2, 1, REPLY));
    bench.done();
    let line = |port, pattern| Some(Step::Line { port, pattern });
    assert_eq!(bench.next(), line(1, Pattern::Reset));
    bench.done();
    assert_eq!(bench.next(), line(2, Pattern::Nop));
    bench.done();
    assert_eq!(bench.next(), frame(3, 7, 2, REPLY + 0x20));
    assert_eq!(bench.normal(), Some(0));
    bench.done();
    assert_eq!(bench.normal(), Some(DONE));
}

#[test]
fn length_field_counts_from_4_to_1024_bytes() {
    for (field, bytes) in [(0, 4), (1, 8), (0xFE, 1020), (0xFF, 1024)] {
        let mut bench = Bench::started(&[LAST | field, REPLY]);
        let Some(Step::Frame { words, .. }) = bench.next() else {
            panic!("no frame");
        };
        assert_eq!(words * 4, bytes);
    }
}

#[test]
fn light_gun_mode_ignores_entries_until_it_ends() {
    let mut bench = Bench::started(&[LAST | 0x0001_0200]);
    let line = |port, pattern| Some(Step::Line { port, pattern });
    assert_eq!(bench.next(), line(1, Pattern::LightGun));
    assert_eq!(bench.host.light_gun(), None);
    bench.done();
    assert_eq!(bench.host.light_gun(), Some(1));
    assert_eq!(bench.normal(), Some(DONE));

    bench.memory = vec![0, REPLY, 0xAA, 0x0001_0400, LAST, REPLY, 0xBB];
    bench.set(SB_MDST, 1);
    assert_eq!(bench.next(), line(1, Pattern::LightGunReturn));
    bench.done();
    assert_eq!(bench.host.light_gun(), None);
    assert!(matches!(
        bench.next(),
        Some(Step::Frame { address, .. }) if address == TABLE + 24
    ));
}

#[test]
fn abort_finishes_the_frame_without_an_interrupt() {
    let mut bench = Bench::started(&[0, REPLY, 0xAA, LAST, REPLY, 0xBB]);
    let frame = bench.next();
    bench.set(SB_MDEN, 0);
    assert_eq!(bench.host.step(), frame);
    assert_eq!(bench.host.read(SB_MDST), 1);
    bench.done();
    assert_eq!(bench.host.read(SB_MDST), 0);
    assert_eq!((bench.normal(), bench.error()), (Some(0), Some(0)));
}

#[test]
fn start_needs_enable_and_the_software_trigger() {
    let mut bench = Bench::new(&[LAST, REPLY, 0]);
    bench.set(SB_MDST, 1);
    assert_eq!(bench.host.read(SB_MDST), 0);
    bench.set(SB_MDTSEL, 1);
    bench.set(SB_MDEN, 1);
    bench.set(SB_MDST, 1);
    assert_eq!(bench.host.read(SB_MDST), 0);
    // The trigger and the system control register are locked while enabled.
    bench.set(SB_MDTSEL, 0);
    bench.set(SB_MSYS, 0);
    assert_eq!(bench.host.read(SB_MDTSEL), 1);
    assert_eq!(bench.host.read(SB_MSYS), 0x3A98_0000);
}

#[test]
fn vertical_blanking_starts_after_the_delay() {
    let mut bench = Bench::new(&[LAST, REPLY, 0]);
    bench.set(SB_MSYS, 0xC350_0104);
    bench.set(SB_MDTSEL, 1);
    bench.set(SB_MDEN, 1);
    // The manual: four units are 5.2 ms, C350 is 1 ms.
    assert_eq!(bench.host.delay() * DELAY_UNIT_NS, 5_200_000);
    assert_eq!(bench.host.timeout() * TIMEOUT_UNIT_NS, 1_000_000);
    assert_eq!(bench.host.bit_rate(), 1_000_000);
    assert!(bench.host.vblank_out(&mut bench.irq));
    assert_eq!(bench.host.read(SB_MDST), 1);
    assert_eq!(bench.host.read(SB_MST), 0xFF);
    assert_eq!(bench.host.step(), None);
    bench.host.vblank_in(&mut bench.irq);
    assert_eq!(bench.normal(), Some(0));
    bench.host.delay_over(&mut bench.irq);
    assert_eq!(bench.host.read(SB_MST), LAST | 0xFF);
    assert!(matches!(bench.next(), Some(Step::Frame { .. })));
    // Still active at the start of the next vertical blanking.
    bench.host.vblank_in(&mut bench.irq);
    assert_eq!(bench.normal(), Some(1 << 13));
    bench.done();
    assert_eq!(bench.normal(), Some((1 << 13) | DONE));
}

#[test]
fn single_trigger_waits_for_its_clear() {
    let mut bench = Bench::new(&[LAST, REPLY, 0]);
    bench.set(SB_MSYS, 0x3A98_1000);
    bench.set(SB_MDTSEL, 1);
    bench.set(SB_MDEN, 1);
    let starts = |bench: &mut Bench| {
        assert!(!bench.host.vblank_out(&mut bench.irq), "no delay is set");
        let started = bench.next().is_some();
        bench.done();
        started
    };
    assert!(starts(&mut bench));
    assert!(!starts(&mut bench));
    bench.set(SB_MSHTCL, 0);
    assert!(!starts(&mut bench));
    bench.set(SB_MSHTCL, 1);
    assert!(starts(&mut bench));
    // Selecting the trigger again arms it as well.
    bench.set(SB_MDEN, 0);
    bench.set(SB_MDTSEL, 0);
    bench.set(SB_MDTSEL, 1);
    bench.set(SB_MDEN, 1);
    assert!(starts(&mut bench));
    // Without the single trigger bit every blanking starts one.
    bench.set(SB_MDEN, 0);
    bench.set(SB_MSYS, 0x3A98_0000);
    bench.set(SB_MDEN, 1);
    assert!(starts(&mut bench) && starts(&mut bench));
}

#[test]
fn protection_ranges() {
    let illegal = 1 << 8;
    for (range, first, last) in [
        (0x0000, 0x0800_0000, 0x080F_FFE0),
        (0x007F, 0x0800_0000, 0x0FFF_FFE0),
        (0x407F, 0x0C00_0000, 0x0FFF_FFE0),
        (0x7F7F, 0x0FF0_0000, 0x0FFF_FFE0),
    ] {
        let mut bench = Bench::new(&[]);
        bench.set(SB_MDAPRO, 0x6155_0000 | range);
        for inside in [first, last] {
            bench.set(SB_MDSTAR, inside);
            assert_eq!(bench.error(), Some(0), "{range:04X}");
        }
        for outside in [first - 0x20, last + 0x20] {
            bench.set(SB_MDSTAR, outside);
            assert_eq!(bench.error(), Some(illegal), "{range:04X} {outside:08X}");
            bench.set(SB_MDEN, 1);
            bench.irq.write(SB_ISTERR, illegal);
            bench.set(SB_MDST, 1);
            assert_eq!(bench.error(), Some(illegal));
            assert_eq!(bench.host.read(SB_MDST), 0);
            bench.irq.write(SB_ISTERR, illegal);
        }
    }
    // Without the key the range stays.
    let mut bench = Bench::new(&[]);
    bench.set(SB_MDAPRO, 0x0000_0000);
    bench.set(SB_MDSTAR, 0x0C00_0000);
    assert_eq!(bench.error(), Some(0));
}

#[test]
fn reading_past_the_range_is_an_overrun() {
    let mut bench = Bench::new(&[]);
    bench.set(SB_MDAPRO, 0x6155_4040);
    bench.set(SB_MDSTAR, 0x0C0F_FFE0);
    bench.set(SB_MDEN, 1);
    bench.set(SB_MDST, 1);
    // Eight waiting entries fill the last 32 bytes.
    for entry in 0..8 {
        let address = 0x0C0F_FFE0 + entry * 4;
        assert_eq!(bench.host.step(), Some(Step::Word { address }));
        bench.host.word(0x0700, &mut bench.irq);
        bench.done();
    }
    assert_eq!(bench.host.step(), None);
    assert_eq!(bench.error(), Some(1 << 9));
    // Only the summary bit: no end interrupt.
    assert_eq!(bench.normal(), Some(LAST));
}

#[test]
fn reply_outside_the_range_is_not_stored() {
    let mut bench = Bench::started(&[LAST, 0x0400_0000, 0xAA]);
    assert!(matches!(
        bench.next(),
        Some(Step::Frame { reply: None, .. })
    ));
    bench.done();
    assert_eq!((bench.normal(), bench.error()), (Some(DONE), Some(0)));
}

#[test]
fn undefined_pattern_is_an_illegal_command() {
    for pattern in [1, 5, 6] {
        let mut bench = Bench::started(&[pattern << 8]);
        assert_eq!(bench.next(), None);
        assert_eq!(bench.error(), Some(1 << 11));
        assert_eq!(bench.normal(), Some(LAST));
    }
}
