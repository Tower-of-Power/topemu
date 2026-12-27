// SPDX-License-Identifier: MPL-2.0
//! Original cartridge programs. All clocks, contacts and glyphs are synthetic.

mod audio;
mod ports;
mod video;

use alloc::vec;
use top_m6801::{Execution, Phase, Target};

use super::*;
use Variant::{Hd6801V0P, Mc6801U4};

const PARTS: [Variant; 2] = [Mc6801U4, Hd6801V0P];

fn cartridge(part: Variant, code: &[u8]) -> Cartridge {
    let mut image = vec![0; 4096];
    image[..code.len()].copy_from_slice(code);
    image[code.len()..][..2].copy_from_slice(&[0x20, 0xfe]); // BRA to itself
    // IRQ1 leaves a marker in common RAM and parks in the handler.
    image[0xfc0..0xfc6].copy_from_slice(&[0x86, 0x55, 0x97, 0x80, 0x20, 0xfe]);
    image[0xff8..0xffa].copy_from_slice(&[0xff, 0xc0]);
    image[0xffe..].copy_from_slice(&[0xf0, 0]);
    Cartridge::new(image.into(), part).unwrap()
}

fn board(part: Variant, code: &[u8]) -> Board {
    Board::new(cartridge(part, code), CharacterRows::blank())
}

fn run(board: &mut Board, end: u64) {
    board.run_until(end, |_, _| {}).unwrap();
}

#[test]
fn raw_mask_has_one_size_and_both_parts_boot_through_internal_vectors() {
    for size in [0, 4095, 4097, 8192, 32768] {
        assert_eq!(
            Cartridge::new(vec![0; size].into(), Mc6801U4).err(),
            Some(MediaError::ProgramSize(size))
        );
    }
    for part in PARTS {
        let mut b = board(part, &[0x8e, 0, 0xff]);
        assert_eq!(b.mcu().variant(), part);
        assert_eq!(b.peek(0xf000), 0x8e);
        for (cycle, address) in [(1, 0xfffe), (2, 0xffff)] {
            let s = b.mcu().signals();
            assert_eq!((s.target, s.address), (Target::Rom, address));
            run(&mut b, cycle * E_TICKS);
            assert_eq!(b.pending_address(), None);
        }
        assert_eq!(b.mcu().registers().pc, 0xf000);
        assert_eq!(b.mcu().execution(), Execution::Fetch);
        run(&mut b, 5 * E_TICKS);
        assert_eq!(b.mcu().registers().sp, 0xff);
    }
}

#[test]
fn ram_limits_timer_extensions_and_ram_disable_follow_the_cartridge() {
    for part in PARTS {
        let mut b = board(
            part,
            &[
                0x86, 0xff, 0x97, 5, // drive P4
                0x86, 0x35, 0x97, 0x40, 0x97, 0x7f, 0x97, 0x80, 0x97, 0xff, // RAM boundaries
                0xb7, 0xf0, 0x00, // attempt to overwrite the reset instruction
                0x86, 0, 0x97, 0x14, // disable RAM
                0x97, 0x80, // external write
                0x86, 0x40, 0x97, 0x14, // re-enable RAM
            ],
        );
        run(&mut b, 25 * E_TICKS);
        assert_eq!(b.peek(0xf000), 0x86);
        let extension = if part == Mc6801U4 { 0x35 } else { 0xff };
        assert_eq!((b.peek(0x40), b.peek(0x7f)), (extension, extension));
        assert_eq!((b.peek(0x80), b.peek(0xff)), (0x35, 0x35));
        assert_eq!(b.peek(0x17), if part == Mc6801U4 { 0x20 } else { 0xff });
        run(&mut b, 33 * E_TICKS);
        assert_eq!(b.mcu().target(0x80), Target::External);
        assert_eq!(b.peek(0x80), 0xff);
        run(&mut b, 38 * E_TICKS);
        assert_eq!(b.peek(0x80), 0x35);
    }
}

