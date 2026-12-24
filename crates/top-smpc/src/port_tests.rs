// SPDX-License-Identifier: MPL-2.0
//! The control ports and the collection of peripheral data. The layout of the
//! results is that of \[1] chapter 3; the wire protocol is the reading in
//! quirk 11 of the crate header.

extern crate alloc;

use alloc::{vec, vec::Vec};

use super::port::{PINS, Peripheral, Ports, TH, TL, TR, Unplugged};
use super::tests::{advance, smpc, write};
use super::*;

/// A control pad that shows four fixed levels.
#[derive(Clone)]
struct Pad;

/// The results of [`Pad`]: Right, C and L are down.
const PAD_RESULT: [u8; 4] = [0xF1, 0x02, 0x7D, 0xF7];

impl Peripheral for Pad {
    fn pins(&mut self, driven: u8, _: u8) -> u8 {
        TL | match (driven & TH != 0, driven & TR != 0) {
            (true, true) => 0x4,
            (false, true) => 0x7,
            (true, false) => 0xD,
            (false, false) => 0xF,
        }
    }
}

/// A device that speaks the handshake: `halves` go out one per TR edge.
#[derive(Clone)]
struct Talker {
    /// Levels of the data pins at the two identification reads.
    identity: [u8; 2],
    halves: Vec<u8>,
    at: usize,
    request: bool,
}

impl Talker {
    fn new(identity: [u8; 2], bytes: &[u8]) -> Self {
        let halves = bytes.iter().flat_map(|byte| [byte >> 4, byte & 0xF]);
        Self {
            identity,
            halves: halves.collect(),
            at: 0,
            request: true,
        }
    }
}

impl Peripheral for Talker {
    fn pins(&mut self, driven: u8, _: u8) -> u8 {
        let request = driven & TR != 0;
        if driven & TH != 0 {
            self.at = 0;
            self.request = true;
            return TL | self.identity[0];
        }
        if request != self.request {
            self.request = request;
            self.at += 1;
        }
        let half = match self.at {
            0 => self.identity[1],
            at => self.halves.get(at - 1).copied().unwrap_or(0xF),
        };
        half | if request { TL } else { 0 }
    }
}

/// Identity levels of a device with the handshake.
const SPEAKS: [u8; 2] = [1, 1];

fn start(chip: &mut Smpc, ireg0: u8, ireg1: u8, ports: &mut Ports<'_>) {
    for (offset, value) in [
        (reg::IREG0, ireg0),
        (reg::IREG0 + 2, ireg1),
        (reg::IREG0 + 4, 0xF0),
        (reg::SF, 1),
        (reg::COMREG, Command::Intback as u8),
    ] {
        chip.write(offset, value, ports);
    }
}

/// Run until the program waits or has an effect; return the time as well.
fn settle(chip: &mut Smpc, ports: &mut Ports<'_>) -> (Effect, u32) {
    let mut time = 0;
    loop {
        let run = chip.next_event().unwrap_or(0);
        time += run;
        let effect = chip.advance(run, Inputs::default(), ports);
        if effect != Effect::None || chip.next_event().is_none() {
            return (effect, time);
        }
        assert!(time < 1_000_000);
    }
}

/// Collect everything without the status block: the passes with their status.
fn collect(ireg1: u8, ports: &mut Ports<'_>) -> Vec<(u8, [u8; OREGS])> {
    let mut chip = smpc();
    start(&mut chip, 0, ireg1, ports);
    let mut passes = Vec::new();
    let mut request = 0x80;
    loop {
        let (effect, _) = settle(&mut chip, ports);
        assert_eq!(effect, Effect::SystemManagerInterrupt);
        passes.push((chip.state().sr, chip.state().oreg));
        if !chip.state().busy {
            assert_eq!(passes.last().map(|pass| pass.0 & 0x20), Some(0));
            return passes;
        }
        chip.write(reg::IREG0, request, ports);
        request ^= 0x80;
    }
}

#[test]
fn two_control_pads_give_eight_bytes() {
    let passes = collect(0x08, &mut [&mut Pad, &mut Pad]);
    let [(status, oreg)] = passes[..] else {
        panic!("one pass expected");
    };
    assert_eq!(status, 0xC0);
    assert_eq!(oreg[..4], PAD_RESULT);
    assert_eq!(oreg[4..8], PAD_RESULT);
}

