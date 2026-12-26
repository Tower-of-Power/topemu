// SPDX-License-Identifier: MPL-2.0

use top_akiko::EEPROM_DEVICE_TYPE;
use top_cia8520::{CR_START, ICR_IR, ICR_TA};
use top_m68020::ea::Size;

use super::*;
use crate::machine::write_steps;
use crate::testing::{
    CUSTOM, PROGRAM, STACK, START, console, finish, launch, open_read, program, read,
    read_register, steps, write, write_register,
};

const CIA_A_BASE: u32 = 0x00BF_E001;
const CIA_B_BASE: u32 = 0x00BF_D000;

fn cia(base: u32, register: u32) -> u32 {
    base + (register << 8)
}

#[test]
fn the_processor_starts_in_the_rom() {
    let mut machine = Machine::new(launch(Standard::Pal)).unwrap();
    // Two vectors, then two long words of the program. Each takes two cycles
    // of three clocks: 24 clocks, or 6 steps.
    steps(&mut machine, 3);
    assert_eq!(machine.cpu.registers.a[7], STACK);
    assert_eq!(machine.cpu.registers.pc, START);
    assert_eq!(machine.cpu.bus.pipe.filled, 0);
    steps(&mut machine, 3);
    let pipe = machine.cpu.bus.pipe;
    assert_eq!(pipe.words, [0x4E71, 0x1234, 0x5678]);
    assert_eq!(pipe.holding, PROGRAM[1]);
    assert_eq!(pipe.holding_address, START + 4);
    assert!(machine.cpu.bus.transfer.is_none());
}

#[test]
fn breakpoint_acknowledge_cannot_fetch_a_replacement_from_the_overlay() {
    let mut image = launch(Standard::Pal);
    program(&mut image, 0x100, &[0x484F]); // BKPT #7
    program(&mut image, 7 * 4, &[0x50C0]); // ST D0 if decoded as a ROM read
    program(&mut image, 4 * 4, &[0x00F8, 0x0200]);
    program(&mut image, 0x200, &[0x4E72, 0x2700]);
    let mut machine = Machine::new(image).unwrap();
    steps(&mut machine, 64);
    let regs = &machine.cpu.registers;
    assert!(regs.stopped);
    assert_eq!((regs.pc, regs.d[0]), (0x00F8_0204, 0));
    assert_eq!(regs.a[7], STACK - 8);
    assert_eq!(ram::read_word(machine.chip_ram(), STACK - 2), 4 * 4);
}

#[test]
fn moves_in_cpu_space_cannot_read_or_write_chip_ram() {
    let mut image = launch(Standard::Pal);
    program(
        &mut image,
        0x100,
        &[
            0x50C0, // ST D0
            0x50C1, // ST D1
            0x4E7B, 0x0000, // MOVEC D0,SFC
            0x4E7B, 0x0001, // MOVEC D0,DFC
            0x0E97, 0x0800, // MOVES.L D0,(A7)
            0x0E97, 0x1000, // MOVES.L (A7),D1
            0x4E72, 0x2700, // STOP #$2700
        ],
    );
    let mut machine = Machine::new(image).unwrap();
    crate::testing::store(&mut machine, STACK as usize, &[0xABCD, 0x1234]);
    steps(&mut machine, 64);
    let regs = &machine.cpu.registers;
    assert!(regs.stopped);
    assert_eq!((regs.sfc, regs.dfc), (FC_CPU, FC_CPU));
    assert_eq!((regs.d[0], regs.d[1]), (0xFF, 0));
    assert_eq!(ram::read_long(machine.chip_ram(), STACK), 0xABCD_1234);
}

#[test]
fn the_overlay_ends_with_a_write_to_cia_a() {
    let machine = &mut console(Standard::Pal);
    write(machine, 0, Size::Long, 0x1111_2222);
    assert_eq!(read(machine, 0, Size::Long), STACK);
    write(machine, cia(CIA_B_BASE, 2), Size::Byte, 0);
    assert!(machine.board.overlay);
    write(machine, cia(CIA_A_BASE, 2), Size::Byte, 3);
    assert!(!machine.board.overlay);
    // The write went to the ROM: memory has its first contents.
    let first = ram::read_long(machine.chip_ram(), 0);
    assert_ne!(first, 0x1111_2222);
    assert_eq!(read(machine, 0, Size::Long), first);
    assert_eq!(read(machine, 0x00F8_0000, Size::Long), STACK);
    assert_eq!(read(machine, 0x00E0_0020, Size::Long), 0xCAFE_F00D);
}

#[test]
fn chip_ram_takes_every_size_and_alignment() {
    let machine = &mut console(Standard::Pal);
    let base = 0x0010_0000;
    let mut expected = [0_u8; 16];
    assert!(machine.ram.fill(base as usize, 16, 0));
    let mut value = 0x1122_3344_u32;
    for offset in 0..8 {
        for (size, bytes) in [(Size::Byte, 1), (Size::Word, 2), (Size::Long, 4)] {
            value = value.rotate_left(5) ^ 0x0F1E_2D3C;
            write(machine, base + offset, size, value);
            let at = offset as usize;
            let written = &value.to_be_bytes()[4 - bytes..];
            expected[at..at + bytes].copy_from_slice(written);
            assert_eq!(machine.ram.bytes()[base as usize..][..16], expected);
            let mut long = [0; 4];
            long[4 - bytes..].copy_from_slice(written);
            assert_eq!(read(machine, base + offset, size), u32::from_be_bytes(long));
        }
    }
}

