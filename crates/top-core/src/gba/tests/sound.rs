// SPDX-License-Identifier: MPL-2.0
//! Board gates for #495. The CPU is halted, so DMA edges follow DMA fixture 6:
//! a request at cycle `t` writes four words at `t + 5, 7, 9, 11`. Timer 0
//! with reload `FF00`, started at cycle 0, overflows at `258 + 256k`. Sample
//! `n` leaves at edge `n * 131_072` and integrates up to
//! `B(n) = floor(n * 131_072 / 375)`.

use alloc::{vec, vec::Vec};

use top_agb_ppu::ports::Mmio;
use top_bus::Size;

use super::{Samples, Trace, cut, setup, synthetic, traced};
use crate::gba::{
    Gba, GbaCut, GbaDebugExt, GbaEvent, GbaExt, GbaStateExt, GbaWriter, MasterCycle, System,
    board::ram_access,
};

const SOURCE: u32 = 0x0300_0000;
const FIFO_A: u32 = 0x0400_00a0;
const FIFO_B: u32 = 0x0400_00a4;
/// DMA1/2: enable, IRQ, special start, repeat. Halfword width and an
/// incrementing destination, both of which special mode overrides.
const REPEAT: u32 = 0xf200;
const WORDS: [u32; 8] = [
    0x4040_4040,
    0x4141_4141,
    0x4242_4242,
    0x4343_4343,
    0x4444_4444,
    0x4545_4545,
    0x4646_4646,
    0x4747_4747,
];

fn write_sound(system: &mut System<Gba>, offset: u16, size: Size, value: u32) {
    setup(system, |m| {
        m.devices.sound.mmio(
            MasterCycle(0),
            Mmio::Write {
                offset,
                size,
                value,
            },
        );
    });
}

/// Direct Sound A at full gain on both sides, Timer 0, DMA1 feeding it.
fn pcm_system(control: u32) -> System<Gba> {
    let mut system = synthetic(&[0x46c0; 16]);
    setup(&mut system, |m| {
        m.seed_halt_fixture();
        for (word, value) in (0..).zip(WORDS) {
            ram_access(&mut m.iwram, 4 * word, Size::Long, Some(value));
        }
    });
    write_sound(&mut system, 0x84, Size::Byte, 0x80);
    write_sound(&mut system, 0x82, Size::Word, 0x0304);
    setup(&mut system, |machine| {
        machine.dma.write(0, 0xbc, Size::Long, SOURCE);
        machine.dma.write(0, 0xc0, Size::Long, FIFO_A);
        machine.dma.write(0, 0xc4, Size::Long, (control << 16) | 1);
        machine.timers.write(0, 0x100, Size::Long, 0x0080_ff00);
    });
    // These writes belong to cycle 0, so the first cut is after it.
    system.run_to(cut(1), &mut ()).unwrap();
    system
}

/// One burst's beats from the request at `t`.
fn burst(t: u64, source: u32, fifo: u32, first: usize) -> Vec<(u32, u64, u32)> {
    (0..4_u32)
        .flat_map(|unit| {
            let value = WORDS[first + unit as usize];
            let at = t + u64::from(2 * unit);
            [(source + 4 * unit, at + 4, value), (fifo, at + 5, value)]
        })
        .collect()
}

fn after(cycle: u64) -> GbaCut {
    GbaCut::new(cut(cycle).edge() + 1)
}

#[test]
fn timer_refill_writes_four_words_across_restores() {
    let mut system = pcm_system(REPEAT);
    let mut slot = system.gba_slot();
    let expected = burst(258, SOURCE, FIFO_A, 0);
    for (unit, beats) in expected.chunks(2).enumerate() {
        let to = after(263 + 2 * unit as u64);
        assert_eq!(traced(&mut system, to).physical(GbaWriter::Dma(1)), beats);
        assert_eq!(
            usize::from(system.gba_sound().fifo(0).queued_words()),
            unit + 1
        );
        // Dirty the machine, then continue from the restored cut.
        system.save_gba_slot(&mut slot).unwrap();
        system.run_to(cut(800), &mut ()).unwrap();
        system.load_gba_slot(&mut slot).unwrap();
        assert_eq!(system.gba_cut(), to);
    }
    // The forced width reads back as word.
    assert_eq!(
        system.debug_peek(system.gba_cut(), 0x0400_00c6, Size::Word),
        Ok(0xf600)
    );
    // Overflow 514 holds four words; 770 holds three and refills from +16.
    let beats = traced(&mut system, after(781)).physical(GbaWriter::Dma(1));
    assert_eq!(beats, burst(770, SOURCE + 16, FIFO_A, 4));
    assert_eq!(system.gba_sound().fifo(0).queued_words(), 7);
    assert_eq!(system.gba_sound().fifo(0).sample(), 0x40);
    assert_eq!(
        system.debug_peek(system.gba_cut(), 0x0400_0202, Size::Word),
        Ok(1 << 9)
    );
}