#[test]
fn an_empty_port_and_a_port_that_is_left_out() {
    let passes = collect(0x08, &mut [&mut Unplugged, &mut Pad]);
    assert_eq!(passes[0].1[0], 0xF0);
    assert_eq!(passes[0].1[1..5], PAD_RESULT);
    // Port 1 in 0-byte mode takes no room; the modes show in the status.
    let passes = collect(0x38, &mut [&mut Pad, &mut Unplugged]);
    assert_eq!(passes[0].0, 0xC3);
    assert_eq!(passes[0].1[0], 0xF0);
    assert_eq!(collect(0xF8, &mut [&mut Pad, &mut Pad])[0].0, 0xCF);
}

#[test]
fn a_device_with_handshake_is_read_on_each_port() {
    let analogue = Talker::new(SPEAKS, &[0x16, 1, 2, 3, 4, 5, 6]);
    let expected = [0xF1, 0x16, 1, 2, 3, 4, 5, 6];
    let passes = collect(0x08, &mut [&mut analogue.clone(), &mut Unplugged]);
    assert_eq!(passes[0].1[..8], expected);
    let passes = collect(0x08, &mut [&mut Unplugged, &mut analogue.clone()]);
    assert_eq!(passes[0].1[1..9], expected);
}

#[test]
fn a_mouse_has_its_own_identifier() {
    let mut mouse = Talker::new([0, 0xF], &[0xFF, 0x05, 0x10, 0xF0]);
    let passes = collect(0x08, &mut [&mut mouse, &mut Unplugged]);
    assert_eq!(passes[0].1[..5], [0xF1, 0xE3, 0x05, 0x10, 0xF0]);
}

#[test]
fn an_unknown_device_shows_its_type_and_no_connector() {
    let mut other = Talker::new([0, 0], &[]);
    let passes = collect(0x08, &mut [&mut other, &mut Pad]);
    assert_eq!(passes[0].1[..2], [0, 0xF1]);
}

/// A six-way multitap with 15 data bytes on each tap but the last, which is
/// empty.
fn multitap() -> (Talker, Vec<u8>) {
    // Identifier 41h, the number of taps and a half that is not used.
    let mut wire = vec![0x41, 0x60];
    let mut result = vec![0x16];
    for tap in 0..5_u8 {
        let device = [0x1F].into_iter().chain((0..15).map(|n| tap << 4 | n));
        wire.extend(device.clone());
        result.extend(device);
    }
    wire.push(0xFF);
    result.push(0xFF);
    (Talker::new(SPEAKS, &wire), result)
}

#[test]
fn a_multitap_goes_over_several_passes() {
    let (mut tap, expected) = multitap();
    let passes = collect(0x08, &mut [&mut tap, &mut Unplugged]);
    // 82 bytes and the empty port.
    let status: Vec<u8> = passes.iter().map(|pass| pass.0).collect();
    assert_eq!(status, [0xE0, 0xA0, 0x80]);
    let bytes: Vec<u8> = passes.iter().flat_map(|pass| pass.1).collect();
    assert_eq!(bytes[..82], expected);
    assert_eq!(bytes[82], 0xF0);
}

#[test]
fn results_that_fill_the_registers_need_no_second_pass() {
    // 17 + 15 bytes.
    let mut first = Talker::new(SPEAKS, &[0x1F; 16]);
    let mut second = Talker::new(SPEAKS, &[0x1D; 14]);
    let passes = collect(0x08, &mut [&mut first, &mut second]);
    assert_eq!(passes.len(), 1);
    assert_eq!(passes[0].0, 0xC0);
    assert_eq!(passes[0].1[31], 0x1D);
}

#[test]
fn status_and_peripheral_data_come_one_after_the_other() {
    let mut chip = smpc();
    let ports: &mut Ports<'_> = &mut [&mut Pad, &mut Pad];
    start(&mut chip, 1, 0x08, ports);
    assert_eq!(settle(&mut chip, ports).0, Effect::SystemManagerInterrupt);
    assert_eq!(chip.state().sr, 0x6F);
    assert_eq!(chip.state().oreg[9], Area::Japan as u8);
    assert!(chip.state().busy);
    // Nothing more happens until software changes the continue bit.
    assert_eq!(chip.advance(10_000, Inputs::default(), ports), Effect::None);
    chip.write(reg::IREG0, 0x80, ports);
    assert_eq!(settle(&mut chip, ports).0, Effect::SystemManagerInterrupt);
    assert_eq!(chip.state().sr, 0xC0);
    assert_eq!(chip.state().oreg[..4], PAD_RESULT);
    assert!(!chip.state().busy);
}

