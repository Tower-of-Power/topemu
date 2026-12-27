// SPDX-License-Identifier: MPL-2.0
//! Synthetic 4 KiB programs with an internal reset vector. No retail media.

use alloc::{vec, vec::Vec};
use core::num::NonZeroU64;
use top_bus::av::{FrameSink, PcmBatch, PixelCode, Span};
use top_core::{Composition, Play, RunOutcome, System, TableKind};
use top_state::{Slot, StateError};
use top_time::{PcfxTimebase, Time};

use super::*;
use Variant::{Hd6801V0P, Mc6801U4};

#[path = "output_tests.rs"]
mod output;
#[path = "state_tests.rs"]
mod state;

const PARTS: [Variant; 2] = [Mc6801U4, Hd6801V0P];
const FS: u64 = video::FS_LOW_START_LINE as u64 * LINE_TICKS;
const HS: u64 = video::HSYNC_START_DOT as u64 * DOT_TICKS;
const ACTIVE: u64 =
    video::ACTIVE_START_LINE as u64 * LINE_TICKS + video::ACTIVE_START_DOT as u64 * DOT_TICKS;
const FETCH: u64 = ACTIVE - 8 * DOT_TICKS;

// Drive the high address pins. Store red and blue pairs at opposite
// ends of the CG2 picture. Charge and release the envelope, keep P16 high,
// then sleep until a field interrupt writes a marker to common RAM.
const PROGRAM: &[u8] = &[
    0x86, 0xff, 0x97, 5, // P4
    0x86, 0x11, 0xb7, 0x20, 0, // CG2
    0x86, 0xc0, 0xb7, 0x10, 0, // first pair
    0x86, 2, 0xb7, 0x17, 0xff, // last pair
    0x86, 0x60, 0x97, 2, 0x97, 0, // P16 and P15 high
    0x86, 0x40, 0x97, 2, // P15 low
    0x8e, 0, 0xff, 0x0e, 0x3e, // LDS, CLI, WAI
];

fn cartridge(part: Variant, code: &[u8]) -> Cartridge {
    let mut image = vec![0; 4096];
    image[..code.len()].copy_from_slice(code);
    image[code.len()..][..2].copy_from_slice(&[0x20, 0xfe]);
    image[0xf80..0xf86].copy_from_slice(&[0x86, 0x5a, 0x97, 0x80, 0x20, 0xfe]);
    image[0xff8..0xffa].copy_from_slice(&[0xff, 0x80]);
    image[0xffe] = 0xf0;
    Cartridge::new(image.into(), part).unwrap()
}

fn boot(part: Variant, code: &[u8]) -> System<TvBoy> {
    let firmware = Firmware::new(&[0; MASK_LEN], CharacterRows::blank());
    TvBoy::power_on(cartridge(part, code), &firmware, NonZeroU64::MIN).unwrap()
}

fn run(system: &mut System<TvBoy>, end: u64) {
    let mut slot = system.slot();
    assert!(matches!(
        system.run_until(&mut Play, Time::pcfx(end), &mut slot),
        RunOutcome::Reached(time) if time == Time::pcfx(end)
    ));
    assert_eq!(system.machine().board().tick(), end);
}

#[derive(Default, Debug, Eq, PartialEq)]
struct Capture {
    dots: Vec<(u64, PixelCode)>,
    pcm: Vec<(u64, [i16; 2])>,
}

impl Capture {
    // Report the first divergent timestamp and value without printing entire fields.
    fn assert_matches(&self, expected: &Self, cut: u64) {
        assert_eq!(self.dots.len(), expected.dots.len(), "dot count at {cut}");
        assert_eq!(self.pcm.len(), expected.pcm.len(), "PCM count at {cut}");
        for (dot, reference) in self.dots.iter().zip(&expected.dots) {
            assert_eq!(dot, reference, "video at cut {cut}");
        }
        for (frame, reference) in self.pcm.iter().zip(&expected.pcm) {
            assert_eq!(frame, reference, "audio at cut {cut}");
        }
    }
}

impl FrameSink for Capture {
    fn span(&mut self, _: Span, _: &[PixelCode]) {
        panic!("the machine must preserve the physical line origin")
    }

    fn raster_span(&mut self, origin: u64, span: Span, codes: &[PixelCode]) {
        assert_eq!(span.period, DOT_TICKS);
        assert_eq!(origin % LINE_TICKS, 0);
        assert_eq!(u64::from(span.raster), origin % FIELD_TICKS / LINE_TICKS);
        assert!(span.start >= origin);
        assert!(span.start + codes.len() as u64 * DOT_TICKS <= origin + LINE_TICKS);
        for (index, &code) in codes.iter().enumerate() {
            self.dots
                .push((span.start + index as u64 * DOT_TICKS, code));
        }
    }

