// SPDX-License-Identifier: MPL-2.0
//! ADPCM-B register vectors for the cartridge-board chip (I-NG-OPNB2, #879).
//!
//! The expected values are written from the contract of spec section 8.3 and
//! the §8.8 decisions, not read back from the engine. They come from an
//! independent model of those sections (a separate script, not this crate),
//! and the first two rows were also worked by hand: with step 127 a `7` nibble
//! changes the accumulator by 15 x 127 / 8 = 238 and the step becomes
//! 127 x 153 / 64 = 303, then 568 and 724, then 1,357 and 1,730.
//!
//! The vectors run on an MVS-like clock of 3 ticks per YM input clock, so an FM
//! update is 432 ticks. They use the manual's order: mask, addresses, Delta-N,
//! level and pan, then `$10`. Every output is the left DAC after the level and
//! the mix shift: (interpolated x level) >> 9.

extern crate alloc;

use super::*;
use alloc::vec::Vec;
use core::cell::RefCell;

fn clock() -> YmClock {
    YmClock::new(DomainId::NgMvs, 3)
}

/// Two distinct buses that record every address asked, zero past the end.
struct Bus {
    a: Vec<u8>,
    b: Vec<u8>,
    seen_a: RefCell<Vec<u32>>,
    seen_b: RefCell<Vec<u32>>,
}

impl Bus {
    fn new(a: Vec<u8>, b: Vec<u8>) -> Self {
        Self {
            a,
            b,
            seen_a: RefCell::new(Vec::new()),
            seen_b: RefCell::new(Vec::new()),
        }
    }

    /// A block of 256 bytes of one value on the B bus, silence on A.
    fn filled(byte: u8) -> Self {
        Self::new(Vec::new(), alloc::vec![byte; 256])
    }
}

impl PcmBus for Bus {
    fn read_a(&self, address: u32) -> u8 {
        self.seen_a.borrow_mut().push(address);
        self.a.get(address as usize).copied().unwrap_or(0)
    }

    fn read_b(&self, address: u32) -> u8 {
        self.seen_b.borrow_mut().push(address);
        self.b.get(address as usize).copied().unwrap_or(0)
    }
}

fn reg(chip: &mut CartOpnb, bank: u8, address: u8, data: u8) {
    chip.write(4 + 2 * bank, address);
    chip.write(5 + 2 * bank, data);
}

/// The manual's programming order. `ctrl` is the value written to `$10` last.
fn program(chip: &mut CartOpnb, start: u16, end: u16, delta: u16, level: u8, pan: u8, ctrl: u8) {
    reg(chip, 0, 0x1c, 0);
    reg(chip, 0, 0x12, start.to_le_bytes()[0]);
    reg(chip, 0, 0x13, start.to_le_bytes()[1]);
    reg(chip, 0, 0x14, end.to_le_bytes()[0]);
    reg(chip, 0, 0x15, end.to_le_bytes()[1]);
    reg(chip, 0, 0x19, delta.to_le_bytes()[0]);
    reg(chip, 0, 0x1a, delta.to_le_bytes()[1]);
    reg(chip, 0, 0x1b, level);
    reg(chip, 0, 0x11, pan);
    reg(chip, 0, 0x10, ctrl);
}

/// Service until `count` more FM updates have happened. Returns each DAC frame.
fn updates<P: PcmBus + ?Sized>(chip: &mut CartOpnb, bus: &P, count: usize) -> Vec<[i16; 2]> {
    let mut frames = Vec::new();
    while frames.len() < count {
        let at = chip.next();
        if let Some(frame) = chip.service_with(clock(), at, bus).dac {
            frames.push(frame);
        }
    }
    frames
}

fn left(frames: &[[i16; 2]]) -> Vec<i16> {
    frames.iter().map(|frame| frame[0]).collect()
}

/// One block (`end` = 0) at `$8000` Delta-N, level `$FF`, left only.
fn one_block(delta: u16, ctrl: u8) -> CartOpnb {
    let mut chip = CartOpnb::power_on_with(clock(), 0);
    program(&mut chip, 0, 0, delta, 0xff, 0x80, ctrl);
    chip
}