#[test]
fn only_the_narrow_window_responds_and_the_latch_is_write_only() {
    let mut b = board(
        Mc6801U4,
        &[
            0x86, 0xff, 0x97, 5, // drive P4
            0x86, 0x36, 0xb7, 0x10, 0, 0xb7, 0x17, 0xff, // endpoints
            0x86, 0x11, 0xb7, 0x20, 0, // CG2
            0x86, 0x5a, 0xb7, 0x18, 0, 0xb7, 0x1f, 0xff, 0xb7, 0x20, 1, // no aliases
            0xb6, 0x17, 0xff, 0xf6, 0x20, 0, // LDAA and LDAB
        ],
    );
    run(&mut b, 60 * E_TICKS);
    assert_eq!(b.mcu().registers().d(), 0x36ff);
    assert_eq!(b.vdg().pins().mode(), top_mc6847::Mode::Cg2);
    assert_eq!((b.vram()[0], b.vram()[VRAM_LEN - 1]), (0x36, 0x36));
    for address in 0..=u16::MAX {
        if b.mcu().target(address) == Target::External {
            let value = match address {
                0x1000 | 0x17ff => 0x36,
                0x1001..=0x17fe => 0,
                _ => 0xff,
            };
            assert_eq!(b.peek(address), value, "{address:04x}");
        }
    }
}

#[test]
fn p4_pullups_can_deselect_or_redirect_an_external_access() {
    let mut b = board(
        Hd6801V0P,
        &[
            0x86, 0x11, 0xb7, 0x20, 0, 0xb7, 0x10, 0, // P4 all inputs
            0x86, 0xef, 0x97, 5, // only A12 floats high
            0x86, 0xa5, 0xb7, 0x02, 0x34, // becomes 1234
            0xb6, 0x02, 0x34, 0xf6, 0x20, 0,
        ],
    );
    run(&mut b, 40 * E_TICKS);
    assert_eq!(b.vdg().pins(), top_mc6847::ModePins::POWER_ON);
    assert_eq!(b.vram()[0], 0);
    assert_eq!(b.vram()[0x234], 0xa5);
    assert_eq!(b.peek(0x0234), 0xa5);
    assert_eq!(b.mcu().registers().d(), 0xa5ff);
}

#[test]
fn as_captures_once_and_warm_reset_abandons_a_pending_store() {
    let mut b = board(
        Mc6801U4,
        &[
            0x86, 0xff, 0x97, 5, 0x86, 0x31, 0x97, 0x80, // drive P4 and set common RAM
            0xb7, 0x10, 0, 0xb7, 0x20, 0, // set VRAM and mode
            0xb7, 0x12, 0x34,
        ],
    );
    b.inputs.set_button(Button::Pause, true);
    let start = 23 * E_TICKS;
    run(&mut b, start);
    assert_eq!(b.mcu().signals().address, 0x1234);
    assert_eq!(b.pending_address(), None);
    for (n, phase) in [(1, Phase::Turnaround), (2, Phase::Data), (3, Phase::Sample)] {
        run(&mut b, start + n * CLOCK_TICKS);
        assert_eq!(b.mcu().signals().phase, phase);
        assert_eq!(b.pending_address(), Some(0x1234));
        assert_eq!(b.vram()[0x234], 0);
    }
    let mut completed = b.clone();
    run(&mut completed, start + 3 * CLOCK_TICKS + 1);
    assert_eq!(completed.pending_address(), None);
    assert_eq!(completed.vram()[0x234], 0x31);
    let before = b.clone();
    b.reset();
    assert_eq!(b.tick(), before.tick());
    assert_eq!(b.inputs, before.inputs);
    assert_eq!(b.vdg(), before.vdg());
    assert_eq!(b.pending_address(), None);
    assert_eq!(b.peek(0x80), 0x31);
    assert_eq!(b.mcu().signals().address, 0xfffe);
    assert_eq!(b.mcu().signals().p4.mask, 0);
    run(&mut b, start + 5 * E_TICKS);
    assert_eq!(b.vram()[0], 0x31);
    assert_eq!(b.vram()[0x234], 0);
}

#[test]
fn rejected_and_empty_cuts_and_inspection_are_passive() {
    let mut b = board(Hd6801V0P, &[0x97, 9]);
    run(&mut b, 14 * E_TICKS + 1);
    let before = b.clone();
    assert_ne!(b.peek(8) & 0x20, 0);
    for address in [2, 3, 9, 0x11, 0x12, 0x1000, 0x2000] {
        let _ = b.peek(address);
    }
    assert_eq!(b.run_until(1, |_, _| panic!()), Err(TimeError::Backwards));
    assert_eq!(
        b.run_until(u64::MAX, |_, _| panic!()),
        Err(TimeError::Horizon)
    );
    b.run_until(b.tick(), |_, _| panic!()).unwrap();
    assert!(b == before);
}
