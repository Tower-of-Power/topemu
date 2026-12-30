// SPDX-License-Identifier: MPL-2.0
//! Unit and synthetic program tests for `top-pic16c5x`.

extern crate std;

use std::vec::Vec;
use top_state::{Pod, Put, StateError, Stateful, file};

use crate::{
    Config, MIDWAY_U64_TRAILER_BYTES, NullBus, OPTION_PSA, OPTION_T0CS, OPTION_T0SE, Pic16c5x,
    Pic16c5xBus, Port, RomLoadError, STATUS_C, STATUS_DC, STATUS_PA0, STATUS_PA1, STATUS_PD,
    STATUS_TO, STATUS_Z, State, Variant,
};

const DEST_W: u8 = 0;
const DEST_F: u8 = 1;

const REG_INDF: u8 = 0x00;
const REG_TMR0: u8 = 0x01;
const REG_PCL: u8 = 0x02;
const REG_STATUS: u8 = 0x03;
const REG_FSR: u8 = 0x04;
const REG_PORTA: u8 = 0x05;
const REG_PORTB: u8 = 0x06;
const REG_PORTC: u8 = 0x07;

const fn nop() -> u16 {
    0x000
}
const fn option() -> u16 {
    0x002
}
const fn sleep() -> u16 {
    0x003
}
const fn clrwdt() -> u16 {
    0x004
}
const fn tris(reg: u8) -> u16 {
    (reg & 0x07) as u16
}
const fn movwf(f: u8) -> u16 {
    0x020 | (f & 0x1F) as u16
}
const fn clrw() -> u16 {
    0x040
}
const fn clrf(f: u8) -> u16 {
    0x060 | (f & 0x1F) as u16
}
const fn subwf(f: u8, d: u8) -> u16 {
    0x080 | (((d & 1) as u16) << 5) | (f & 0x1F) as u16
}
const fn decf(f: u8, d: u8) -> u16 {
    0x0C0 | (((d & 1) as u16) << 5) | (f & 0x1F) as u16
}
const fn iorwf(f: u8, d: u8) -> u16 {
    0x100 | (((d & 1) as u16) << 5) | (f & 0x1F) as u16
}
const fn andwf(f: u8, d: u8) -> u16 {
    0x140 | (((d & 1) as u16) << 5) | (f & 0x1F) as u16
}
const fn xorwf(f: u8, d: u8) -> u16 {
    0x180 | (((d & 1) as u16) << 5) | (f & 0x1F) as u16
}
const fn addwf(f: u8, d: u8) -> u16 {
    0x1C0 | (((d & 1) as u16) << 5) | (f & 0x1F) as u16
}
const fn movf(f: u8, d: u8) -> u16 {
    0x200 | (((d & 1) as u16) << 5) | (f & 0x1F) as u16
}
const fn comf(f: u8, d: u8) -> u16 {
    0x240 | (((d & 1) as u16) << 5) | (f & 0x1F) as u16
}
const fn incf(f: u8, d: u8) -> u16 {
    0x280 | (((d & 1) as u16) << 5) | (f & 0x1F) as u16
}
const fn decfsz(f: u8, d: u8) -> u16 {
    0x2C0 | (((d & 1) as u16) << 5) | (f & 0x1F) as u16
}
const fn rrf(f: u8, d: u8) -> u16 {
    0x300 | (((d & 1) as u16) << 5) | (f & 0x1F) as u16
}
const fn rlf(f: u8, d: u8) -> u16 {
    0x340 | (((d & 1) as u16) << 5) | (f & 0x1F) as u16
}
const fn swapf(f: u8, d: u8) -> u16 {
    0x380 | (((d & 1) as u16) << 5) | (f & 0x1F) as u16
}
const fn incfsz(f: u8, d: u8) -> u16 {
    0x3C0 | (((d & 1) as u16) << 5) | (f & 0x1F) as u16
}
const fn bcf(f: u8, bit: u8) -> u16 {
    0x400 | (((bit & 7) as u16) << 5) | (f & 0x1F) as u16
}
const fn bsf(f: u8, bit: u8) -> u16 {
    0x500 | (((bit & 7) as u16) << 5) | (f & 0x1F) as u16
}
const fn btfsc(f: u8, bit: u8) -> u16 {
    0x600 | (((bit & 7) as u16) << 5) | (f & 0x1F) as u16
}
const fn btfss(f: u8, bit: u8) -> u16 {
    0x700 | (((bit & 7) as u16) << 5) | (f & 0x1F) as u16
}
const fn retlw(k: u8) -> u16 {
    0x800 | k as u16
}
const fn call(k: u8) -> u16 {
    0x900 | k as u16
}
const fn goto(k: u16) -> u16 {
    0xA00 | (k & 0x1FF)
}
const fn movlw(k: u8) -> u16 {
    0xC00 | k as u16
}
const fn iorlw(k: u8) -> u16 {
    0xD00 | k as u16
}
const fn andlw(k: u8) -> u16 {
    0xE00 | k as u16
}
const fn xorlw(k: u8) -> u16 {
    0xF00 | k as u16
}

#[derive(Default)]
struct Bytes(Vec<u8>);

impl Put for Bytes {
    fn put(&mut self, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}

#[derive(Default)]
struct MockBus {
    inputs: [u8; 3],
    latches: [u8; 3],
    tris: [u8; 3],
    write_count: [u32; 3],
}

impl MockBus {
    fn driven_pins(&self, port: Port) -> u8 {
        let idx = port.index();
        let mask = port.pin_mask();
        ((self.inputs[idx] & self.tris[idx]) | (self.latches[idx] & !self.tris[idx])) & mask
    }
}

impl Pic16c5xBus for MockBus {
    fn read_port(&mut self, port: Port) -> u8 {
        self.inputs[port.index()]
    }

