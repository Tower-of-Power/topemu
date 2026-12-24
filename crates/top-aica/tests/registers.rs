// SPDX-License-Identifier: MPL-2.0
//! Slot fields and interrupt routing, checked with the register values that a
//! public sound driver (`KallistiOS`) writes for a known sound.
use top_aica::common::{CommonRegs, Interrupt};
use top_aica::slot::{SLOT_WORDS, SampleFormat, SlotRegs};

fn slot_with(writes: &[(u32, u16)]) -> SlotRegs {
    let mut slot = SlotRegs::cleared();
    for &(offset, value) in writes {
        slot.raw[SlotRegs::index(offset).expect("a register")] = value;
    }
    slot
}

#[test]
fn driver_key_on_sequence() {
    // Looped ADPCM at 0x12_3456, 22 050 Hz, centre, filter off.
    let slot = slot_with(&[
        (0x00, 0xC000 | 0x0200 | (2 << 7) | 0x12),
        (0x04, 0x3456),
        (0x08, 0x0010),
        (0x0C, 0x8000),
        (0x10, 0x001F),
        (0x14, 0x001F),
        (0x18, 0xF << 11),
        (0x24, 0x0F00),
        (0x28, 0x1024),
    ]);
    assert!(slot.key_on() && slot.looped() && !slot.noise());
    assert_eq!(slot.format(), SampleFormat::Adpcm);
    assert_eq!(slot.sample_address(), 0x12_3456);
    assert_eq!((slot.loop_start(), slot.loop_end()), (0x10, 0x8000));
    assert_eq!((slot.attack_rate(), slot.release_rate()), (31, 31));
    assert_eq!((slot.decay1_rate(), slot.decay2_rate()), (0, 0));
    // Octave -1, no fraction: half the output rate.
    assert_eq!((slot.octave(), slot.frequency_number()), (0xF, 0));
    assert_eq!((slot.send_level(), slot.pan()), (15, 0));
    assert_eq!((slot.total_level(), slot.resonance()), (0x10, 4));
    assert!(slot.filter_off());
}

#[test]
fn frequency_number_is_ten_bits() {
    let slot = slot_with(&[(0x18, 0x7FFF)]);
    assert_eq!((slot.octave(), slot.frequency_number()), (0xF, 0x3FF));
}

#[test]
fn envelope_and_dsp_fields_do_not_overlap() {
    let slot = slot_with(&[
        (0x10, (1 << 11) | (2 << 6) | 3),
        (0x14, (1 << 14) | (9 << 10) | (5 << 5) | 6),
        (0x20, 0x00A3),
        (0x2C, 0xFFFF),
        (0x3C, 0x0123),
    ]);
    assert_eq!(
        (slot.decay2_rate(), slot.decay1_rate(), slot.attack_rate()),
        (1, 2, 3)
    );
    assert!(slot.loop_start_link());
    assert_eq!(
        (
            slot.key_rate_scaling(),
            slot.decay_level(),
            slot.release_rate()
        ),
        (9, 5, 6)
    );
    assert_eq!((slot.dsp_level(), slot.dsp_input()), (0xA, 3));
    assert_eq!(
        (slot.filter_level(0), slot.filter_level(4)),
        (0x1FFF, 0x123)
    );
}

#[test]
fn register_index() {
    assert_eq!(SlotRegs::index(0x44), Some(SLOT_WORDS - 1));
    assert_eq!(SlotRegs::index(0x48), None);
    // Slot 1 repeats the layout 0x80 bytes later.
    assert_eq!(SlotRegs::index(0x84), Some(1));
}

#[test]
fn arm_interrupt_levels() {
    // The driver's level registers: MIDI input 5, DMA end 3, timer A 2.
    let mut regs = CommonRegs::power_on();
    assert!(regs.arm_reset);
    regs.arm_level = [0x18, 0x50, 0x08];
    regs.raise(Interrupt::TimerA);
    assert_eq!(regs.arm_request_level(), 0, "not enabled");
    regs.arm_enable = 0x40;
    assert_eq!(regs.arm_request_level(), 2);
    regs.arm_enable = 0x7FF;
    regs.raise(Interrupt::DmaEnd);
    assert_eq!(regs.arm_request_level(), 3);
    regs.raise(Interrupt::MidiIn);
    assert_eq!(regs.arm_request_level(), 5);
}

#[test]
fn sources_above_seven_share_a_level_bit() {
    let mut regs = CommonRegs::power_on();
    regs.arm_enable = 0x7FF;
    regs.arm_level = [0x80, 0, 0x80];
    for source in [
        Interrupt::TimerB,
        Interrupt::TimerC,
        Interrupt::MidiOut,
        Interrupt::Sample,
    ] {
        regs.arm_pending = source.mask();
        assert_eq!(regs.arm_request_level(), 5, "{source:?}");
    }
}

#[test]
fn main_interrupt_needs_its_own_enable() {
    let mut regs = CommonRegs::power_on();
    regs.arm_enable = 0x7FF;
    regs.raise(Interrupt::Software);
    assert!(!regs.main_interrupt());
    regs.main_enable = 1 << 5;
    assert!(regs.main_interrupt());
}
