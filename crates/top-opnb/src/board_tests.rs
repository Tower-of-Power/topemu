// SPDX-License-Identifier: MPL-2.0
//! Board-contract fixtures for the shared chip (I-NG-SHARE1, #872).
//!
//! Every expected value is written out by hand from the chip header (sections
//! 1 to 4 and 8.1), in raw ticks, and never read back from the code under
//! test. Neo Geo CD has 882 ticks per YM input clock (its 8,056,000 Hz input
//! on a 7,105,392,000 Hz grid), and the chip divides that clock by 32 for the
//! SSG counter, by 144 for the FM and Timer A update and by 432 for the
//! ADPCM-A nibble.

extern crate alloc;

use super::*;
use alloc::vec::Vec;

const YM: u64 = 882;
const SSG: u64 = 32 * YM;
const FM: u64 = 144 * YM;
const ADPCM: u64 = 432 * YM;
const NO_PCM: &[u8] = &[];

fn reg(chip: &mut Opnb, bank: u8, address: u8, data: u8) {
    chip.write(4 + 2 * bank, address);
    chip.write(5 + 2 * bank, data);
}

fn run_to(chip: &mut Opnb, at: u64) {
    while chip.next() < at {
        let edge = chip.next();
        chip.service(edge, &[]);
    }
}

#[test]
fn cd_update_periods_in_ticks() {
    assert_eq!((SSG, FM, ADPCM), (28_224, 127_008, 381_024));
    assert_eq!(
        (FM_PERIOD, SSG_PERIOD, ADPCM_PERIOD),
        (127_008, 28_224, 381_024)
    );
    let mut chip = Opnb::power_on(0);
    let mut edges = Vec::new();
    while chip.next() <= 127_008 {
        let at = chip.next();
        let stems = chip.service(at, &[]);
        edges.push((at, stems.ssg.is_some(), stems.dac.is_some()));
    }
    assert_eq!(
        edges,
        [
            (28_224, true, false),
            (56_448, true, false),
            (84_672, true, false),
            (112_896, true, false),
            (127_008, false, true),
        ]
    );
    // Power-on edges are one period after the origin, so a later origin shifts them.
    let chip = Opnb::power_on(1_000);
    assert_eq!(chip.next(), 1_000 + 28_224);
}

#[test]
fn cd_continuation_is_valid_within_one_period() {
    let chip = Opnb::power_on(0);
    assert!(chip.valid_at(0));
    assert!(chip.valid_at(28_224));
    assert!(!chip.valid_at(28_225));
    assert!(!chip.valid_at(127_009));
}

/// Timer A counts FM updates, and its flag is a sticky request that the board
/// sees on the IRQ line until `$27` bit 4 resets it. A preload of 1,023 makes
/// the first expiry one update after the load.
#[test]
fn timer_a_irq_rises_at_the_update_edge_and_clears_by_the_reset_bit() {
    let mut chip = Opnb::power_on(0);
    reg(&mut chip, 0, 0x24, 0xff);
    reg(&mut chip, 0, 0x25, 3);
    reg(&mut chip, 0, 0x27, 0x05);
    run_to(&mut chip, 127_008 - 1);
    assert!(!chip.irq());
    assert_eq!(chip.read(4) & 3, 0);
    chip.service(127_008, &[]);
    assert!(chip.irq());
    assert_eq!(chip.read(4) & 3, 1);
    // The flag is sticky until the reset bit is written.
    run_to(&mut chip, 200_000);
    assert!(chip.irq());
    reg(&mut chip, 0, 0x27, 0x15);
    assert!(!chip.irq());
    assert_eq!(chip.read(4) & 3, 0);
    // The counter keeps running, so the next update raises it again.
    run_to(&mut chip, 254_016 - 1);
    assert!(!chip.irq());
    chip.service(254_016, &[]);
    assert!(chip.irq());
}

/// A board input clock that no board has: 5 ticks per YM clock, so every
/// period differs from the CD one. The FM update is 144 x 5 = 720 ticks, the SSG
/// step 32 x 5 = 160 and the ADPCM-A nibble 432 x 5 = 2,160.
fn synthetic() -> YmClock {
    YmClock::new(DomainId::Md, 5)
}