    fn write_port(&mut self, port: Port, value: u8, tris: u8) {
        let idx = port.index();
        self.latches[idx] = value;
        self.tris[idx] = tris;
        self.write_count[idx] += 1;
    }
}

/// Build a `PIC16C57` with `program` loaded at `0x000` and `GOTO 0x000` at reset vector `0x7FF`.
fn pic57_with_program(program: &[u16]) -> Pic16c5x {
    let mut pic = Pic16c5x::for_variant(Variant::Pic16c57);
    pic.load_rom_words(program).unwrap();
    pic.write_rom_word(Variant::Pic16c57.reset_vector(), goto(0x000));
    pic
}

fn boot_and_step(pic: &mut Pic16c5x, bus: &mut impl Pic16c5xBus, instructions: usize) -> u32 {
    // First step executes the reset vector GOTO 0x000 (2 cycles).
    assert_eq!(pic.step(bus), 2);
    let mut total = 0;
    for _ in 0..instructions {
        total += pic.step(bus);
    }
    total
}

#[test]
fn reset_vectors_and_variant_geometry() {
    let cases = [
        (Variant::Pic16c54, 512, 0x1FF, false, false, 0xE0),
        (Variant::Pic16c55, 512, 0x1FF, true, false, 0xE0),
        (Variant::Pic16c56, 1024, 0x3FF, false, false, 0xE0),
        (Variant::Pic16c57, 2048, 0x7FF, true, true, 0x80),
    ];
    for (variant, words, reset_vec, has_c, has_banks, fsr_ones) in cases {
        let pic = Pic16c5x::for_variant(variant);
        assert_eq!(pic.variant(), variant);
        assert_eq!(pic.rom().len(), words);
        assert_eq!(pic.state().pc, reset_vec);
        assert_eq!(variant.has_port_c(), has_c);
        assert_eq!(variant.has_banks(), has_banks);
        assert_eq!(pic.state().fsr, fsr_ones);
        assert_eq!(pic.state().option, 0x3F);
        assert_eq!(pic.state().status, STATUS_TO | STATUS_PD);
        assert_eq!(pic.state().tris, [0x0F, 0xFF, 0xFF]);
    }
}

#[test]
fn literal_and_basic_byte_instructions() {
    let program = [
        nop(),
        movlw(0x5A),
        movwf(0x08),
        iorlw(0xA5),
        andlw(0x0F),
        xorlw(0x0F), // W = 0x00, Z = 1
        clrw(),      // W = 0x00, Z = 1
        movlw(0x33),
        clrf(0x08),          // ram[0] = 0x00, Z = 1
        movf(0x08, DEST_W),  // W = 0x00, Z = 1
        comf(0x08, DEST_F),  // ram[0] = 0xFF, Z = 0
        incf(0x08, DEST_W),  // W = 0x00, Z = 1 (ram[0] stays 0xFF)
        decf(0x08, DEST_F),  // ram[0] = 0xFE, Z = 0
        movlw(0x0F),         // W = 0x0F
        andwf(0x08, DEST_W), // W = 0x0E, Z = 0
        iorwf(0x08, DEST_W), // W = 0xFE, Z = 0
        xorwf(0x08, DEST_W), // W = 0x00, Z = 1
        movlw(0x3C),         // W = 0x3C
        movwf(0x09),         // ram[1] = 0x3C
        swapf(0x09, DEST_W), // W = 0xC3 (Z unchanged = 1!)
    ];
    let mut pic = pic57_with_program(&program);
    let mut bus = NullBus;
    let cycles = boot_and_step(&mut pic, &mut bus, program.len());
    assert_eq!(cycles, u32::try_from(program.len()).unwrap());
    assert_eq!(pic.state().w, 0xC3);
    assert_eq!(pic.state().ram[0], 0xFE);
    assert_eq!(pic.state().ram[1], 0x3C);
    assert_ne!(pic.state().status & STATUS_Z, 0);
}

#[test]
fn addwf_and_subwf_exact_carry_and_digit_carry_polarities() {
    let program = [
        // ADDWF: 0x0F + 0x01 = 0x10 -> C=0, DC=1, Z=0
        movlw(0x0F),
        movwf(0x08),
        movlw(0x01),
        addwf(0x08, DEST_W),
        // ADDWF: 0xF0 + 0x10 = 0x00 -> C=1, DC=0, Z=1
        movlw(0xF0),
        movwf(0x08),
        movlw(0x10),
        addwf(0x08, DEST_W),
        // SUBWF equal: 0x42 - 0x42 = 0x00 -> C=1 (!borrow), DC=1 (!digit borrow), Z=1
        movlw(0x42),
        movwf(0x08),
        subwf(0x08, DEST_W),
        // SUBWF digit borrow only: 0x10 - 0x01 = 0x0F -> C=1, DC=0, Z=0
        movlw(0x10),
        movwf(0x08),
        movlw(0x01),
        subwf(0x08, DEST_W),
        // SUBWF full borrow + digit borrow: 0x02 - 0x05 = 0xFD -> C=0, DC=0, Z=0
        movlw(0x02),
        movwf(0x08),
        movlw(0x05),
        subwf(0x08, DEST_W),
        // SUBWF full borrow, no digit borrow: 0x05 - 0x12 = 0xF3 -> C=0, DC=1, Z=0
        movlw(0x05),
        movwf(0x08),
        movlw(0x12),
        subwf(0x08, DEST_W),
    ];
    let mut pic = pic57_with_program(&program);
    let mut bus = NullBus;
    assert_eq!(pic.step(&mut bus), 2); // reset GOTO

    // 1. 0x0F + 0x01
    for _ in 0..4 {
        assert_eq!(pic.step(&mut bus), 1);
    }
    assert_eq!(pic.state().w, 0x10);
    assert_eq!(
        pic.state().status & (STATUS_C | STATUS_DC | STATUS_Z),
        STATUS_DC
    );

    // 2. 0xF0 + 0x10
    for _ in 0..4 {
        assert_eq!(pic.step(&mut bus), 1);
    }
    assert_eq!(pic.state().w, 0x00);
    assert_eq!(
        pic.state().status & (STATUS_C | STATUS_DC | STATUS_Z),
        STATUS_C | STATUS_Z
    );

    // 3. 0x42 - 0x42
    for _ in 0..3 {
        assert_eq!(pic.step(&mut bus), 1);
    }
    assert_eq!(pic.state().w, 0x00);
    assert_eq!(
        pic.state().status & (STATUS_C | STATUS_DC | STATUS_Z),
        STATUS_C | STATUS_DC | STATUS_Z
    );

    // 4. 0x10 - 0x01
    for _ in 0..4 {
        assert_eq!(pic.step(&mut bus), 1);
    }
    assert_eq!(pic.state().w, 0x0F);
    assert_eq!(
        pic.state().status & (STATUS_C | STATUS_DC | STATUS_Z),
        STATUS_C
    );

    // 5. 0x02 - 0x05
    for _ in 0..4 {
        assert_eq!(pic.step(&mut bus), 1);
    }
    assert_eq!(pic.state().w, 0xFD);
    assert_eq!(pic.state().status & (STATUS_C | STATUS_DC | STATUS_Z), 0);

    // 6. 0x05 - 0x12
    for _ in 0..4 {
        assert_eq!(pic.step(&mut bus), 1);
    }
    assert_eq!(pic.state().w, 0xF3);
    assert_eq!(
        pic.state().status & (STATUS_C | STATUS_DC | STATUS_Z),
        STATUS_DC
    );
}

#[test]
fn rotate_and_skip_instructions_timing_and_flags() {
    let program = [
        // RLF / RRF through Carry, preserving Z
        movlw(0x81),
        movwf(0x08),
        clrw(),             // Z = 1
        bcf(REG_STATUS, 0), // C = 0
        rlf(0x08, DEST_F),  // 0x81 << 1 | 0 = 0x02, C = 1, Z still 1
        rrf(0x08, DEST_W),  // 0x02 >> 1 | 0x80 = 0x81, C = 0, Z still 1
        // DECFSZ non-zero (1 cycle) then zero (2 cycles + skip)
        movlw(0x02),
        movwf(0x09),
        decfsz(0x09, DEST_F), // 0x01 -> no skip (1 cycle)
        nop(),
        decfsz(0x09, DEST_F), // 0x00 -> skip (2 cycles)
        movlw(0xEE),          // skipped!
        // INCFSZ non-zero (1 cycle) then zero (2 cycles + skip)
        movlw(0xFE),
        movwf(0x0A),
        incfsz(0x0A, DEST_F), // 0xFF -> no skip (1 cycle)
        nop(),
        incfsz(0x0A, DEST_F), // 0x00 -> skip (2 cycles)
        movlw(0xDD),          // skipped!
        // BTFSC / BTFSS
        movlw(0x04),
        movwf(0x0B),
        btfsc(0x0B, 2), // bit 2 is 1 -> no skip (1 cycle)
        nop(),
        btfsc(0x0B, 1), // bit 1 is 0 -> skip (2 cycles)
        movlw(0xCC),    // skipped!
        btfss(0x0B, 1), // bit 1 is 0 -> no skip (1 cycle)
        nop(),
        btfss(0x0B, 2), // bit 2 is 1 -> skip (2 cycles)
        movlw(0xBB),    // skipped!
        movlw(0x77),
    ];
    let mut pic = pic57_with_program(&program);
    let mut bus = NullBus;
    assert_eq!(pic.step(&mut bus), 2); // reset GOTO

    for _ in 0..6 {
        assert_eq!(pic.step(&mut bus), 1);
    }
    assert_eq!(pic.state().ram[0], 0x02);
    assert_eq!(pic.state().w, 0x81);
    assert_eq!(pic.state().status & (STATUS_C | STATUS_Z), STATUS_Z);

    // DECFSZ pair
    assert_eq!(pic.step(&mut bus), 1); // movlw 2
    assert_eq!(pic.step(&mut bus), 1); // movwf 0x09
    assert_eq!(pic.step(&mut bus), 1); // decfsz -> 1 (no skip)
    assert_eq!(pic.step(&mut bus), 1); // nop
    assert_eq!(pic.step(&mut bus), 2); // decfsz -> 0 (skip movlw 0xEE)

    // INCFSZ pair
    assert_eq!(pic.step(&mut bus), 1); // movlw 0xFE
    assert_eq!(pic.step(&mut bus), 1); // movwf 0x0A
    assert_eq!(pic.step(&mut bus), 1); // incfsz -> 0xFF (no skip)
    assert_eq!(pic.step(&mut bus), 1); // nop
    assert_eq!(pic.step(&mut bus), 2); // incfsz -> 0x00 (skip movlw 0xDD)

    // BTFSC / BTFSS
    assert_eq!(pic.step(&mut bus), 1); // movlw 0x04
    assert_eq!(pic.step(&mut bus), 1); // movwf 0x0B
    assert_eq!(pic.step(&mut bus), 1); // btfsc bit 2 (no skip)
    assert_eq!(pic.step(&mut bus), 1); // nop
    assert_eq!(pic.step(&mut bus), 2); // btfsc bit 1 (skip)
    assert_eq!(pic.step(&mut bus), 1); // btfss bit 1 (no skip)
    assert_eq!(pic.step(&mut bus), 1); // nop
    assert_eq!(pic.step(&mut bus), 2); // btfss bit 2 (skip)
    assert_eq!(pic.step(&mut bus), 1); // movlw 0x77
    assert_eq!(pic.state().w, 0x77);
}

#[test]
fn banked_ram_shared_global_ram_and_indf_no_recursion() {
    let program = [
        // Bank 0 (FSR = 0x10): write 0x08 (shared) = 0xAA, 0x10 (bank 0) = 0x10
        movlw(0x10),
        movwf(REG_FSR),
        movlw(0xAA),
        movwf(0x08),
        movlw(0x10),
        movwf(0x10),
        // Bank 1 (FSR = 0x30): write 0x10 (bank 1) = 0x31 via direct, read shared 0x08
        movlw(0x30),
        movwf(REG_FSR),
        movlw(0x31),
        movwf(0x10),
        // Bank 2 (FSR = 0x55): write via INDF to 0x55 (bank 2, offset 0x15) = 0x52
        movlw(0x55),
        movwf(REG_FSR),
        movlw(0x52),
        movwf(REG_INDF),
        // Bank 3 (FSR = 0x7F): write via INDF to 0x7F (bank 3, offset 0x1F) = 0x73
        movlw(0x7F),
        movwf(REG_FSR),
        movlw(0x73),
        movwf(REG_INDF),
        // Indirect INDF recursion guard: FSR = 0x20 ((FSR & 0x1F) == 0)
        movlw(0x20),
        movwf(REG_FSR),
        movlw(0x99),
        movwf(REG_INDF),        // ignored!
        movf(REG_INDF, DEST_W), // reads 0x00, sets Z = 1!
        // Read shared global 0x08 from bank 3 (FSR = 0x60) -> still 0xAA
        movlw(0x60),
        movwf(REG_FSR),
        movf(0x08, DEST_W),
    ];
    let mut pic = pic57_with_program(&program);
    let mut bus = NullBus;
    boot_and_step(&mut pic, &mut bus, program.len() - 3);
    assert_eq!(pic.state().w, 0x00);
    assert_ne!(pic.state().status & STATUS_Z, 0);
    assert_eq!(pic.state().fsr, 0xA0); // bit 7 forced to 1 on PIC16C57

    // Finish reading shared global 0x08 from bank 3
    for _ in 0..3 {
        assert_eq!(pic.step(&mut bus), 1);
    }
    assert_eq!(pic.state().w, 0xAA);
    // Verify bank isolation in State::ram
    assert_eq!(pic.state().ram[0], 0xAA); // shared 0x08
    assert_eq!(pic.state().ram[8], 0x10); // bank 0, 0x10
    assert_eq!(pic.state().ram[8 + 16], 0x31); // bank 1, 0x10
    assert_eq!(pic.state().ram[8 + 32 + 5], 0x52); // bank 2, 0x15
    assert_eq!(pic.state().ram[8 + 48 + 15], 0x73); // bank 3, 0x1F
}

#[test]
fn pic16c54_reg07_is_general_purpose_ram() {
    let mut pic = Pic16c5x::for_variant(Variant::Pic16c54);
    let mut bus = MockBus::default();
    let program = [
        movlw(0x5A),
        movwf(REG_PORTC), // file 0x07 is GP RAM on PIC16C54
        tris(7),          // ignored on PIC16C54
        movlw(0x00),
        movf(REG_PORTC, DEST_W),
    ];
    pic.load_rom_words(&program).unwrap();
    pic.write_rom_word(Variant::Pic16c54.reset_vector(), goto(0x000));
    boot_and_step(&mut pic, &mut bus, program.len());
    assert_eq!(pic.state().gp07, 0x5A);
    assert_eq!(pic.state().w, 0x5A);
    assert_eq!(bus.write_count[Port::C.index()], 0);
}

#[test]
fn pcl_jump_table_clears_bit8_and_takes_two_cycles() {
    let mut pic = Pic16c5x::for_variant(Variant::Pic16c57);
    let mut bus = NullBus;
    pic.write_rom_word(0x7FF, goto(0x010));
    // Jump table at 0x010
    pic.write_rom_word(0x010, movlw(0x02));
    pic.write_rom_word(0x011, call(0x020));
    pic.write_rom_word(0x012, movwf(0x08)); // store returned value 0xCC
    // Now jump to upper half of page 0 (0x150) using GOTO (preserves bit 8)
    pic.write_rom_word(0x013, goto(0x150));
    // Subroutine at 0x020
    pic.write_rom_word(0x020, addwf(REG_PCL, DEST_F));
    pic.write_rom_word(0x021, retlw(0xAA));
    pic.write_rom_word(0x022, retlw(0xBB));
    pic.write_rom_word(0x023, retlw(0xCC));
    // At 0x150: writing PCL clears PC[8] -> lands at 0x040, NOT 0x140!
    pic.write_rom_word(0x150, movlw(0x40));
    pic.write_rom_word(0x151, movwf(REG_PCL));
    pic.write_rom_word(0x040, movlw(0x99));

    assert_eq!(pic.step(&mut bus), 2); // 0x7FF: GOTO 0x010
    assert_eq!(pic.step(&mut bus), 1); // 0x010: MOVLW 2
    assert_eq!(pic.step(&mut bus), 2); // 0x011: CALL 0x020
    assert_eq!(pic.step(&mut bus), 2); // 0x020: ADDWF PCL, F (2 cycles!)
    assert_eq!(pic.state().pc, 0x023);
    assert_eq!(pic.step(&mut bus), 2); // 0x023: RETLW 0xCC
    assert_eq!(pic.state().w, 0xCC);
    assert_eq!(pic.step(&mut bus), 1); // 0x012: MOVWF 0x08
    assert_eq!(pic.step(&mut bus), 2); // 0x013: GOTO 0x150
    assert_eq!(pic.state().pc, 0x150);
    assert_eq!(pic.step(&mut bus), 1); // 0x150: MOVLW 0x40
    assert_eq!(pic.step(&mut bus), 2); // 0x151: MOVWF PCL (2 cycles, clears bit 8!)
    assert_eq!(pic.state().pc, 0x040);
    assert_eq!(pic.step(&mut bus), 1); // 0x040: MOVLW 0x99
    assert_eq!(pic.state().w, 0x99);
    assert_eq!(pic.state().ram[0], 0xCC);
}

#[test]
fn cross_page_goto_call_and_two_level_stack_overflow() {
    let mut pic = Pic16c5x::for_variant(Variant::Pic16c57);
    let mut bus = NullBus;
    pic.write_rom_word(0x7FF, goto(0x000));
    // Set PA1=1, PA0=1 (page 3: 0x600..=0x7FF) and GOTO 0x120 -> PC = 0x720
    pic.write_rom_word(0x000, bsf(REG_STATUS, 5));
    pic.write_rom_word(0x001, bsf(REG_STATUS, 6));
    pic.write_rom_word(0x002, goto(0x120));
    // From 0x720, CALL 0x010 -> clears bit 8 -> 0x610, pushes 0x721
    pic.write_rom_word(0x720, call(0x010));
    // Nested 3 deep: 0x610 calls 0x620 (pushes 0x611), 0x620 calls 0x630 (pushes 0x621, drops 0x721!)
    pic.write_rom_word(0x610, call(0x020));
    pic.write_rom_word(0x620, call(0x030));
    pic.write_rom_word(0x630, retlw(0x11)); // pops 0x621
    pic.write_rom_word(0x621, retlw(0x22)); // pops 0x611
    pic.write_rom_word(0x611, retlw(0x33)); // pops Level 2 repeat = 0x611!

    assert_eq!(pic.step(&mut bus), 2); // GOTO 0x000
    assert_eq!(pic.step(&mut bus), 1); // BSF PA0
    assert_eq!(pic.step(&mut bus), 1); // BSF PA1
    assert_eq!(
        pic.state().status & (STATUS_PA0 | STATUS_PA1),
        STATUS_PA0 | STATUS_PA1
    );
    assert_eq!(pic.step(&mut bus), 2); // GOTO 0x720
    assert_eq!(pic.state().pc, 0x720);
    assert_eq!(pic.step(&mut bus), 2); // CALL 0x610
    assert_eq!(pic.state().pc, 0x610);
    assert_eq!(pic.state().stack, [0x721, 0x000]);
    assert_eq!(pic.step(&mut bus), 2); // CALL 0x620
    assert_eq!(pic.state().pc, 0x620);
    assert_eq!(pic.state().stack, [0x611, 0x721]);
    assert_eq!(pic.step(&mut bus), 2); // CALL 0x630 (overflows 0x721)
    assert_eq!(pic.state().pc, 0x630);
    assert_eq!(pic.state().stack, [0x621, 0x611]);
    assert_eq!(pic.step(&mut bus), 2); // RETLW 0x11 -> 0x621
    assert_eq!(pic.state().w, 0x11);
    assert_eq!(pic.state().pc, 0x621);
    assert_eq!(pic.step(&mut bus), 2); // RETLW 0x22 -> 0x611
    assert_eq!(pic.state().w, 0x22);
    assert_eq!(pic.state().pc, 0x611);
    assert_eq!(pic.step(&mut bus), 2); // RETLW 0x33 -> repeats 0x611
    assert_eq!(pic.state().w, 0x33);
    assert_eq!(pic.state().pc, 0x611);
}

#[test]
fn status_to_and_pd_bits_are_read_only_to_software() {
    let program = [
        clrf(REG_STATUS),   // preserves /TO=1, /PD=1; sets Z=1
        bcf(REG_STATUS, 3), // attempt clear /PD -> ignored
        bcf(REG_STATUS, 4), // attempt clear /TO -> ignored
        movlw(0x00),
        movwf(REG_STATUS), // clears Z/DC/C/PA, preserves /TO=1, /PD=1
    ];
    let mut pic = pic57_with_program(&program);
    let mut bus = NullBus;
    boot_and_step(&mut pic, &mut bus, 1);
    assert_eq!(pic.state().status, STATUS_TO | STATUS_PD | STATUS_Z);
    for _ in 0..4 {
        assert_eq!(pic.step(&mut bus), 1);
    }
    assert_eq!(pic.state().status, STATUS_TO | STATUS_PD);
}

#[test]
fn tmr0_prescaler_write_inhibit_and_t0cki_edges() {
    let program = [
        // Select internal clock (T0CS=0), prescaler to WDT (PSA=1 -> 1:1 TMR0)
        movlw(OPTION_PSA),
        option(),
        movlw(0x10),
        movwf(REG_TMR0), // writes 0x10, inhibits next 2 instruction cycles
        nop(),           // inhibit cycle 1 -> still 0x10
        nop(),           // inhibit cycle 2 -> still 0x10
        nop(),           // increments -> 0x11
        // Switch prescaler to TMR0 at 1:4 (T0CS=0, PSA=0, PS=001)
        movlw(0x01),
        option(),
        clrf(REG_TMR0), // clears TMR0 and prescaler, inhibits 2 cycles
        nop(),          // inhibit 1
        nop(),          // inhibit 2
        nop(),          // prescaler 1
        nop(),          // prescaler 2
        nop(),          // prescaler 3
        nop(),          // prescaler 4 -> TMR0 = 1
        // Switch to external T0CKI rising edge (T0CS=1, T0SE=0, PSA=1 -> 1:1)
        movlw(OPTION_T0CS | OPTION_PSA),
        option(),
        nop(),
        // Switch to external T0CKI falling edge (T0CS=1, T0SE=1, PSA=1)
        movlw(OPTION_T0CS | OPTION_T0SE | OPTION_PSA),
        option(),
        nop(),
    ];
    let mut pic = pic57_with_program(&program);
    let mut bus = NullBus;
    assert_eq!(pic.step(&mut bus), 2); // reset GOTO

    for _ in 0..4 {
        pic.step(&mut bus);
    }
    assert_eq!(pic.state().tmr0, 0x10);
    assert_eq!(pic.state().tmr0_inhibit, 2);

    pic.step(&mut bus); // inhibit 1
    assert_eq!(pic.state().tmr0, 0x10);
    pic.step(&mut bus); // inhibit 2
    assert_eq!(pic.state().tmr0, 0x10);
    pic.step(&mut bus); // increments
    assert_eq!(pic.state().tmr0, 0x11);

    // 1:4 prescaled TMR0
    for _ in 0..5 {
        pic.step(&mut bus); // movlw, option, clrf tmr0, 2 inhibit nops
    }
    assert_eq!(pic.state().tmr0, 0x00);
    for _ in 0..3 {
        pic.step(&mut bus);
        assert_eq!(pic.state().tmr0, 0x00);
    }
    pic.step(&mut bus); // 4th tick
    assert_eq!(pic.state().tmr0, 0x01);

    // External T0CKI rising edge
    pic.step(&mut bus); // movlw
    pic.step(&mut bus); // option
    pic.set_t0cki(false);
    pic.set_t0cki(true);
    assert_eq!(pic.state().tmr0, 0x02);
    pic.set_t0cki(false); // falling edge ignored when T0SE = 0
    assert_eq!(pic.state().tmr0, 0x02);
    pic.step(&mut bus); // nop (internal cycles do not advance external TMR0)
    assert_eq!(pic.state().tmr0, 0x02);

    // External T0CKI falling edge
    pic.step(&mut bus); // movlw
    pic.step(&mut bus); // option
    pic.set_t0cki(true); // rising ignored when T0SE = 1
    assert_eq!(pic.state().tmr0, 0x02);
    pic.set_t0cki(false); // falling increments!
    assert_eq!(pic.state().tmr0, 0x03);
}

#[test]
fn wdt_sleep_clrwdt_and_mclr_reset() {
    let config = Config::new(Variant::Pic16c57)
        .with_wdt(true)
        .with_wdt_period(4);
    let mut pic = Pic16c5x::new(config);
    let mut bus = MockBus::default();
    let program = [
        // Assign prescaler 1:1 to WDT (PSA=1, PS=0)
        movlw(OPTION_T0CS | OPTION_PSA),
        option(),
        nop(),
        clrwdt(), // resets wdt_counter to 0 before timeout
        sleep(),  // enters sleep (/TO=1, /PD=0)
    ];
    pic.load_rom_words(&program).unwrap();
    pic.write_rom_word(0x7FF, goto(0x000));

    assert_eq!(pic.step(&mut bus), 2); // GOTO 0x000 (wdt = 2)
    assert_eq!(pic.step(&mut bus), 1); // MOVLW (wdt = 3)
    assert_eq!(pic.step(&mut bus), 1); // OPTION (wdt reaches 4 -> WDT reset!)
    assert_eq!(pic.state().pc, 0x7FF);
    assert_eq!(pic.state().status & (STATUS_TO | STATUS_PD), STATUS_PD); // /TO=0, /PD=1

    // Run with longer WDT period to test CLRWDT + SLEEP + WDT wake-up
    let mut pic2 = Pic16c5x::new(
        Config::new(Variant::Pic16c57)
            .with_wdt(true)
            .with_wdt_period(6),
    );
    pic2.load_rom_words(&program).unwrap();
    pic2.write_rom_word(0x7FF, goto(0x000));
    assert_eq!(pic2.step(&mut bus), 2); // GOTO (wdt = 2)
    assert_eq!(pic2.step(&mut bus), 1); // MOVLW (wdt = 3)
    assert_eq!(pic2.step(&mut bus), 1); // OPTION (wdt = 4)
    assert_eq!(pic2.step(&mut bus), 1); // NOP (wdt = 5)
    assert_eq!(pic2.step(&mut bus), 1); // CLRWDT (wdt = 0, /TO=1, /PD=1)
    assert_eq!(pic2.state().wdt_counter, 0);
    assert_eq!(
        pic2.state().status & (STATUS_TO | STATUS_PD),
        STATUS_TO | STATUS_PD
    );
    assert_eq!(pic2.step(&mut bus), 1); // SLEEP (sleeping = true, /TO=1, /PD=0)
    assert!(pic2.state().sleeping);
    assert_eq!(pic2.state().status & (STATUS_TO | STATUS_PD), STATUS_TO);

    // 5 sleep cycles stay asleep; 6th triggers WDT wake-up reset (/TO=0, /PD=0)
    for _ in 0..5 {
        assert_eq!(pic2.step(&mut bus), 1);
        assert!(pic2.state().sleeping);
    }
    assert_eq!(pic2.step(&mut bus), 1);
    assert!(!pic2.state().sleeping);
    assert_eq!(pic2.state().pc, 0x7FF);
    assert_eq!(pic2.state().status & (STATUS_TO | STATUS_PD), 0);

    // /MCLR wake-up from SLEEP sets /TO=1, /PD=0 and holds while low
    let mut pic3 = Pic16c5x::for_variant(Variant::Pic16c57);
    pic3.load_rom_words(&[sleep(), nop()]).unwrap();
    pic3.write_rom_word(0x7FF, goto(0x000));
    assert_eq!(pic3.step(&mut bus), 2);
    assert_eq!(pic3.step(&mut bus), 1); // SLEEP
    assert!(pic3.state().sleeping);
    pic3.set_mclr(false, &mut bus);
    assert!(pic3.state().mclr_held);
    assert!(!pic3.state().sleeping);
    assert_eq!(pic3.state().pc, 0x7FF);
    assert_eq!(pic3.state().status & (STATUS_TO | STATUS_PD), STATUS_TO);
    assert_eq!(pic3.step(&mut bus), 1); // halted while /MCLR low
    assert_eq!(pic3.state().pc, 0x7FF);
    pic3.set_mclr(true, &mut bus);
    assert_eq!(pic3.step(&mut bus), 2); // resumes at 0x7FF -> GOTO 0x000
    assert_eq!(pic3.state().pc, 0x000);
}

#[test]
fn ports_tris_masking_and_read_modify_write() {
    let program = [
        // PORTA: bits 1:0 output, bits 3:2 input (TRISA = 0x0C)
        movlw(0x0C),
        tris(5),
        movlw(0xFF), // masked to 0x0F on PORTA
        movwf(REG_PORTA),
        movf(REG_PORTA, DEST_W),
        // PORTB: bits 3:0 input, bits 7:4 output (TRISB = 0x0F)
        movlw(0x0F),
        tris(6),
        movlw(0xA0),
        movwf(REG_PORTB),
        // RMW on PORTB: reads live pins (ext low nibble 0x05 | latch high nibble 0xA0 = 0xA5),
        // sets bit 4 -> writes latch 0xB5!
        bsf(REG_PORTB, 4),
    ];
    let mut pic = pic57_with_program(&program);
    let mut bus = MockBus::default();
    bus.inputs[Port::A.index()] = 0xF4; // bit 2 high, bit 3 low (upper nibble ignored)
    bus.inputs[Port::B.index()] = 0x05;

    boot_and_step(&mut pic, &mut bus, 5);
    // PORTA reads (ext 0x04 & tris 0x0C) | (latch 0x0F & !0x0C) = 0x04 | 0x03 = 0x07
    assert_eq!(pic.state().w, 0x07);
    assert_eq!(pic.state().port_latch[0], 0x0F);

    for _ in 0..5 {
        pic.step(&mut bus);
    }
    assert_eq!(pic.state().port_latch[1], 0xB5);
    assert_eq!(bus.latches[Port::B.index()], 0xB5);
    assert_eq!(bus.tris[Port::B.index()], 0x0F);
    assert_eq!(bus.driven_pins(Port::B), 0xB5);
}

#[test]
fn rom_loader_handles_raw_and_midway_u64_4105_byte_format() {
    let mut pic = Pic16c5x::for_variant(Variant::Pic16c57);
    // 4,096 bytes raw LE (upper 4 bits masked off)
    let mut raw = Vec::with_capacity(4096);
    for idx in 0u16..2048 {
        let word = 0xF000 | (idx & 0x0FFF);
        raw.extend_from_slice(&word.to_le_bytes());
    }
    assert_eq!(pic.load_rom_le_bytes(&raw), Ok(None));
    assert_eq!(pic.rom()[0], 0x000);
    assert_eq!(pic.rom()[0x7FF], 0x7FF);

    // 4,105 bytes Midway .u64 format (4,096 B words + 9 B trailer)
    let trailer_in: [u8; MIDWAY_U64_TRAILER_BYTES] = [1, 2, 3, 4, 5, 6, 7, 8, 9];
    raw.extend_from_slice(&trailer_in);
    assert_eq!(raw.len(), 4105);
    assert_eq!(pic.load_rom_le_bytes(&raw), Ok(Some(trailer_in)));
    assert_eq!(pic.rom()[0x123], 0x123);

    // Invalid lengths rejected cleanly
    assert_eq!(
        pic.load_rom_le_bytes(&[0u8; 4095]),
        Err(RomLoadError::InvalidByteLength {
            expected_raw: 4096,
            expected_with_trailer: 4105,
            actual: 4095,
        })
    );
    assert_eq!(
        pic.load_rom_words(&[0u16; 2049]),
        Err(RomLoadError::TooManyWords {
            capacity: 2048,
            actual: 2049,
        })
    );
}

fn wolf_handshake_program() -> [u16; 35] {
    [
        movlw(0x0F),             // 0x000: TRISA = inputs (RA3:RA0 host command)
        tris(5),                 // 0x001
        movlw(0x00),             // 0x002: TRISB = outputs (RB7:RB0 response byte)
        tris(6),                 // 0x003
        movlw(0xBF),             // 0x004: TRISC = RC6 output (ready), RC7 input (strobe)
        tris(7),                 // 0x005
        clrf(REG_PORTB),         // 0x006
        bcf(REG_PORTC, 6),       // 0x007: RC6 = 0
        clrf(0x08),              // 0x008: IDX = 0
        btfss(REG_PORTC, 7),     // 0x009: wait for RC7 == 1
        goto(0x009),             // 0x00A
        movf(REG_PORTA, DEST_W), // 0x00B: sample 4-bit host command
        movwf(0x09),             // 0x00C: CMD = W
        movf(0x09, DEST_F),      // 0x00D: test CMD == 0
        btfsc(REG_STATUS, 2),    // 0x00E: skip if Z == 0 (non-zero command)
        goto(0x013),             // 0x00F: CMD == 0 -> serial stream
        movf(0x09, DEST_W),      // 0x010: non-zero command -> echo CMD ^ 0xA5
        xorlw(0xA5),             // 0x011
        goto(0x018),             // 0x012
        movf(0x08, DEST_W),      // 0x013: W = IDX
        call(0x01E),             // 0x014: W = table[IDX]
        incf(0x08, DEST_F),      // 0x015: IDX += 1
        bcf(0x08, 2),            // 0x016: IDX &= 3
        nop(),                   // 0x017
        movwf(REG_PORTB),        // 0x018: drive response on PORTB
        bsf(REG_PORTC, 6),       // 0x019: assert RC6 ready
        btfsc(REG_PORTC, 7),     // 0x01A: wait for RC7 == 0
        goto(0x01A),             // 0x01B
        bcf(REG_PORTC, 6),       // 0x01C: clear RC6 ready
        goto(0x009),             // 0x01D: next transaction
        addwf(REG_PCL, DEST_F),  // 0x01E: computed jump table
        retlw(0x46),             // 0x01F: 'F'
        retlw(0x33),             // 0x020: '3'
        retlw(0x4D),             // 0x021: 'M'
        retlw(0x4B),             // 0x022: 'K'
    ]
}

fn wolf_exchange(pic: &mut Pic16c5x, bus: &mut MockBus, cmd: u8) -> u8 {
    // Assert command on PORTA and rising strobe on RC7.
    bus.inputs[Port::A.index()] = cmd & 0x0F;
    bus.inputs[Port::C.index()] = 0x80;
    for _ in 0..64 {
        pic.step(bus);
        if (bus.driven_pins(Port::C) & 0x40) != 0 {
            break;
        }
    }
    assert_ne!(
        bus.driven_pins(Port::C) & 0x40,
        0,
        "PIC did not assert RC6 ready"
    );
    let response = bus.driven_pins(Port::B);
    // Drop strobe RC7 and wait for PIC to clear RC6 ready.
    bus.inputs[Port::C.index()] = 0x00;
    for _ in 0..32 {
        pic.step(bus);
        if (bus.driven_pins(Port::C) & 0x40) == 0 {
            break;
        }
    }
    assert_eq!(
        bus.driven_pins(Port::C) & 0x40,
        0,
        "PIC did not clear RC6 ready"
    );
    response
}

fn round_trip_state(pic: &Pic16c5x, program: &[u16]) -> Pic16c5x {
    let config = *Stateful::config(pic);
    let mut saved = State::power_on(config.variant);
    pic.save_scalars(&mut saved);

    let mut wire = Bytes::default();
    saved.put_file(&mut wire);

    let mut restored = State::power_on(config.variant);
    let mut slice = wire.0.as_slice();
    restored.get_file(&mut slice).unwrap();
    assert!(slice.is_empty());
    Pic16c5x::validate(&restored, &config).unwrap();
    assert_eq!(restored, saved);

    let mut clone = Pic16c5x::new(config);
    clone.load_rom_words(program).unwrap();
    clone.write_rom_word(config.variant.reset_vector(), goto(0x000));
    clone.load_scalars(&restored);
    clone
}

#[test]
fn synthetic_wolf_unit_handshake_and_mid_stream_savestate() {
    let program = wolf_handshake_program();
    let mut pic = pic57_with_program(&program);
    let mut bus = MockBus::default();
    // Run init loop into idle wait at 0x009.
    for _ in 0..16 {
        pic.step(&mut bus);
    }
    assert_eq!(bus.driven_pins(Port::C) & 0x40, 0);

    // Exchange first two stream bytes ('F', '3').
    assert_eq!(wolf_exchange(&mut pic, &mut bus, 0x00), 0x46);
    assert_eq!(wolf_exchange(&mut pic, &mut bus, 0x00), 0x33);

    // Save and restore mid-stream into a fresh Pic16c5x instance.
    let mut restored = round_trip_state(&pic, &program);

    // Exchange remaining bytes ('M', 'K'), wrap back to 'F', and test echo command 0x05.
    assert_eq!(wolf_exchange(&mut restored, &mut bus, 0x00), 0x4D);
    assert_eq!(wolf_exchange(&mut restored, &mut bus, 0x00), 0x4B);
    assert_eq!(wolf_exchange(&mut restored, &mut bus, 0x00), 0x46);
    assert_eq!(wolf_exchange(&mut restored, &mut bus, 0x05), 0xA0);
}

#[test]
fn p16c_locked_layout_and_scalar_validation() {
    file::assert_locked_layout(Pic16c5x::CHUNK, Pic16c5x::VERSION, file::layout::<State>());

    let cfg57 = Config::new(Variant::Pic16c57);
    let cfg54 = Config::new(Variant::Pic16c54);

    // Valid power-on state for every variant
    for variant in [
        Variant::Pic16c54,
        Variant::Pic16c55,
        Variant::Pic16c56,
        Variant::Pic16c57,
    ] {
        let state = State::power_on(variant);
        assert_eq!(Pic16c5x::validate(&state, &Config::new(variant)), Ok(()));
    }

    // Variant mismatch -> Identity error
    let state57 = State::power_on(Variant::Pic16c57);
    assert_eq!(
        Pic16c5x::validate(&state57, &cfg54),
        Err(StateError::Identity)
    );

    // PC / stack out of variant range
    let mut bad_pc = State::power_on(Variant::Pic16c54);
    bad_pc.pc = 0x200;
    assert_eq!(
        Pic16c5x::validate(&bad_pc, &cfg54),
        Err(StateError::InvalidScalar)
    );

    let mut bad_stack = State::power_on(Variant::Pic16c54);
    bad_stack.stack[1] = 0x200;
    assert_eq!(
        Pic16c5x::validate(&bad_stack, &cfg54),
        Err(StateError::InvalidScalar)
    );

    // Unimplemented FSR upper bits cleared
    let mut bad_fsr = State::power_on(Variant::Pic16c57);
    bad_fsr.fsr = 0x10;
    assert_eq!(
        Pic16c5x::validate(&bad_fsr, &cfg57),
        Err(StateError::InvalidScalar)
    );

    // Non-zero WDT counter when WDT disabled
    let mut bad_wdt = State::power_on(Variant::Pic16c57);
    bad_wdt.wdt_counter = 1;
    assert_eq!(
        Pic16c5x::validate(&bad_wdt, &cfg57),
        Err(StateError::InvalidScalar)
    );

    // Non-zero gp07 on PIC16C57 (where 0x07 is PORTC)
    let mut bad_gp07 = State::power_on(Variant::Pic16c57);
    bad_gp07.gp07 = 1;
    assert_eq!(
        Pic16c5x::validate(&bad_gp07, &cfg57),
        Err(StateError::InvalidScalar)
    );

    // Non-zero upper bank RAM on single-bank PIC16C54
    let mut bad_ram = State::power_on(Variant::Pic16c54);
    bad_ram.ram[24] = 0xFF;
    assert_eq!(
        Pic16c5x::validate(&bad_ram, &cfg54),
        Err(StateError::InvalidScalar)
    );

    // Cannot be both mclr_held and sleeping
    let mut bad_sleep = State::power_on(Variant::Pic16c57);
    bad_sleep.mclr_held = true;
    bad_sleep.sleeping = true;
    assert_eq!(
        Pic16c5x::validate(&bad_sleep, &cfg57),
        Err(StateError::InvalidScalar)
    );
}