/// Delta-N `$8000` carries every second update. Constant `7` nibbles (byte
/// `$77`) show the decode: the accumulator is 238, 806, 2,163, 5,406, 13,159,
/// 31,693 and then clamps at 32,767 with the step at 24,576. The output
/// interpolates from the previous value to the current one by the phase, so
/// each nibble takes effect one update after it fires, and the first nibble
/// (update 2) outputs 0 because the phase is 0 there.
#[test]
fn delta_8000_decodes_constant_7_nibbles_and_clamps_at_the_top() {
    let bus = Bus::filled(0x77);
    let mut chip = one_block(0x8000, 0x80);
    assert_eq!(
        left(&updates(&mut chip, &bus, 20)),
        [
            0, 0, 59, 118, 259, 401, 739, 1077, 1884, 2692, 4622, 6553, 11169, 15784, 16052, 16319,
            16319, 16319, 16319, 16319
        ]
    );
    // Right is not enabled by pan `$80`. One byte per two nibbles: 10 events.
    assert_eq!(*bus.seen_b.borrow(), [0, 1, 2, 3, 4]);
    assert!(bus.seen_a.borrow().is_empty());
}

/// The same program at Delta-N `$4000` is one nibble per four updates.
#[test]
fn delta_4000_is_half_the_nibble_rate() {
    let bus = Bus::filled(0x77);
    let mut chip = one_block(0x4000, 0x80);
    assert_eq!(
        left(&updates(&mut chip, &bus, 13)),
        [0, 0, 0, 0, 29, 59, 88, 118, 189, 259, 330, 401, 570]
    );
}

/// A `$F` nibble subtracts with the same magnitude rules, and the floor of the
/// level shift applies to a negative value: -119 x 255 >> 9 is -60.
#[test]
fn negative_nibbles_subtract_and_the_shift_floors() {
    let bus = Bus::filled(0xff);
    let mut chip = one_block(0x8000, 0x80);
    assert_eq!(
        left(&updates(&mut chip, &bus, 16)),
        [
            0, 0, -60, -119, -260, -402, -740, -1078, -1886, -2693, -4624, -6554, -11170, -15785,
            -16053, -16320
        ]
    );
    // A mixed pair alternates the sign: byte `$F7` is a negative then a positive nibble.
    let bus = Bus::filled(0xf7);
    let mut chip = one_block(0x8000, 0x80);
    assert_eq!(
        left(&updates(&mut chip, &bus, 14)),
        [
            0, 0, -60, -119, 22, 164, -174, -512, 295, 1103, -828, -2758, 1857, 6473
        ]
    );
}

#[test]
fn level_and_pan_scale_and_route_the_voice() {
    let bus = Bus::filled(0x77);
    let mut chip = CartOpnb::power_on_with(clock(), 0);
    program(&mut chip, 0, 0, 0x8000, 0x80, 0xc0, 0x80);
    let both = updates(&mut chip, &bus, 6);
    assert_eq!(
        both,
        [[0, 0], [0, 0], [29, 29], [59, 59], [130, 130], [201, 201]]
    );
    let mut chip = CartOpnb::power_on_with(clock(), 0);
    program(&mut chip, 0, 0, 0x8000, 0x80, 0x40, 0x80);
    let right = updates(&mut chip, &bus, 6);
    assert_eq!(
        right,
        [[0, 0], [0, 0], [0, 29], [0, 59], [0, 130], [0, 201]]
    );
    // No pan bit: silent. Level 0: silent.
    for (level, pan) in [(0xff, 0x00), (0x00, 0xc0)] {
        let mut chip = CartOpnb::power_on_with(clock(), 0);
        program(&mut chip, 0, 0, 0x8000, level, pan, 0x80);
        assert!(updates(&mut chip, &bus, 8).iter().all(|f| *f == [0, 0]));
    }
}