#[test]
fn a_break_ends_the_command_at_both_requests() {
    // After the status block.
    let mut chip = smpc();
    let ports: &mut Ports<'_> = &mut [&mut Pad, &mut Pad];
    start(&mut chip, 1, 0x08, ports);
    settle(&mut chip, ports);
    chip.write(reg::IREG0, 0x40, ports);
    assert_eq!(settle(&mut chip, ports).0, Effect::None);
    assert!(!chip.state().busy);
    chip.write(reg::IREG0, 0xC0, ports);
    assert_eq!(settle(&mut chip, ports).0, Effect::None);
    // Between two passes.
    let mut chip = smpc();
    let ports: &mut Ports<'_> = &mut [&mut multitap().0, &mut Pad];
    start(&mut chip, 0, 0x08, ports);
    settle(&mut chip, ports);
    assert!(chip.state().busy);
    chip.write(reg::IREG0, 0xC0, ports);
    assert_eq!(settle(&mut chip, ports).0, Effect::None);
    assert!(!chip.state().busy);
}

#[test]
fn nothing_wanted_ends_without_an_interrupt() {
    let mut chip = smpc();
    let ports: &mut Ports<'_> = &mut [&mut Pad, &mut Pad];
    start(&mut chip, 0, 0, ports);
    assert_eq!(settle(&mut chip, ports).0, Effect::None);
    assert!(!chip.state().busy);
}

#[test]
fn collection_waits_for_the_end_of_the_blank() {
    let mut chip = smpc();
    let ports: &mut Ports<'_> = &mut [&mut Pad, &mut Pad];
    chip.set_blank(true, false);
    start(&mut chip, 0, 0x0A, ports);
    assert_eq!(settle(&mut chip, ports).0, Effect::None);
    assert!(chip.state().busy);
    chip.set_blank(false, false);
    assert_eq!(settle(&mut chip, ports).0, Effect::SystemManagerInterrupt);
}

#[test]
fn a_new_blank_stops_a_collection() {
    let mut chip = smpc();
    let ports: &mut Ports<'_> = &mut [&mut Pad, &mut Pad];
    start(&mut chip, 0, 0x0A, ports);
    chip.advance(700, Inputs::default(), ports);
    chip.set_blank(true, false);
    assert_eq!(settle(&mut chip, ports).0, Effect::None);
    assert!(!chip.state().busy);
    // The lines are inputs again.
    assert_eq!(chip.state().own_ddr, [0; 2]);
}

/// The time from the end of the blank to the interrupt in each of `frames`.
fn collection_ends(ireg1: u8, frames: usize) -> Vec<u32> {
    const BLANK: u32 = 10_000;
    const FRAME: u32 = 66_667;
    let mut chip = smpc();
    let ports: &mut Ports<'_> = &mut [&mut Pad, &mut Pad];
    let mut ends = Vec::new();
    for _ in 0..frames {
        chip.set_blank(true, false);
        start(&mut chip, 0, ireg1, ports);
        assert_eq!(chip.advance(BLANK, Inputs::default(), ports), Effect::None);
        chip.set_blank(false, false);
        let (effect, time) = settle(&mut chip, ports);
        assert_eq!(effect, Effect::SystemManagerInterrupt);
        ends.push(time);
        chip.advance(FRAME - BLANK - time, Inputs::default(), ports);
    }
    ends
}

#[test]
fn an_optimised_collection_moves_to_the_end_of_the_frame() {
    let plain = collection_ends(0x0A, 3);
    assert!(plain.iter().all(|time| *time == plain[0]), "{plain:?}");
    let optimised = collection_ends(0x08, 3);
    assert_eq!(optimised[0], plain[0]);
    // 5000 periods before the next blank.
    assert_eq!(optimised[1], 66_667 - 10_000 - 5000);
    assert_eq!(optimised[2], optimised[1]);
}