#[test]
fn a_board_clock_scales_every_period() {
    let clock = synthetic();
    assert_eq!(
        (
            clock.ticks(),
            clock.fm_period(),
            clock.ssg_period(),
            clock.adpcm_period()
        ),
        (5, 720, 160, 2_160)
    );
    assert_eq!(
        (
            YmClock::NGCD.fm_period(),
            YmClock::NGCD.ssg_period(),
            YmClock::NGCD.adpcm_period()
        ),
        (127_008, 28_224, 381_024)
    );
    let mut chip = Opnb::power_on_with(clock, 0);
    let mut edges = Vec::new();
    while chip.next() <= 720 {
        let at = chip.next();
        let stems = chip.service_with(clock, at, NO_PCM);
        edges.push((at, stems.ssg.is_some(), stems.dac.is_some()));
    }
    assert_eq!(
        edges,
        [
            (160, true, false),
            (320, true, false),
            (480, true, false),
            (640, true, false),
            (720, false, true),
        ]
    );
}

/// Timer A on a board clock: a preload of 1,023 expires on the first FM update,
/// 720 ticks here, and the flag is a sticky request until `$27` bit 4 resets it.
#[test]
fn timer_a_irq_follows_the_board_update_edge() {
    let clock = synthetic();
    let mut chip = Opnb::power_on_with(clock, 0);
    reg(&mut chip, 0, 0x24, 0xff);
    reg(&mut chip, 0, 0x25, 3);
    reg(&mut chip, 0, 0x27, 0x05);
    while chip.next() < 719 {
        let at = chip.next();
        chip.service_with(clock, at, NO_PCM);
    }
    assert!(!chip.irq());
    chip.service_with(clock, 720, NO_PCM);
    assert!(chip.irq());
    assert_eq!(chip.read(4) & 3, 1);
    reg(&mut chip, 0, 0x27, 0x15);
    assert!(!chip.irq());
    // The counter keeps running: the next update is at 1,440.
    while chip.next() < 1_439 {
        let at = chip.next();
        chip.service_with(clock, at, NO_PCM);
    }
    assert!(!chip.irq());
    chip.service_with(clock, 1_440, NO_PCM);
    assert!(chip.irq());
}

#[test]
fn continuation_validity_follows_the_board_clock() {
    let chip = Opnb::power_on_with(synthetic(), 0);
    assert!(chip.valid_at_with(synthetic(), 0));
    assert!(chip.valid_at_with(synthetic(), 160));
    assert!(!chip.valid_at_with(synthetic(), 161));
    // A CD-clock continuation is 127,008 ticks from its first update, which is
    // far beyond one period on the board clock.
    let cd = Opnb::power_on(0);
    assert!(cd.valid_at(0));
    assert!(!cd.valid_at_with(synthetic(), 0));
}

/// Spec section 8.1 time grid: a time of another grid is rejected, not read
/// as a tick count.
#[test]
fn a_foreign_time_is_rejected() {
    let rejected = ForeignDomain {
        expected: DomainId::Ngcd,
        found: DomainId::Md,
    };
    assert_eq!(YmClock::NGCD.edge(Time::ngcd(9)), Ok(9));
    assert_eq!(YmClock::NGCD.edge(Time::md(9)), Err(rejected));
    assert_eq!(synthetic().edge(Time::md(9)), Ok(9));
    assert_eq!(
        synthetic().edge(Time::ngcd(9)),
        Err(ForeignDomain {
            expected: DomainId::Md,
            found: DomainId::Ngcd
        })
    );
}

/// A bus that records every address the chip asks for.
#[derive(Default)]
struct Recording {
    a: core::cell::RefCell<Vec<u32>>,
    b: core::cell::RefCell<Vec<u32>>,
}

impl PcmBus for Recording {
    fn read_a(&self, address: u32) -> u8 {
        self.a.borrow_mut().push(address);
        0x77
    }

