// SPDX-License-Identifier: MPL-2.0
//! The processor and the cartridge bank for the debugger's panel.

use top_core::odyssey2::cpu::{Registers, TimerMode};
use top_host_api::{Odyssey2ProcessorView, Odyssey2StackEntry, Odyssey2TimerMode};

/// Internal RAM address of the first stack level (`top_mcs48`, note 5).
const STACK: u8 = 8;
/// Steps of the timer prescaler. The register holds a larger number right
/// after `STRT T`.
const PRESCALER: u8 = 32;

/// The levels in use, newest first.
fn stack(registers: &Registers) -> alloc::vec::Vec<Odyssey2StackEntry> {
    let level = |number| {
        let ram = STACK + 2 * number;
        let [low, high] = [ram, ram + 1].map(|address| registers.ram[usize::from(address)]);
        Odyssey2StackEntry {
            ram,
            address: u16::from_le_bytes([low, high & 0x0f]),
            status: high & 0xf0,
        }
    };
    (0..registers.stack_pointer()).rev().map(level).collect()
}

/// What the registers tell. The pins and the cartridge are left out.
pub(super) fn view(registers: &Registers) -> Odyssey2ProcessorView {
    let bank = |base: usize| core::array::from_fn(|number| registers.ram[base + number]);
    Odyssey2ProcessorView {
        registers: [bank(0), bank(0x18)],
        second_bank: registers.bank_base() != 0,
        upper_memory: registers.dbf,
        stack: stack(registers),
        timer_mode: match registers.timer_mode {
            TimerMode::Stopped => Odyssey2TimerMode::Stopped,
            TimerMode::Timer => Odyssey2TimerMode::Cycles,
            TimerMode::Counter => Odyssey2TimerMode::Blanks,
        },
        timer: registers.timer,
        prescaler: Some(registers.prescaler).filter(|&count| count < PRESCALER),
        timer_flag: registers.timer_flag,
        timer_interrupt: registers.timer_enabled,
        timer_request: registers.timer_request,
        external_interrupt: registers.external_enabled,
        in_service: registers.in_service,
        ports: [registers.p1, registers.p2],
        ..Odyssey2ProcessorView::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use top_core::odyssey2::cpu::Model;

    #[test]
    fn the_stack_reads_as_return_addresses() {
        let mut registers = Registers::power_on(Model::I8048);
        assert!(view(&registers).stack.is_empty());
        registers.ram[8..12].copy_from_slice(&[0x34, 0xa2, 0x01, 0x5f]);
        registers.psw = 2;
        let entry = |ram, address, status| Odyssey2StackEntry {
            ram,
            address,
            status,
        };
        assert_eq!(
            view(&registers).stack,
            [entry(10, 0xf01, 0x50), entry(8, 0x234, 0xa0)]
        );
    }

    #[test]
    fn both_banks_and_the_timer_show() {
        let mut registers = Registers::power_on(Model::I8048);
        registers.ram[7] = 0x11;
        registers.ram[0x18] = 0x22;
        registers.timer_mode = TimerMode::Timer;
        registers.prescaler = 0xff;
        let shown = view(&registers);
        assert_eq!([shown.registers[0][7], shown.registers[1][0]], [0x11, 0x22]);
        assert_eq!(shown.timer_mode, Odyssey2TimerMode::Cycles);
        assert_eq!(shown.prescaler, None);
        registers.prescaler = 31;
        assert_eq!(view(&registers).prescaler, Some(31));
    }
}