    fn pcm(&mut self, batch: PcmBatch<'_>) {
        assert_eq!(batch.rate, 48_000);
        self.pcm
            .extend((batch.first..).zip(batch.frames.iter().copied()));
    }
}

fn capture(
    system: &mut System<TvBoy>,
    slot: &mut Slot<Machine>,
    end: u64,
    sink: &mut impl FrameSink,
) {
    assert!(matches!(
        system.run_tvboy_with_output(&mut Play, Time::pcfx(end), slot, sink),
        RunOutcome::Reached(time) if time == Time::pcfx(end)
    ));
}

#[test]
fn one_exact_schedule_and_passive_invalid_or_empty_runs() {
    let table = Machine::resource_table();
    assert!(table.is_global() && table.closed(1));
    for kind in [TableKind::Exact, TableKind::Fast, TableKind::Audit] {
        assert!(core::ptr::eq(table, TvBoy::table(kind)));
    }
    let mut system = boot(Mc6801U4, PROGRAM);
    let mut slot = system.slot();
    let mut sink = Capture::default();
    let cut = E_TICKS + 13;
    run(&mut system, cut);
    let before = system.machine().board().clone();
    for target in [
        Time::md(cut + 1),
        Time::pcfx(cut - 1),
        Time::pcfx(PcfxTimebase::HORIZON),
        Time::pcfx(u64::MAX),
    ] {
        assert!(matches!(
            system.run_until(&mut Play, target, &mut slot),
            RunOutcome::InvalidTarget
        ));
        assert!(matches!(
            system.run_tvboy_with_output(&mut Play, target, &mut slot, &mut sink),
            RunOutcome::InvalidTarget
        ));
    }
    let mut foreign = boot(Hd6801V0P, PROGRAM).slot();
    assert!(matches!(
        system.run_tvboy_with_output(&mut Play, Time::pcfx(cut + 1), &mut foreign, &mut sink),
        RunOutcome::StateError(StateError::Identity)
    ));
    run(&mut system, cut);
    capture(&mut system, &mut slot, cut, &mut sink);
    assert_eq!(system.cut(), Time::pcfx(cut));
    assert!(system.machine().board() == &before);
    assert_eq!(sink, Capture::default());
}

#[test]
fn each_contact_is_sampled_on_its_own_falling_e() {
    for part in PARTS {
        for (button, row, mask) in [
            (Button::A, 1, 2),
            (Button::StartB, 1, 4),
            (Button::Pause, 1, 8),
            (Button::Up, 2, 2),
            (Button::Down, 2, 4),
            (Button::Left, 2, 8),
            (Button::Right, 2, 16),
        ] {
            // Drive one row low. Read P2 twice, into A then B.
            let mut system = boot(part, &[0x86, row, 0x97, 0, 0x96, 3, 0xd6, 3]);
            let sample = 10 * E_TICKS - CLOCK_TICKS;
            run(&mut system, sample);
            system.tvboy_set_button(button, true).unwrap();
            run(&mut system, sample + 1);
            system.tvboy_set_button(button, false).unwrap();
            run(&mut system, 13 * E_TICKS);
            let regs = system.machine().board().mcu().registers();
            assert_eq!((regs.a, regs.b), (0xde ^ mask, 0xde));
        }
    }
}

#[test]
fn reset_abandons_a_store_and_rephases_only_the_cartridge() {
    for part in PARTS {
        let mut system = boot(part, PROGRAM);
        system.tvboy_set_button(Button::Pause, true).unwrap();
        let cut = 24 * E_TICKS + CLOCK_TICKS + 1;
        run(&mut system, cut);
        let before = system.machine().board().clone();
        assert_eq!(before.pending_address(), Some(0x17ff));
        system.tvboy_reset().unwrap();
        let board = system.machine().board();
        assert_eq!(board.tick(), cut);
        assert_eq!(board.inputs, before.inputs);
        assert_eq!(board.vdg(), before.vdg());
        assert_eq!(board.pending_address(), None);
        assert_eq!(board.vram()[0], 0xc0);
        assert_eq!(board.mcu().signals().address, 0xfffe);
        let mut slot = system.slot();
        system.save(&mut slot).unwrap();
        run(&mut system, cut + 2 * E_TICKS);
        assert_eq!(system.machine().board().vram()[VRAM_LEN - 1], 0);
        assert_eq!(system.machine().board().mcu().registers().pc, 0xf000);
        system.load(&mut slot).unwrap();
        assert_eq!(system.cut(), Time::pcfx(cut));
        let cold = TvBoy::power_cycle(&system, NonZeroU64::new(2).unwrap()).unwrap();
        assert_eq!(cold.cut(), Time::pcfx(0));
        assert_eq!(cold.machine().media(), system.machine().media());
        assert!(cold.machine().board() == boot(part, PROGRAM).machine().board());
    }
}