/// One block is 256 bytes, so 256 reads, and 511 nibbles decode: the low
/// nibble of the last byte is dropped. Delta-N `$FFFF` carries on every update
/// after the first. The block is zero nibbles (+15 each) up to a last byte
/// `$70`. Event 511 is that byte's `7` (3,927 at update 512), the next event
/// is the end: the output is cleared and flag B rises at update 513.
#[test]
fn a_block_decodes_511_nibbles_then_ends_with_the_flag() {
    let mut b = alloc::vec![0u8; 256];
    b[255] = 0x70;
    let bus = Bus::new(Vec::new(), b);
    let mut chip = one_block(0xffff, 0x80);
    let frames = updates(&mut chip, &bus, 512);
    let frames = left(&frames);
    assert_eq!(frames[..3], [0, 6, 14]);
    assert_eq!(frames[508..], [3794, 3802, 3809, 3927]);
    assert_eq!(chip.read(6) & 0x80, 0, "no flag before the end event");
    assert_eq!(updates(&mut chip, &bus, 1)[0], [0, 0]);
    assert_eq!(chip.read(6) & 0x80, 0x80);
    assert_eq!(chip.read(6) & 0x7f, 0, "the A flags and bit 6 stay clear");
    assert!(!chip.adpcm_b().active());
    let seen = bus.seen_b.borrow();
    assert_eq!(seen.len(), 256);
    assert_eq!((seen[0], seen[255]), (0, 255));
    // After the end nothing is read and the output stays at zero.
    drop(seen);
    assert_eq!(left(&updates(&mut chip, &bus, 4)), [0, 0, 0, 0]);
    assert_eq!(bus.seen_b.borrow().len(), 256);
}

/// `$1C` D7 clears and masks flag B. An end that happens while masked is
/// latched and shows when the mask is lifted (Geolith, §8.4). A new start
/// clears the flag. Neo Geo CD's A flags use D5-0 and are not touched by D7.
#[test]
fn flag_b_clears_masks_latches_while_masked_and_clears_on_start() {
    let bus = Bus::filled(0x11);
    let mut chip = one_block(0xffff, 0x80);
    updates(&mut chip, &bus, 513);
    assert_eq!(chip.read(6), 0x80);
    reg(&mut chip, 0, 0x1c, 0x80);
    assert_eq!(chip.read(6), 0, "cleared and masked");
    reg(&mut chip, 0, 0x1c, 0x00);
    assert_eq!(
        chip.read(6),
        0,
        "unmasking does not bring back a cleared flag"
    );
    // Mask first, end while masked, then unmask.
    reg(&mut chip, 0, 0x1c, 0x80);
    reg(&mut chip, 0, 0x10, 0x80);
    updates(&mut chip, &bus, 513);
    assert_eq!(chip.read(6), 0, "masked end is hidden");
    reg(&mut chip, 0, 0x1c, 0x00);
    assert_eq!(chip.read(6), 0x80, "and exposed when unmasked");
    // A start clears it.
    reg(&mut chip, 0, 0x10, 0x80);
    assert_eq!(chip.read(6), 0);
    // D5-0 of `$1C` never mask flag B.
    updates(&mut chip, &bus, 513);
    reg(&mut chip, 0, 0x1c, 0x3f);
    assert_eq!(chip.read(6), 0x80);
}

/// With repeat set the sample restarts at its start block when it ends, with
/// accumulator 0 and step 127, and the flag does not rise (the contract of
/// §8.4). The bus sees the block's addresses again from zero.
#[test]
fn repeat_restarts_at_the_start_block_without_the_flag() {
    let bus = Bus::filled(0x11);
    let mut chip = one_block(0xffff, 0x90);
    updates(&mut chip, &bus, 520);
    let seen = bus.seen_b.borrow();
    assert_eq!(seen.len(), 260);
    assert_eq!(seen[255..258], [255, 0, 1]);
    assert_eq!(chip.read(6), 0);
    assert!(chip.adpcm_b().active());
}

/// The start and end blocks are 16-bit values of 256-byte blocks: block
/// `$0102` is byte address `$010200`, on the 24-bit bus.
#[test]
fn block_registers_address_the_24_bit_bus() {
    let bus = Bus::new(Vec::new(), Vec::new());
    let mut chip = CartOpnb::power_on_with(clock(), 0);
    program(&mut chip, 0x0102, 0x0102, 0xffff, 0xff, 0x80, 0x80);
    updates(&mut chip, &bus, 4);
    assert_eq!(*bus.seen_b.borrow(), [0x01_0200, 0x01_0201]);
}

/// OPNB §8.3, U-2473. Unlike ADPCM-A, Delta-T carries across 1 MiB
/// boundaries. Its 24-bit cursor rolls over after the last byte.
#[test]
fn adpcm_b_carries_across_banks_and_wraps_only_at_sixteen_mib() {
    for (start, next) in [(0x5fff_u16, 0x60_0000), (0xffff, 0)] {
        let bus = Bus::new(Vec::new(), Vec::new());
        let mut chip = CartOpnb::power_on_with(clock(), 0);
        let end = start.wrapping_add(1);
        program(&mut chip, start, end, 0x8000, 0xff, 0x80, 0x80);
        updates(&mut chip, &bus, 2 * 513);
        let reads = bus.seen_b.borrow();
        assert_eq!(reads.len(), 257);
        assert_eq!(reads[255], (u32::from(start) << 8) | 0xff);
        assert_eq!(reads[256], next);
        assert_eq!(chip.read(6), 0);
    }
}