#[test]
fn a_round_trip_goes_on_at_any_point_of_intback() {
    let (tap, _) = multitap();
    let run = |cut: Option<u32>| {
        let mut chip = smpc();
        let mut device = tap.clone();
        let ports: &mut Ports<'_> = &mut [&mut device, &mut Pad];
        start(&mut chip, 1, 0x08, ports);
        let mut trace = Vec::new();
        let mut request = 0x80;
        for step in 0.. {
            if Some(step) == cut {
                let mut saved = SmpcState::power_on();
                chip.save_scalars(&mut saved);
                assert!(Smpc::validate(&saved, chip.config()).is_ok(), "{step}");
                chip = smpc();
                chip.load_scalars(&saved);
            }
            let time = chip.next_event().unwrap_or(0);
            let effect = chip.advance(time, Inputs::default(), ports);
            if effect == Effect::SystemManagerInterrupt {
                trace.push((step, *chip.state()));
                if !chip.state().busy {
                    return (step, trace);
                }
                chip.write(reg::IREG0, request, ports);
                request ^= 0x80;
            }
        }
        unreachable!()
    };
    let (steps, expected) = run(None);
    assert!(steps > 200);
    for cut in (0..steps).step_by(7) {
        assert_eq!(run(Some(cut)).1, expected, "cut at {cut}");
    }
}

#[test]
fn forged_programs_are_refused() {
    let base = SmpcState::power_on();
    let forged = [
        SmpcState { step: 16, ..base },
        SmpcState { port: 2, ..base },
        SmpcState {
            position: 64,
            ..base
        },
        SmpcState { filled: 18, ..base },
        SmpcState { sent: 1, ..base },
        SmpcState {
            pins: [0x80, 0],
            ..base
        },
        SmpcState {
            step: intback::step::LOW,
            expect: intback::expect::DATA,
            ..base
        },
    ];
    for state in &forged {
        assert!(Smpc::validate(state, smpc().config()).is_err());
    }
}

/// A device that only pulls the pins in `low` down.
struct Pulls {
    low: u8,
}

impl Peripheral for Pulls {
    fn pins(&mut self, _: u8, _: u8) -> u8 {
        PINS & !self.low
    }
}

#[test]
fn a_direct_port_reads_the_latch_on_outputs_and_the_device_on_inputs() {
    let mut chip = smpc();
    let ports: &mut Ports<'_> = &mut [&mut Pulls { low: 0x43 }, &mut Unplugged];
    chip.write(reg::DDR1, 0x60, ports);
    chip.write(reg::PDR1, 0x40, ports);
    // Not in direct mode yet: every pin is an input.
    assert_eq!(chip.read(reg::PDR1), Some(0x3C));
    chip.write(reg::IOSEL, 1, ports);
    // Pin 6 is an output and high, pin 5 an output and low.
    assert_eq!(chip.read(reg::PDR1), Some(0x5C));
    // Without a device the inputs are pulled up.
    chip.write(reg::IOSEL, 3, ports);
    chip.write(reg::DDR2, 0x0F, ports);
    chip.write(reg::PDR2, 0xF5, ports);
    assert_eq!(chip.read(reg::PDR2), Some(0x75));
}

#[test]
fn a_direct_port_controls_a_pad() {
    let mut chip = smpc();
    let ports: &mut Ports<'_> = &mut [&mut Unplugged, &mut Pad];
    chip.write(reg::DDR2, 0x60, ports);
    chip.write(reg::IOSEL, 2, ports);
    for (lines, data) in [(0x60, 0x4), (0x20, 0x7), (0x40, 0xD), (0x00, 0xF)] {
        chip.write(reg::PDR2, lines, ports);
        assert_eq!(chip.read(reg::PDR2), Some(lines | 0x10 | data));
    }
}

#[test]
fn a_low_pin_6_latches_the_counters_when_enabled() {
    let mut chip = smpc();
    let mut gun = Pulls { low: 0 };
    write(&mut chip, reg::EXLE, 1);
    chip.refresh_ports(&mut [&mut gun, &mut Unplugged]);
    assert!(!chip.external_latch());
    gun.low = TH;
    chip.refresh_ports(&mut [&mut gun, &mut Unplugged]);
    assert!(chip.external_latch());
    gun.low = 0;
    chip.refresh_ports(&mut [&mut gun, &mut Unplugged]);
    assert!(!chip.external_latch());
    // The other port is not enabled.
    gun.low = TH;
    chip.refresh_ports(&mut [&mut Unplugged, &mut gun]);
    assert!(!chip.external_latch());
    write(&mut chip, reg::EXLE, 2);
    assert!(chip.external_latch());
    assert_eq!(advance(&mut chip, 0, Inputs::default()), Effect::None);
}