    fn read_b(&self, address: u32) -> u8 {
        self.b.borrow_mut().push(address);
        0x77
    }
}

/// Spec section 8.2 and 4: ADPCM-A starts at block `start` x 256, reads a byte
/// for each pair of nibbles and never asks the B bus.
#[test]
fn adpcm_a_reads_the_a_bus_from_the_start_block_one_byte_per_two_nibbles() {
    let clock = synthetic();
    let bus = Recording::default();
    let mut chip = Opnb::power_on_with(clock, 0);
    reg(&mut chip, 1, 1, 0x3f);
    reg(&mut chip, 1, 8, 0x9f);
    reg(&mut chip, 1, 0x10, 0x12);
    reg(&mut chip, 1, 0x18, 0x00);
    reg(&mut chip, 1, 0x20, 0x12);
    reg(&mut chip, 1, 0x28, 0x00);
    reg(&mut chip, 1, 0, 1);
    while chip.next() <= 4 * 2_160 {
        let at = chip.next();
        chip.service_with(clock, at, &bus);
    }
    // Four nibbles span two bytes, at 0x1200 and 0x1201.
    assert_eq!(*bus.a.borrow(), [0x1200, 0x1201]);
    assert!(bus.b.borrow().is_empty());
}

/// A bus that also records the voice behind each A fetch.
#[derive(Default)]
struct Voices(core::cell::RefCell<Vec<(u8, u32)>>);

impl PcmBus for Voices {
    fn read_a(&self, _address: u32) -> u8 {
        0x77
    }

    fn read_b(&self, _address: u32) -> u8 {
        0
    }

    fn read_a_for(&self, voice: u8, address: u32) -> u8 {
        self.0.borrow_mut().push((voice, address));
        self.read_a(address)
    }
}

/// The bus hears which voice fetches, in voice order, and nothing else
/// about the chip changes.
#[test]
fn adpcm_a_names_the_fetching_voice_without_changing_the_output() {
    let clock = synthetic();
    let named = Voices::default();
    let plain = Recording::default();
    let mut chips = [Opnb::power_on_with(clock, 0); 2];
    for chip in &mut chips {
        for (addr, data) in [
            (1, 0x3f),
            (8, 0x9f),
            (0x0d, 0x9f),
            (0x10, 0x12),
            (0x20, 0x12),
            (0x15, 0x34),
            (0x25, 0x34),
            (0, 0x21),
        ] {
            reg(chip, 1, addr, data);
        }
    }
    let [a, b] = &mut chips;
    while a.next() <= 4 * 2_160 {
        let at = a.next();
        let (heard, reference) = (
            a.service_with(clock, at, &named),
            b.service_with(clock, at, &plain),
        );
        assert_eq!((heard.dac, heard.ssg), (reference.dac, reference.ssg));
    }
    assert_eq!(
        *named.0.borrow(),
        [(0, 0x1200), (5, 0x3400), (0, 0x1201), (5, 0x3401)]
    );
}

/// OPNB §8.5. The end comparator ignores the bank, even for the last
/// block in a bank. A high nibble of 7 gives predictor 30, then step 37
/// gives a further 69. Full gain is 15/2 with two low bits discarded.
#[test]
fn adpcm_a_fetches_all_sixteen_banks_and_stops_before_the_next_fetch() {
    let clock = synthetic();
    for bank in 0..16_u8 {
        let bus = Recording::default();
        let mut chip = CartOpnb::power_on_with(clock, 0);
        for (addr, data) in [
            (1, 0x3f),
            (8, 0x9f),
            (0x10, 0xff),
            (0x18, bank << 4 | 15),
            (0x20, 0xff),
            (0x28, 0x0f),
            (0, 1),
        ] {
            chip.write(6, addr);
            chip.write(7, data);
        }
        let mut step = || loop {
            let at = chip.next();
            let stems = chip.service_with(clock, at, &bus);
            if at % clock.adpcm_period() == 0 {
                break (stems.dac.unwrap(), chip.read(6));
            }
        };
        assert_eq!(step(), ([224, 0], 0));
        assert_eq!(step(), ([740, 0], 0));
        for _ in 2..512 {
            assert_eq!(step().1, 0);
        }
        assert_eq!(step(), ([0, 0], 1));
        let start = (u32::from(bank) << 20) | 0x0f_ff00;
        assert!(bus.a.borrow().iter().copied().eq(start..start + 256));
        assert!(bus.b.borrow().is_empty());
    }
}