/// The start and end blocks are read when `$10` is written (§8.4). A write
/// to the address registers after it does not move a running sample.
#[test]
fn addresses_are_latched_by_the_start_write() {
    let bus = Bus::new(Vec::new(), alloc::vec![0x11; 0x400]);
    let mut chip = one_block(0xffff, 0x80);
    reg(&mut chip, 0, 0x12, 3);
    reg(&mut chip, 0, 0x14, 3);
    updates(&mut chip, &bus, 4);
    assert_eq!(*bus.seen_b.borrow(), [0, 1]);
    // The next start takes the new blocks.
    reg(&mut chip, 0, 0x10, 0x80);
    updates(&mut chip, &bus, 4);
    assert_eq!(bus.seen_b.borrow()[2], 0x300);
}

/// A start while playing restarts the decoder; a stop (D7 clear) holds the last
/// interpolated level; D0 resets the channel and its output, without a flag.
#[test]
fn restart_stop_and_reset() {
    let bus = Bus::filled(0x77);
    let mut chip = one_block(0x8000, 0x80);
    let mut out = left(&updates(&mut chip, &bus, 8));
    reg(&mut chip, 0, 0x10, 0x80);
    out.extend(left(&updates(&mut chip, &bus, 6)));
    assert_eq!(
        out,
        [0, 0, 59, 118, 259, 401, 739, 1077, 0, 0, 59, 118, 259, 401]
    );
    reg(&mut chip, 0, 0x10, 0x00);
    assert_eq!(left(&updates(&mut chip, &bus, 3)), [401, 401, 401]);
    assert!(!chip.adpcm_b().active());
    reg(&mut chip, 0, 0x10, 0x01);
    assert_eq!(left(&updates(&mut chip, &bus, 2)), [0, 0]);
    assert_eq!(chip.read(6), 0);
    // After a reset a start plays again from the first nibble.
    reg(&mut chip, 0, 0x10, 0x80);
    assert_eq!(left(&updates(&mut chip, &bus, 4)), [0, 0, 59, 118]);
}

/// A bus byte past the end of the region is zero: the decoder runs on zero nibbles.
#[test]
fn reads_past_the_region_are_zero_nibbles() {
    let bus = Bus::new(Vec::new(), Vec::new());
    let mut chip = one_block(0x8000, 0x80);
    let out = left(&updates(&mut chip, &bus, 8));
    // Nibble 0 is +15 at step 127, and the step stays on its lower rail.
    assert_eq!(out, [0, 0, 3, 7, 10, 14, 18, 22]);
    assert_eq!(bus.seen_b.borrow().len(), 2);
}

/// ADPCM-A and ADPCM-B ask different buses: a read of one never shows up on
/// the other, and a voice of each plays at once.
#[test]
fn the_two_engines_read_their_own_buses() {
    let bus = Bus::new(alloc::vec![0x44; 0x1300], alloc::vec![0x77; 256]);
    let mut chip = CartOpnb::power_on_with(clock(), 0);
    reg(&mut chip, 1, 1, 0x3f);
    reg(&mut chip, 1, 8, 0x9f);
    reg(&mut chip, 1, 0x10, 0x12);
    reg(&mut chip, 1, 0x18, 0x00);
    reg(&mut chip, 1, 0x20, 0x12);
    reg(&mut chip, 1, 0x28, 0x00);
    reg(&mut chip, 1, 0, 1);
    program(&mut chip, 0, 0, 0x8000, 0xff, 0x40, 0x80);
    updates(&mut chip, &bus, 8);
    assert_eq!(bus.seen_a.borrow()[0], 0x1200);
    assert!(
        bus.seen_a
            .borrow()
            .iter()
            .all(|a| (0x1200..0x1300).contains(a))
    );
    assert_eq!(*bus.seen_b.borrow(), [0, 1]);
}