#[test]
fn a_nonrepeating_refill_disables_the_channel() {
    let mut system = pcm_system(0xf000);
    let trace = traced(&mut system, after(1300));
    assert_eq!(
        trace.physical(GbaWriter::Dma(1)),
        burst(258, SOURCE, FIFO_A, 0)
    );
    let irqs: Vec<_> = trace
        .events
        .iter()
        .filter_map(|event| match event {
            GbaEvent::IrqRequest { at, bits } => Some((*at, *bits)),
            _ => None,
        })
        .collect();
    assert_eq!(irqs, [(cut(269), 1 << 9)]);
    assert_eq!(
        system.debug_peek(system.gba_cut(), 0x0400_00c6, Size::Word),
        Ok(0x7400)
    );
}

#[test]
fn pop_coincides_with_a_fifo_reset_and_two_refill_requests() {
    let mut system = pcm_system(REPEAT);
    for value in [0x0403_0201, 0x0807_0605, 0x0c0b_0a09] {
        write_sound(&mut system, 0xa0, Size::Long, value);
    }
    setup(&mut system, |machine| {
        machine.dma.write(0, 0xc8, Size::Long, SOURCE + 16);
        machine.dma.write(0, 0xcc, Size::Long, FIFO_B);
        machine.dma.write(0, 0xd0, Size::Long, (REPEAT << 16) | 1);
        // DMA3 is in flight already: enabled at 253, its halfword write to
        // SOUNDCNT_H (reset A) lands on the overflow cycle 258.
        ram_access(&mut machine.iwram, 0x200, Size::Word, Some(0x0b04));
        machine.dma.write(253, 0xd4, Size::Long, SOURCE + 0x200);
        machine.dma.write(253, 0xd8, Size::Long, 0x0400_0082);
        machine.dma.write(253, 0xdc, Size::Long, 0x8040_0001);
    });

    system.run_to(cut(258), &mut ()).unwrap();
    assert_eq!(system.gba_sound().fifo(0).queued_words(), 3);
    assert_eq!(system.gba_sound().fifo(0).sample(), 0);

    // The pop runs first, then the reset: the playback word survives.
    let trace = traced(&mut system, after(258));
    assert_eq!(
        trace.physical(GbaWriter::Dma(3)),
        [(0x0400_0082, 258, 0x0b04)]
    );
    let fifo = system.gba_sound().fifo(0);
    assert_eq!(
        (fifo.queued_words(), fifo.pipe_bytes(), fifo.sample()),
        (0, 3, 1)
    );

    // Both requests of that edge survive it. DMA1 goes first.
    let mut scratch = system.gba_state_scratch();
    let mut saved = vec![0; system.gba_positional_size()];
    system
        .save_gba_positional(&mut saved, &mut scratch)
        .unwrap();
    for _ in 0..2 {
        let trace = traced(&mut system, after(277));
        assert_eq!(
            trace.physical(GbaWriter::Dma(1)),
            burst(258, SOURCE, FIFO_A, 0)
        );
        assert_eq!(
            trace.physical(GbaWriter::Dma(2)),
            burst(266, SOURCE + 16, FIFO_B, 4)
        );
        assert_eq!(system.gba_sound().fifo(0).queued_words(), 4);
        assert_eq!(system.gba_sound().fifo(1).queued_words(), 4);
        system.load_gba_positional(&saved, &mut scratch).unwrap();
    }
}

#[test]
fn pcm_is_identical_across_cuts_at_the_sample_boundary() {
    // Latch 1024 is the first to see the popped 0x40: level 16384. Window 3
    // is [699, 1048), so it holds 24 of 349 cycles: 1126.
    let expected = [
        (0, [0, 0]),
        (1, [0, 0]),
        (2, [1126, 1126]),
        (3, [16384, 16384]),
    ];
    let end = GbaCut::new(4 * 131_072 + 1);
    let mut whole = pcm_system(REPEAT);
    let mut out = Samples::default();
    whole.run_to(end, &mut out).unwrap();
    assert_eq!(out.0, expected);

    // Integration edge 375 * B(3), then the emission edge of sample 3.
    for edge in [393_000, 393_001, 393_215, 393_216, 393_217] {
        let mut system = pcm_system(REPEAT);
        let mut prefix = Samples::default();
        system.run_to(GbaCut::new(edge), &mut prefix).unwrap();
        let published = if edge > 393_216 { 3 } else { 2 };
        assert_eq!(prefix.0, expected[..published], "cut {edge}");

        let mut slot = system.gba_slot();
        system.save_gba_slot(&mut slot).unwrap();
        let mut first = Samples::default();
        system.run_to(end, &mut first).unwrap();
        assert_eq!(first.0, expected[published..], "cut {edge}");
        system.load_gba_slot(&mut slot).unwrap();
        let mut again = Samples::default();
        let mut workspace = system.gba_workspace(&mut again);
        system
            .run_stoppable(end, &mut workspace, &mut Trace::default())
            .unwrap();
        assert_eq!(again.0, expected[published..], "cut {edge}");
    }
}