/// `top_aga::access` quirks 1 and 2: two steps from the end of a step, and
/// two more for the second half of a long word at a port of 16 bits.
#[test]
fn a_transfer_on_the_chip_bus_takes_its_slots() {
    let machine = &mut console(Standard::Pal);
    assert_eq!(write(machine, 0x0010_0000, Size::Long, 1), 2);
    assert_eq!(write(machine, 0x0010_0002, Size::Long, 1), 4);
    assert_eq!(write(machine, CUSTOM + 0x180, Size::Long, 1), 4);
}

#[test]
fn custom_registers_answer_from_their_chip() {
    let machine = &mut console(Standard::Ntsc);
    write_register(machine, Reg::INTENA, 0xC028);
    assert_eq!(read_register(machine, Reg::INTENAR), 0x4028);
    write_register(machine, Reg::DMACON, 0x8203);
    assert_eq!(read_register(machine, Reg::DMACONR) & 0x07FF, 0x0203);
    assert_eq!(read_register(machine, Reg::VPOSR) & 0x7F00, 0x3300);
    assert_eq!(read_register(machine, Reg::LISAID), 0x00F8);
    assert_eq!(read_register(machine, Reg::DMACON), 0);
    // The same registers at another address.
    let mirror = 0x00C0_0000 + u32::from(Reg::INTENAR.offset());
    assert_eq!(read(machine, mirror, Size::Word), 0x4028);

    // A byte is on both halves of the word.
    write(machine, CUSTOM + 0x180, Size::Byte, 0x0A);
    assert_eq!(machine.lisa.palette.rgb(0), 0x00AA_00AA);
    // A long word goes to two registers.
    write(machine, CUSTOM + 0x180, Size::Long, 0x0123_0456);
    assert_eq!(machine.lisa.palette.rgb(0), 0x0011_2233);
    assert_eq!(machine.lisa.palette.rgb(1), 0x0044_5566);
}

#[test]
fn a_channel_of_paula_has_its_registers() {
    let machine = &mut console(Standard::Pal);
    for (offset, value) in [(0xB4, 9), (0xB6, 200), (0xB8, 33)] {
        write_register(machine, Reg::new(offset), value);
    }
    let channel = &machine.paula.audio[1];
    assert_eq!(
        (channel.length, channel.period, channel.effective_volume()),
        (9, 200, 33)
    );
    assert_eq!(machine.paula.audio[0].length, 0);
    write_register(machine, Reg::SERPER, 372);
    assert_eq!(machine.paula.serial.period, 372);
}

#[test]
fn the_identification_comes_bit_by_bit() {
    let machine = &mut console(Standard::Pal);
    for _ in 0..2 {
        write(machine, 0x00DE_1000, Size::Byte, 0);
        let bits = (0..8).fold(0, |bits, _| {
            bits << 1 | read(machine, 0x00DE_1000, Size::Byte) >> 7
        });
        assert_eq!(bits, 0xF1);
    }
    assert_eq!(read(machine, 0x00DE_1000, Size::Byte), 0);
    assert_eq!(read(machine, 0x00DE_0000, Size::Long), 0);
}

#[test]
fn addresses_without_a_unit_read_zero() {
    let machine = &mut console(Standard::Pal);
    for address in [0x0020_0000, 0x00B8_8000, 0x00E8_0000, 0x00F0_0000] {
        assert_eq!(read(machine, address, Size::Long), 0);
        write(machine, address, Size::Long, u32::MAX);
    }
}

/// `top_cia8520::access`: an access that arrives in phase 24, right after the
/// one before it, takes 80 crystal periods.
#[test]
fn an_adapter_waits_for_the_e_clock() {
    let machine = &mut console(Standard::Pal);
    write(machine, cia(CIA_B_BASE, 3), Size::Byte, 0xFF);
    // The transfer ended at the start of the last step, which has phase 3.
    assert_eq!(machine.board.e_phase, 4);
    for phase in 0..5 {
        while machine.board.e_phase != phase {
            steps(machine, 1);
        }
        open_read(machine, cia(CIA_B_BASE, 3), Size::Byte);
        let register = access(8 * phase).register / 8;
        // The step that ends with the transfer opened counts too.
        assert_eq!(machine.board.adapter.left, register + 4);
        assert_eq!(finish(machine), u32::from(register) + 4);
        assert_eq!(machine.cpu.bus.pipe.holding, 0xFF);
    }
}