/// Neo Geo CD has no ADPCM-B (§5): the same writes on the shared chip start
/// nothing, set no flag and never ask the B bus.
#[test]
fn the_neo_geo_cd_chip_ignores_adpcm_b() {
    let bus = Bus::filled(0x77);
    let mut chip = Opnb::power_on_with(clock(), 0);
    for (addr, data) in [
        (0x1c, 0),
        (0x12, 0),
        (0x14, 0),
        (0x19, 0x00),
        (0x1a, 0x80),
        (0x1b, 0xff),
        (0x11, 0xc0),
        (0x10, 0x80),
    ] {
        chip.write(4, addr);
        chip.write(5, data);
    }
    let mut frames = Vec::new();
    while frames.len() < 600 {
        let at = chip.next();
        if let Some(frame) = chip.service_with(clock(), at, &bus).dac {
            frames.push(frame);
        }
    }
    assert!(frames.iter().all(|frame| *frame == [0, 0]));
    assert!(bus.seen_b.borrow().is_empty());
    assert_eq!(chip.read(6), 0);
    // `$1C` still acts on the A flags and nothing else.
    chip.write(4, 0x1c);
    chip.write(5, 0x80);
    assert_eq!(chip.read(6), 0);
}

#[derive(Default)]
struct Bytes(Vec<u8>);

impl top_state::Put for Bytes {
    fn put(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }
}

fn state<T: top_state::Pod>(value: &T) -> Vec<u8> {
    let mut out = Bytes::default();
    value.put(&mut out);
    out.0
}

/// A solo or a mute filters the stems and nothing else: the chip state after a
/// step is the same whichever stem was selected, and the stems of the five
/// kinds sum to the canonical frame when nothing clips (§8.8, plan D10).
#[test]
fn solo_never_changes_chip_state_or_the_canonical_mix() {
    let bus = Bus::new(alloc::vec![0x77; 0x1300], alloc::vec![0x77; 256]);
    let mut canon = CartOpnb::power_on_with(clock(), 0);
    reg(&mut canon, 1, 1, 0x3f);
    reg(&mut canon, 1, 8, 0x9f);
    reg(&mut canon, 1, 0x10, 0x12);
    reg(&mut canon, 1, 0x18, 0x00);
    reg(&mut canon, 1, 0x20, 0x12);
    reg(&mut canon, 1, 0x28, 0x00);
    reg(&mut canon, 1, 0, 1);
    program(&mut canon, 0, 0, 0x8000, 0x80, 0xc0, 0x80);
    let mut heard = 0;
    for _ in 0..4_000 {
        let at = canon.next();
        let probes = [
            Some(Stem::AdpcmB),
            Some(Stem::AdpcmA(0)),
            Some(Stem::Fm(0)),
            None,
        ]
        .map(|solo| {
            let mut copy = canon;
            (solo, copy.service_solo_with(clock(), at, &bus, solo), copy)
        });
        let full = canon.service_with(clock(), at, &bus);
        for (solo, stems, copy) in &probes {
            assert_eq!(state(copy), state(&canon), "{solo:?} at {at}");
            assert_eq!(stems.ssg.is_some(), full.ssg.is_some());
        }
        if let Some(dac) = full.dac {
            let b = probes[0].1.dac.unwrap();
            let a = probes[1].1.dac.unwrap();
            let fm = probes[2].1.dac.unwrap();
            assert_eq!(probes[3].1.dac, Some(dac));
            if b != [0; 2] {
                heard += 1;
            }
            // The voices do not clip at this level, so the solos add up.
            for side in 0..2 {
                assert_eq!(
                    i32::from(a[side]) + i32::from(b[side]) + i32::from(fm[side]),
                    i32::from(dac[side])
                );
            }
        }
    }
    assert!(heard > 50, "the B voice was audible for a while");
    // The B solo on a chip with the voice silent is silence, and on the shared
    // chip every B request is silence.
    let mut plain = Opnb::power_on_with(clock(), 0);
    let at = plain.next();
    let stems = plain.service_solo_with(clock(), at, &bus, Some(Stem::AdpcmB));
    assert_eq!(stems.ssg, Some([0; 3]));
}