/// OPNB §8.5 (single-source counter width). With a later end block the
/// next byte after $6FFFFF is $600000.
#[test]
fn adpcm_a_wraps_the_offset_within_the_selected_cartridge_bank() {
    let clock = synthetic();
    let bus = Recording::default();
    let mut chip = CartOpnb::power_on_with(clock, 0);
    for (addr, data) in [(0x10, 0xff), (0x18, 0x6f), (0x28, 0x60), (0, 1)] {
        chip.write(6, addr);
        chip.write(7, data);
    }
    while chip.next() <= 513 * clock.adpcm_period() {
        chip.service_with(clock, chip.next(), &bus);
    }
    assert_eq!(&bus.a.borrow()[255..], &[0x6f_ffff, 0x60_0000]);
    assert_eq!(chip.read(6), 0);
}

#[test]
fn cd_adpcm_a_does_not_mirror_pcm_ram_across_one_mib() {
    let pcm = alloc::vec![0x77; 0x10_0000];
    let mut chip = Opnb::power_on(0);
    reg(&mut chip, 1, 0x10, 0xff);
    reg(&mut chip, 1, 0x18, 0x0f);
    reg(&mut chip, 1, 0, 1);
    while chip.next() <= 512 * ADPCM {
        chip.service(chip.next(), &pcm);
    }
    let before = chip.inspect().adpcm_a.voices[0];
    assert_eq!(before.current_addr, 0x10_0000);
    assert_eq!(before.step_index, 48);
    while chip.next() <= 513 * ADPCM {
        chip.service(chip.next(), &pcm);
    }
    // Out-of-range byte $00 steps down. A mirrored $77 would stay at 48.
    assert_eq!(chip.inspect().adpcm_a.voices[0].step_index, 47);
}

#[test]
fn six_high_bank_voices_saturate_the_dac_but_a_solo_stays_in_range() {
    let clock = synthetic();
    let bus = Recording::default();
    let mut chip = CartOpnb::power_on_with(clock, 0);
    chip.write(6, 1);
    chip.write(7, 0x3f);
    for i in 0..6 {
        chip.write(6, 0x18 + i);
        chip.write(7, (i + 1) << 4);
    }
    chip.write(6, 0);
    chip.write(7, 0x3f);
    let solo = StemMask::from_stem(Stem::AdpcmA(5));
    // Seven successive 7s take the predictor through +1581 and then
    // across the signed 12-bit wrap to -1515 on the seventh nibble.
    for (nibble, rail, level) in [(5, i16::MAX, 11_856), (7, i16::MIN, -11_364)] {
        let edge = nibble * clock.adpcm_period();
        while chip.next() < edge {
            chip.service_with_preview(clock, chip.next(), &bus, solo);
        }
        let (full, preview) = chip.service_with_preview(clock, edge, &bus, solo);
        assert_eq!(full.dac, Some([rail; 2]));
        assert_eq!(preview.dac, Some([level; 2]));
    }
}

/// The flat region adapter: both buses see the same bytes, and a byte past
/// the end reads as zero (spec section 8.2, not the one after the end).
#[test]
fn a_flat_region_serves_both_buses_and_reads_zero_past_the_end() {
    let region = [0x11_u8, 0x22, 0x33];
    let bus: &[u8] = &region;
    assert_eq!((bus.read_a(0), bus.read_a(2)), (0x11, 0x33));
    assert_eq!((bus.read_b(0), bus.read_b(2)), (0x11, 0x33));
    assert_eq!(bus.read_a(3), 0);
    assert_eq!(bus.read_b(3), 0);
    assert_eq!(bus.read_a(0x00ff_ffff), 0);
}
