// SPDX-License-Identifier: MPL-2.0
//! Values are from \[1] appendix F unless a test says otherwise.

use super::*;

#[test]
fn register_select_follows_the_chip_register_map() {
    let expected = [
        Register::Pra,
        Register::Prb,
        Register::Ddra,
        Register::Ddrb,
        Register::Talo,
        Register::Tahi,
        Register::Tblo,
        Register::Tbhi,
        Register::TodLow,
        Register::TodMid,
        Register::TodHigh,
        Register::Unused,
        Register::Sdr,
        Register::Icr,
        Register::Cra,
        Register::Crb,
    ];
    for (select, register) in (0_u8..).zip(expected) {
        assert_eq!(Register::from_select(select), register);
        assert_eq!(Register::from_select(select | 0xF0), register);
    }
}

#[test]
fn timer_b_input_uses_control_b_bits_six_and_five() {
    assert_eq!(TimerBInput::from_control(0x9F), TimerBInput::Clock);
    assert_eq!(TimerBInput::from_control(0x20), TimerBInput::Count);
    assert_eq!(TimerBInput::from_control(0x40), TimerBInput::TimerA);
    assert_eq!(TimerBInput::from_control(0x60), TimerBInput::TimerAGated);
}

#[test]
fn port_read_returns_pin_levels() {
    let mut cia = CiaState::reset();
    assert_eq!(cia.pins(0, 0xA5), 0xA5);
    cia.port[0] = 0xF0;
    cia.direction[0] = 0xCC;
    // Outputs (1100 1100) show the latch, inputs the board level.
    assert_eq!(cia.pins(0, 0x33), 0xF3);
}

#[test]
fn interrupt_control_sets_clears_and_reads_once() {
    let mut cia = CiaState::reset();
    cia.write_mask(ICR_IR | 0x7F);
    assert_eq!(cia.mask, ICR_SOURCES);
    cia.write_mask(ICR_TA | ICR_FLAG);
    assert_eq!(cia.mask, ICR_TB | ICR_ALARM | ICR_SP);

    // A masked source is visible but does not assert the output.
    cia.pending = ICR_TA;
    assert!(!cia.interrupt());
    assert_eq!(cia.read_pending(), ICR_TA);

    cia.pending = ICR_TA | ICR_SP;
    assert!(cia.interrupt());
    assert_eq!(cia.read_pending(), ICR_IR | ICR_TA | ICR_SP);
    assert!(!cia.interrupt());
    assert_eq!(cia.read_pending(), 0);
}