/// The chunk round-trips, and a cursor outside 24 bits or a step off its rails
/// is refused rather than loaded.
#[test]
fn the_state_round_trips_and_rejects_impossible_values() {
    use top_state::Pod;
    let bus = Bus::filled(0x77);
    let mut chip = one_block(0x8000, 0x80);
    updates(&mut chip, &bus, 9);
    let wire = state(&chip);
    // The voice as of the same cut as `wire`, before the chip advances.
    let voice = state(chip.adpcm_b());
    let mut back = CartOpnb::power_on_with(clock(), 0);
    let mut slice = &wire[..];
    back.get(&mut slice).unwrap();
    assert!(slice.is_empty());
    assert_eq!(state(&back), wire);
    assert_eq!(
        left(&updates(&mut chip, &bus, 6)),
        left(&updates(&mut back, &bus, 6))
    );
    // The voice is the tail of the wire: ... address, low_next, byte, phase,
    // prev, accum, step, output, flag, masked (4+1+1+2+2+2+4+2+1+1 = 20 bytes).
    assert_eq!(wire[wire.len() - voice.len()..], voice[..]);
    let address = voice.len() - 20;
    for (offset, bytes) in [(address, [1u8, 0, 0, 0]), (address + 12, [0, 0, 0, 126])] {
        let mut bad = wire.clone();
        let at = wire.len() - voice.len() + offset;
        bad[at..at + 4].copy_from_slice(&bytes);
        assert!(
            CartOpnb::power_on_with(clock(), 0)
                .get(&mut &bad[..])
                .is_err()
        );
    }
}

/// `reset_sound` clears the voice, its flag and its mask.
#[test]
fn the_sound_reset_clears_the_voice() {
    let bus = Bus::filled(0x11);
    let mut chip = one_block(0xffff, 0x80);
    updates(&mut chip, &bus, 513);
    reg(&mut chip, 0, 0x1c, 0x80);
    reg(&mut chip, 0, 0x10, 0x80);
    chip.reset_sound();
    assert_eq!(state(chip.adpcm_b()), state(&AdpcmB::RESET));
}

/// The first block of V-B of the synthetic ADPCM-B cartridge (recipe
/// `synthetic-adpcmb-v1`, `testroms/neogeo`): a triangle tone of 32 nibbles a
/// period, authored for this repository and encoded by `mkregions.py`.
const TONE: [u8; 256] = [
    0xff, 0xfe, 0x10, 0x12, 0x11, 0x22, 0x33, 0x33, 0x5b, 0xac, 0xab, 0xca, 0xca, 0xbb, 0xcb, 0xcb,
    0xb4, 0x33, 0x43, 0x43, 0x34, 0x34, 0x33, 0x35, 0x2a, 0xca, 0xca, 0xbb, 0xcb, 0xbc, 0xbb, 0xcc,
    0xa3, 0x34, 0x34, 0x33, 0x43, 0x43, 0x34, 0x33, 0x5b, 0xab, 0xcb, 0xbc, 0xbb, 0xcb, 0xcb, 0xbc,
    0xb4, 0x33, 0x35, 0x23, 0x42, 0x34, 0x33, 0x35, 0x2b, 0xbb, 0xda, 0xbb, 0xcb, 0xbc, 0xbc, 0xbb,
    0xc3, 0x43, 0x34, 0x33, 0x43, 0x43, 0x34, 0x33, 0x4b, 0xcb, 0xbc, 0xbc, 0xbb, 0xcb, 0xcb, 0xbc,
    0xb4, 0x33, 0x35, 0x23, 0x34, 0x33, 0x43, 0x43, 0x3c, 0xbb, 0xcb, 0xcb, 0xca, 0xca, 0xbc, 0xab,
    0xc3, 0x34, 0x33, 0x43, 0x43, 0x34, 0x34, 0x33, 0x4b, 0xcb, 0xbb, 0xda, 0xbb, 0xcb, 0xbc, 0xbc,
    0xb3, 0x43, 0x43, 0x34, 0x33, 0x43, 0x43, 0x34, 0x3b, 0xcc, 0xab, 0xcb, 0xbc, 0xbb, 0xcb, 0xcb,
    0xb4, 0x34, 0x24, 0x23, 0x43, 0x33, 0x52, 0x33, 0x4b, 0xca, 0xbc, 0xbb, 0xcb, 0xbc, 0xbc, 0xbc,
    0xa3, 0x34, 0x42, 0x34, 0x33, 0x43, 0x34, 0x34, 0x3c, 0xab, 0xcb, 0xbc, 0xbb, 0xcb, 0xcb, 0xbc,
    0xb3, 0x43, 0x43, 0x43, 0x33, 0x52, 0x33, 0x43, 0x3b, 0xdb, 0xac, 0xbb, 0xbc, 0xca, 0xca, 0xbb,
    0xc3, 0x34, 0x42, 0x33, 0x43, 0x43, 0x34, 0x33, 0x4b, 0xcb, 0xbc, 0xbb, 0xda, 0xbb, 0xcb, 0xbc,
    0xb4, 0x33, 0x43, 0x34, 0x34, 0x33, 0x43, 0x34, 0x4b, 0xbb, 0xcb, 0xcb, 0xbc, 0xbc, 0xbb, 0xcb,
    0xc3, 0x34, 0x34, 0x24, 0x23, 0x34, 0x34, 0x33, 0x4b, 0xcb, 0xbb, 0xcc, 0xbb, 0xbc, 0xbc, 0xbc,
    0xa3, 0x35, 0x23, 0x34, 0x33, 0x43, 0x43, 0x34, 0x3c, 0xbb, 0xbd, 0xab, 0xbc, 0xbb, 0xcc, 0xab,
    0xb3, 0x52, 0x34, 0x24, 0x23, 0x34, 0x33, 0x44, 0x2b, 0xbc, 0xbc, 0xbb, 0xbd, 0xab, 0xca, 0xbc,
];