#[test]
fn each_adapter_has_its_half_of_the_bus() {
    let machine = &mut console(Standard::Pal);
    // DDRA and DDRB of both, with bytes and then with a word.
    write(machine, cia(CIA_A_BASE, 3), Size::Byte, 0x5A);
    write(machine, cia(CIA_B_BASE, 3), Size::Byte, 0xA5);
    assert_eq!(machine.cias[CIA_A].direction[1], 0x5A);
    assert_eq!(machine.cias[CIA_B].direction[1], 0xA5);
    let even = cia(CIA_A_BASE, 3) - 1;
    assert_eq!(read(machine, even, Size::Word), 0x005A);
    assert_eq!(read(machine, cia(CIA_B_BASE, 3), Size::Word), 0xA500);
    write(machine, even, Size::Word, 0x1234);
    assert_eq!(machine.cias[CIA_A].direction[1], 0x34);
    write(machine, cia(CIA_B_BASE, 3), Size::Word, 0x1234);
    assert_eq!(machine.cias[CIA_B].direction[1], 0x12);
    // A byte at the other half: a write arrives and a read does not.
    write(machine, even, Size::Byte, 0x77);
    assert_eq!(machine.cias[CIA_A].direction[1], 0x77);
    assert_eq!(read(machine, even, Size::Byte), 0);
}

#[test]
fn a_timer_interrupts_until_its_register_is_read() {
    let machine = &mut console(Standard::Pal);
    write_register(machine, Reg::INTENA, 0xC008);
    write(
        machine,
        cia(CIA_A_BASE, 13),
        Size::Byte,
        u32::from(ICR_IR | ICR_TA),
    );
    write(machine, cia(CIA_A_BASE, 4), Size::Byte, 9);
    write(machine, cia(CIA_A_BASE, 5), Size::Byte, 0);
    write(machine, cia(CIA_A_BASE, 14), Size::Byte, CR_START.into());
    assert_eq!(machine.interrupt_level(), 0);
    // Ten E clocks.
    steps(machine, 60);
    assert_eq!(machine.interrupt_level(), 2);
    // The line is still low, so the request comes back.
    write_register(machine, Reg::INTREQ, 0x0008);
    assert_eq!(machine.interrupt_level(), 2);
    write(machine, cia(CIA_A_BASE, 14), Size::Byte, 0);
    let pending = read(machine, cia(CIA_A_BASE, 13), Size::Byte);
    assert_eq!(pending, u32::from(ICR_IR | ICR_TA));
    write_register(machine, Reg::INTREQ, 0x0008);
    assert_eq!(machine.interrupt_level(), 0);
}

#[test]
fn akiko_converts_and_ignores_small_accesses() {
    let machine = &mut console(Standard::Pal);
    assert_eq!(read(machine, 0x00B8_0000, Size::Long), 0xC0CA_CAFE);
    assert_eq!(read(machine, 0x00B8_0042, Size::Word), 0xCAFE);
    let port = 0x00B8_0038;
    for _ in 0..8 {
        write(machine, port, Size::Long, 0x0100_0100);
    }
    write(machine, port, Size::Word, 0xFFFF);
    assert_eq!(read(machine, port, Size::Word), 0);
    assert_eq!(read(machine, port, Size::Long), 0xAAAA_AAAA);
    assert_eq!(read(machine, port, Size::Long), 0);
}

/// Writes one byte into the save memory over the two lines of Akiko, as a
/// driver does, and waits for the chip.
#[test]
fn the_save_chip_is_on_the_lines_of_akiko() {
    const LINES: u32 = 0x00B8_0030;
    fn set(machine: &mut Machine, clock: bool, data: bool) {
        let level = u32::from(clock) << 7 | u32::from(data) << 6;
        write(machine, LINES, Size::Byte, level);
    }
    let machine = &mut console(Standard::Pal);
    set(machine, true, true);
    write(machine, LINES + 2, Size::Byte, 0xC0);
    assert_eq!(read(machine, LINES + 2, Size::Byte), 0xC0);
    set(machine, true, false);
    for byte in [EEPROM_DEVICE_TYPE << 4 | 2, 0x34, 0x5A] {
        for bit in (0..8).rev() {
            let data = byte >> bit & 1 != 0;
            set(machine, false, data);
            set(machine, true, data);
        }
        // The chip answers on the data line, which is left to it.
        set(machine, false, true);
        write(machine, LINES + 2, Size::Byte, 0x80);
        set(machine, true, true);
        assert_eq!(read(machine, LINES, Size::Byte), 0x80);
        set(machine, false, true);
        write(machine, LINES + 2, Size::Byte, 0xC0);
    }
    set(machine, false, false);
    set(machine, true, false);
    set(machine, true, true);
    assert_eq!(machine.save_bytes()[0x134], 0xFF);
    let left = machine.save_chip.left;
    // 5 ms are 17,734.5 steps.
    assert_eq!(write_steps(machine.time()), 17_735);
    assert!((17_700..=17_735).contains(&left));
    steps(machine, left - 1);
    assert_eq!(machine.save_bytes()[0x134], 0xFF);
    steps(machine, 1);
    assert_eq!(machine.save_bytes()[0x134], 0x5A);
    assert!(!machine.save_chip.chip.writing());
}