/// The synthetic cartridge's Z80 program (Delta-N `$2000`, level `$FF`, both
/// channels, one block) on this block. 4,096 updates carry 511 nibbles and the
/// end event, so flag B rises at update 4,096. The frame hash, the extremes and
/// the sum come from the independent model of `tools/neogeo_adpcm_b.py`, which
/// the MAME 0.289 oracle matched to a correlation of 0.999999 and a gain of 0.98
/// (`testroms/neogeo/oracle-adpcm-b.manifest`).
#[test]
fn the_fixture_tone_matches_the_independent_model_and_the_oracle() {
    let bus = Bus::new(Vec::new(), TONE.to_vec());
    let mut chip = CartOpnb::power_on_with(clock(), 0);
    program(&mut chip, 0, 0, 0x2000, 0xff, 0xc0, 0x80);
    let frames = updates(&mut chip, &bus, 4_095);
    assert_eq!(chip.read(6), 0, "no flag before the end event");
    let mut frames = frames;
    frames.extend(updates(&mut chip, &bus, 105));
    assert_eq!(chip.read(6), 0x80);
    assert!(frames.iter().all(|frame| frame[0] == frame[1]));
    let left = left(&frames);
    assert_eq!(left.len(), 4_200);
    assert_eq!(left[..12], [0, 0, 0, 0, 0, 0, 0, 0, -15, -30, -45, -60]);
    assert_eq!(left[4_094..4_097], [-2_867, 0, 0]);
    assert_eq!(left.iter().copied().max(), Some(4_035));
    assert_eq!(left.iter().copied().min(), Some(-4_047));
    assert_eq!(left.iter().map(|&v| i32::from(v)).sum::<i32>(), 100_565);
    let bytes: Vec<u8> = left.iter().flat_map(|v| v.to_le_bytes()).collect();
    assert_eq!(top_state::xxh64(0, &bytes), 0xed1b_8fe1_3649_e60a);
    assert_eq!(bus.seen_b.borrow().len(), 256);
}

/// `$16`, `$17` and `$18` (prescale, CPU data) do nothing in external mode, and
/// a reset (`$10` D0) after the end keeps the latched flag and sets none itself.
#[test]
fn unused_registers_do_nothing_and_a_reset_keeps_a_latched_flag() {
    let bus = Bus::filled(0x11);
    let mut chip = one_block(0xffff, 0x80);
    updates(&mut chip, &bus, 513);
    assert_eq!(chip.read(6), 0x80);
    let before = state(chip.adpcm_b());
    for addr in [0x16, 0x17, 0x18] {
        reg(&mut chip, 0, addr, 0xff);
    }
    assert_eq!(state(chip.adpcm_b()), before);
    reg(&mut chip, 0, 0x10, 0x01);
    assert_eq!(chip.read(6), 0x80);
    // A reset while playing sets no flag.
    let mut chip = one_block(0xffff, 0x80);
    updates(&mut chip, &bus, 20);
    reg(&mut chip, 0, 0x10, 0x01);
    updates(&mut chip, &bus, 600);
    assert_eq!(chip.read(6), 0);
}
