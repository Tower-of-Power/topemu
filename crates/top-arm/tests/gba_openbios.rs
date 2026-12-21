// SPDX-License-Identifier: MPL-2.0
//! Per-SWI tests of the open GBA BIOS (`firmware/gba-openbios`), run on [`Cpu::step`] with a
//! flat test bus. Expected values come from the specification in that directory's README
//! (S-GBA-SYS), not from running the image.
//!
//! Build the image with `firmware/gba-openbios/build.sh OUTPUT.bin` and point
//! `TOP_GBA_OPENBIOS` at it. Without the variable every test reports that it was skipped.
//!
//! The bus has no wait states, timers, DMA or video. `HALTCNT` stops the CPU until an
//! enabled request is pending; a test scripts the requests that arrive during a halt. The
//! serial port completes a transfer when the test says so.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::too_many_lines,
    reason = "test-only register and fixed-point arithmetic"
)]

use std::collections::VecDeque;

use top_arm::{Bus, Cpu, Cycle, Dir, Kind, Lines, Mode, Size};

const ROM: u32 = 0x0800_0000;
const ARM_STUB: u32 = 0x0800_1000;
const THUMB_STUB: u32 = 0x0800_1100;
const MB_ENTRY: u32 = 0x0200_00C0;
/// `b .` in ARM state.
const SPIN: u32 = 0xEAFF_FFFE;
const THUMB_BIT: u32 = 1 << 5;
const LIMIT: usize = 8_000_000;

struct Board {
    bios: Vec<u8>,
    ewram: Vec<u8>,
    iwram: Vec<u8>,
    io: Vec<u8>,
    palette: Vec<u8>,
    vram: Vec<u8>,
    oam: Vec<u8>,
    rom: Vec<u8>,
    halted: bool,
    /// Every byte written to `HALTCNT`.
    halts: Vec<u8>,
    /// `IF` bits raised by successive halts.
    wake: VecDeque<u16>,
    /// Data writes outside I/O: address, size, value.
    writes: Vec<(u32, Size, u32)>,
    /// A serial start bit was written and the transfer is not complete.
    started: bool,
    /// `SIOMLT_SEND` was written since the last completion.
    sent: bool,
    starts: usize,
}

impl Board {
    fn new(bios: Vec<u8>) -> Self {
        let mut board = Self {
            bios,
            ewram: vec![0; 0x4_0000],
            iwram: vec![0; 0x8000],
            io: vec![0; 0x1000],
            palette: vec![0; 0x400],
            vram: vec![0; 0x1_8000],
            oam: vec![0; 0x400],
            rom: vec![0; 0x2000],
            halted: false,
            halts: Vec::new(),
            wake: VecDeque::new(),
            writes: Vec::new(),
            started: false,
            sent: false,
            starts: 0,
        };
        board.set16(0x0400_0130, 0x03FF); // no key pressed
        board
    }

    fn memory(&mut self, address: u32) -> Option<&mut u8> {
        let offset = address as usize & 0x00FF_FFFF;
        match address >> 24 {
            0x00 => self.bios.get_mut(address as usize),
            0x02 => self.ewram.get_mut(offset & 0x3_FFFF),
            0x03 => self.iwram.get_mut(offset & 0x7FFF),
            0x04 => self.io.get_mut(offset),
            0x05 => self.palette.get_mut(offset & 0x3FF),
            0x06 => self.vram.get_mut(offset & 0x1_FFFF),
            0x07 => self.oam.get_mut(offset & 0x3FF),
            0x08 => self.rom.get_mut(offset),
            _ => None,
        }
    }

    fn get8(&mut self, address: u32) -> u8 {
        self.memory(address).copied().unwrap_or(0)
    }

    fn get16(&mut self, address: u32) -> u16 {
        u16::from_le_bytes([self.get8(address), self.get8(address + 1)])
    }

    fn get32(&mut self, address: u32) -> u32 {
        u32::from(self.get16(address)) | (u32::from(self.get16(address + 2)) << 16)
    }

    fn set8(&mut self, address: u32, value: u8) {
        if let Some(byte) = self.memory(address) {
            *byte = value;
        }
    }

    fn set16(&mut self, address: u32, value: u16) {
        for (i, byte) in (0..).zip(value.to_le_bytes()) {
            self.set8(address + i, byte);
        }
    }

    fn set32(&mut self, address: u32, value: u32) {
        for (i, byte) in (0..).zip(value.to_le_bytes()) {
            self.set8(address + i, byte);
        }
    }

    fn load(&mut self, address: u32, bytes: &[u8]) {
        for (i, &byte) in (0..).zip(bytes) {
            self.set8(address + i, byte);
        }
    }

    fn bytes(&mut self, address: u32, len: usize) -> Vec<u8> {
        (0..len as u32).map(|i| self.get8(address + i)).collect()
    }

    fn words(&mut self, address: u32, words: &[u32]) {
        for (i, &word) in (0..).zip(words) {
            self.set32(address + 4 * i, word);
        }
    }

    fn pending(&mut self) -> bool {
        self.get16(0x0400_0200) & self.get16(0x0400_0202) != 0
    }

    fn irq_line(&mut self) -> bool {
        self.get16(0x0400_0208) & 1 != 0 && self.pending()
    }

    fn raise(&mut self, bits: u16) {
        let flags = self.get16(0x0400_0202) | bits;
        self.set16(0x0400_0202, flags);
    }

    fn io_write(&mut self, address: u32, value: u8) {
        match address {
            0x0400_0202 | 0x0400_0203 => {
                // The receiver acknowledges the serial flag, then loads its reply.
                if address == 0x0400_0202 && value & 0x80 != 0 {
                    self.sent = false;
                }
                let old = self.get8(address);
                self.set8(address, old & !value);
            }
            0x0400_0301 => {
                self.halted = true;
                self.halts.push(value);
            }
            0x0400_0128 => {
                self.set8(address, value);
                if value & 0x80 != 0 {
                    self.started = true;
                    self.starts += 1;
                }
            }
            _ => {
                if address == 0x0400_012A {
                    self.sent = true;
                }
                self.set8(address, value);
            }
        }
    }

    /// `true` when the port is in Multiplayer mode, `false` for Normal32.
    fn multiplayer(&mut self) -> bool {
        self.get16(0x0400_0128) & 0x3000 == 0x2000
    }

    fn finish_transfer(&mut self) {
        let control = self.get16(0x0400_0128) & !0x80;
        self.set16(0x0400_0128, control);
        self.started = false;
        self.sent = false;
        if control & 0x4000 != 0 {
            self.raise(0x80);
        }
    }
}

impl Bus for Board {
    fn cycle(&mut self, cycle: Cycle, value: u32) -> u32 {
        if cycle.kind == Kind::I {
            return 0;
        }
        let size = cycle.size as u32;
        let address = cycle.address & !(size - 1);
        match cycle.dir {
            Dir::Read => (0..size)
                .map(|i| u32::from(self.get8(address + i)) << (8 * i))
                .fold(0, |a, b| a | b),
            Dir::Write => {
                if address >> 24 == 0x04 {
                    for i in 0..size {
                        self.io_write(address + i, (value >> (8 * i)) as u8);
                    }
                } else if (0x02..=0x07).contains(&(address >> 24)) {
                    self.writes.push((address, cycle.size, value));
                    for i in 0..size {
                        self.set8(address + i, (value >> (8 * i)) as u8);
                    }
                }
                0
            }
        }
    }
}

struct Machine {
    cpu: Cpu,
    bus: Board,
}

fn image() -> Option<Vec<u8>> {
    let Some(path) = std::env::var_os("TOP_GBA_OPENBIOS") else {
        eprintln!(
            "skipped: set TOP_GBA_OPENBIOS to the image built by firmware/gba-openbios/build.sh"
        );
        return None;
    };
    let bytes = std::fs::read(&path).expect("read TOP_GBA_OPENBIOS");
    assert_eq!(bytes.len(), 0x4000, "the BIOS image is 16 KiB");
    Some(bytes)
}

/// Write the cartridge header fields the open image checks, and `b .` at the entry.
fn insert_cartridge(bus: &mut Board) {
    bus.set32(ROM, SPIN);
    bus.set8(ROM + 0xB2, 0x96);
    let sum = (0xA0..0xBD).fold(0u8, |sum, i| sum.wrapping_add(bus.get8(ROM + i)));
    bus.set8(ROM + 0xBD, 0u8.wrapping_sub(sum).wrapping_sub(0x19));
}

impl Machine {
    fn powered(bios: Vec<u8>) -> Self {
        let mut machine = Self {
            cpu: Cpu::new(),
            bus: Board::new(bios),
        };
        machine.cpu.reset(&mut machine.bus);
        machine
    }

    /// Cold boot through to the cartridge entry.
    fn boot() -> Option<Self> {
        let mut machine = Self::powered(image()?);
        insert_cartridge(&mut machine.bus);
        // The reset fetch happened before the header existed; BIOS code is unaffected.
        machine.run_to(ROM);
        machine.bus.writes.clear();
        Some(machine)
    }

    /// Address of the next instruction to execute.
    fn pc(&self) -> u32 {
        let width = if self.cpu.thumb() { 2 } else { 4 };
        self.cpu.state.r[15].wrapping_sub(2 * width)
    }

    fn step(&mut self) {
        if self.bus.halted {
            if self.bus.pending() {
                self.bus.halted = false;
            } else if let Some(bits) = self.bus.wake.pop_front() {
                self.bus.raise(bits);
            }
            return;
        }
        let lines = Lines {
            irq: self.bus.irq_line(),
            fiq: false,
        };
        self.cpu.step(&mut self.bus, lines);
    }

    fn run_to(&mut self, target: u32) {
        for _ in 0..LIMIT {
            if !self.bus.halted && self.pc() == target {
                return;
            }
            self.step();
        }
        panic!(
            "never reached {target:#010X}; stopped at {:#010X}, halted {}",
            self.pc(),
            self.bus.halted
        );
    }

    fn run_steps(&mut self, steps: usize) {
        for _ in 0..steps {
            self.step();
        }
    }

    /// Point an ARM caller at `swi number`, with register sentinels.
    fn start_swi(&mut self, number: u8, args: [u32; 4]) {
        self.bus
            .set32(ARM_STUB, 0xEF00_0000 | (u32::from(number) << 16));
        self.bus.set32(ARM_STUB + 4, SPIN);
        self.cpu.state.cpsr &= !THUMB_BIT;
        self.cpu.state.r[..4].copy_from_slice(&args);
        for (value, register) in (0x5A5A_0004..).zip(&mut self.cpu.state.r[4..13]) {
            *register = value;
        }
        self.cpu.state.r[14] = 0x5A5A_000E;
        self.cpu.jump_to(&mut self.bus, ARM_STUB);
    }

    /// Run `swi number` from ARM state and check what it must preserve.
    fn swi(&mut self, number: u8, args: [u32; 4]) -> [u32; 4] {
        self.start_swi(number, args);
        let before = self.cpu.state;
        self.run_to(ARM_STUB + 4);
        let after = &self.cpu.state;
        assert_eq!(after.r[4..15], before.r[4..15], "SWI {number:02X} r4-r14");
        assert_eq!(after.cpsr, before.cpsr, "SWI {number:02X} CPSR");
        [after.r[0], after.r[1], after.r[2], after.r[3]]
    }

    fn swi_thumb(&mut self, number: u8, args: [u32; 4]) -> [u32; 4] {
        self.bus.set16(THUMB_STUB, 0xDF00 | u16::from(number));
        self.bus.set16(THUMB_STUB + 2, 0xE7FE);
        self.cpu.state.r[..4].copy_from_slice(&args);
        self.cpu.state.cpsr |= THUMB_BIT;
        self.cpu.jump_to(&mut self.bus, THUMB_STUB);
        self.run_to(THUMB_STUB + 2);
        assert!(self.cpu.thumb(), "SWI {number:02X} returns in Thumb state");
        let r = self.cpu.state.r;
        [r[0], r[1], r[2], r[3]]
    }

    /// A game handler at 03000100 that acknowledges `IE & IF` and records it at 03007FF8.
    fn install_irq_handler(&mut self) {
        self.bus.words(
            0x0300_0100,
            &[
                0xE3A0_0404, // mov r0, #0x04000000
                0xE590_1200, // ldr r1, [r0, #0x200]
                0xE001_1821, // and r1, r1, r1, lsr #16
                0xE280_2C02, // add r2, r0, #0x200
                0xE1C2_10B2, // strh r1, [r2, #2]
                0xE150_20B8, // ldrh r2, [r0, #-8]
                0xE182_2001, // orr r2, r2, r1
                0xE140_20B8, // strh r2, [r0, #-8]
                0xE12F_FF1E, // bx lr
            ],
        );
        self.bus.set32(0x0300_7FFC, 0x0300_0100);
    }
}

#[test]
fn boot_hands_off_to_the_cartridge() {
    let Some(mut m) = Machine::boot() else { return };
    assert_eq!(m.cpu.state.r[..13], [0; 13]);
    assert_eq!(m.cpu.state.r[14], ROM);
    assert_eq!(m.cpu.state.cpsr, 0x1F);
    assert_eq!(m.cpu.state.r[13], 0x0300_7F00);
    assert_eq!(m.cpu.reg_in(Mode::Irq, 13), 0x0300_7FA0);
    assert_eq!(m.cpu.reg_in(Mode::Supervisor, 13), 0x0300_7FE0);
    assert_eq!(m.bus.get8(0x0400_0300), 1, "POSTFLG");
    assert_eq!(m.bus.get16(0x0400_0000), 0x0080, "forced blank");
    assert_eq!(m.bus.get16(0x0400_0088), 0x0200, "SOUNDBIAS");
    assert_eq!(m.bus.get16(0x0400_0204), 0, "WAITCNT");
    assert_eq!(m.bus.get16(0x0400_0208), 0, "IME");
}

#[test]
fn boot_waits_for_cable_without_cartridge_or_with_start_select() {
    let Some(bios) = image() else { return };
    let mut empty = Machine::powered(bios.clone());
    empty.run_steps(400_000);
    assert!(empty.pc() < 0x4000, "no cartridge: stays in the BIOS");
    assert!(empty.bus.starts > 0 || empty.bus.sent, "the port is armed");

    let mut chord = Machine::powered(bios);
    insert_cartridge(&mut chord.bus);
    chord.bus.set16(0x0400_0130, 0x03FF & !0x000C);
    chord.run_steps(400_000);
    assert!(chord.pc() < 0x4000, "Start+Select: stays in the BIOS");
}

#[test]
fn swi_00_soft_reset_selects_the_entry_and_clears_the_top_of_iwram() {
    for (selector, entry) in [(0u8, ROM), (1, 0x0200_0000)] {
        let Some(mut m) = Machine::boot() else { return };
        m.bus.set32(0x0200_0000, SPIN);
        m.bus.set32(0x0200_0100, 0xCAFE_F00D);
        m.bus.set32(0x0300_7FFC, 0x0300_1234);
        m.bus.set32(0x0300_7E00, 0xFFFF_FFFF);
        m.bus.set8(0x0300_7FFA, selector);
        m.start_swi(0x00, [7, 7, 7, 7]);
        m.run_to(entry);
        assert_eq!(m.cpu.state.r[..13], [0; 13]);
        assert_eq!(m.cpu.state.r[14], entry);
        assert_eq!(m.cpu.state.cpsr, 0x1F);
        assert_eq!(m.cpu.state.r[13], 0x0300_7F00);
        assert_eq!(m.cpu.reg_in(Mode::Irq, 13), 0x0300_7FA0);
        assert_eq!(m.cpu.reg_in(Mode::Supervisor, 13), 0x0300_7FE0);
        assert_eq!(m.cpu.reg_in(Mode::Irq, 14), 0);
        assert_eq!(m.cpu.reg_in(Mode::Supervisor, 14), 0);
        assert_eq!(m.bus.get32(0x0300_7FFC), 0);
        assert_eq!(m.bus.get32(0x0300_7E00), 0);
        assert_eq!(m.bus.get32(0x0200_0100), 0xCAFE_F00D);
    }
}

#[test]
fn swi_01_register_ram_reset_clears_the_selected_regions() {
    let Some(mut m) = Machine::boot() else { return };
    m.bus.iwram[..0x7E00].fill(0xAA);
    m.bus.oam.fill(0xBB);
    m.bus.palette.fill(0xCC);
    m.bus.ewram.fill(0xDD);
    m.bus.set32(0x0300_7FFC, 0x0300_0100);
    m.bus.set16(0x0400_0000, 0x1234);
    let args = [0x12, 1, 2, 3];
    assert_eq!(m.swi(0x01, args), args);
    assert!(m.bus.iwram[..0x7E00].iter().all(|&b| b == 0));
    assert!(m.bus.oam.iter().all(|&b| b == 0));
    assert!(m.bus.palette.iter().all(|&b| b == 0xCC));
    assert!(m.bus.ewram.iter().all(|&b| b == 0xDD));
    assert_eq!(m.bus.get32(0x0300_7FFC), 0x0300_0100);
    assert_eq!(m.bus.get16(0x0400_0000), 0x0080);

    m.bus.set16(0x0400_0000, 0);
    m.bus.set16(0x0400_0120, 0xBEEF);
    m.swi(0x01, [0, 0, 0, 0]);
    assert_eq!(m.bus.get16(0x0400_0000), 0x0080, "forced blank with mask 0");
    assert_eq!(m.bus.get16(0x0400_0120), 0, "SIODATA32 low with mask 0");

    // The caller's stack may sit inside a region being cleared.
    m.cpu.state.r[13] = 0x0300_4000;
    m.bus.vram.fill(0xEE);
    m.swi(0x01, [0x0F, 0, 0, 0]);
    assert!(m.bus.vram.iter().all(|&b| b == 0));
    assert!(m.bus.ewram.iter().all(|&b| b == 0));
    assert!(m.bus.palette.iter().all(|&b| b == 0));
}

#[test]
fn swi_01_register_ram_reset_resets_the_device_groups() {
    let Some(mut m) = Machine::boot() else { return };
    for address in [
        0x0400_0020,
        0x0400_0022,
        0x0400_0026,
        0x0400_00BA,
        0x0400_0200,
    ] {
        m.bus.set16(address, 0x5555);
    }
    m.bus.set16(0x0400_0088, 0);
    m.bus.set16(0x0400_0134, 0);
    m.swi(0x01, [0xE0, 0, 0, 0]);
    assert_eq!(
        m.bus.get16(0x0400_0134) & 0x8000,
        0x8000,
        "RCNT general purpose"
    );
    assert_eq!(m.bus.get16(0x0400_0088), 0x0200, "SOUNDBIAS");
    assert_eq!(m.bus.get16(0x0400_0020), 0x0100, "BG2PA");
    assert_eq!(m.bus.get16(0x0400_0022), 0, "BG2PB");
    assert_eq!(m.bus.get16(0x0400_0026), 0x0100, "BG2PD");
    assert_eq!(m.bus.get16(0x0400_00BA), 0, "DMA0 control");
    assert_eq!(m.bus.get16(0x0400_0200), 0, "IE");
}

#[test]
fn swi_02_03_27_write_haltcnt() {
    let Some(mut m) = Machine::boot() else { return };
    m.bus.set16(0x0400_0200, 8);
    m.bus.set16(0x0400_0202, 8);
    let args = [11, 12, 0x80, 14];
    assert_eq!(m.swi(0x02, args), args);
    assert_eq!(m.bus.get16(0x0400_0202), 8, "Halt does not acknowledge");
    assert_eq!(m.swi(0x03, args), args);
    assert_eq!(m.swi(0x27, args), args);
    assert_eq!(m.swi(0x27, [0; 4]), [0; 4]);
    assert_eq!(m.bus.halts, [0x00, 0x80, 0x80, 0x00]);
}

#[test]
fn swi_04_returns_at_once_for_a_flag_already_set() {
    let Some(mut m) = Machine::boot() else { return };
    m.bus.set16(0x0300_7FF8, 0x0009);
    let args = [0, 1, 2, 3];
    assert_eq!(m.swi(0x04, args), args);
    assert_eq!(m.bus.get16(0x0300_7FF8), 0x0008);
    assert_eq!(m.bus.get16(0x0400_0208), 1, "IME");
    assert!(m.bus.halts.is_empty());
}

#[test]
fn swi_04_and_05_wait_for_a_new_flag() {
    for (number, args) in [(0x04u8, [1, 1, 2, 3]), (0x05, [0x123, 0x456, 2, 3])] {
        let Some(mut m) = Machine::boot() else { return };
        m.install_irq_handler();
        m.bus.set16(0x0400_0200, 0x0009);
        m.bus.set16(0x0300_7FF8, 0x0001);
        // Timer 0 first, then VBlank: only the second ends the wait.
        m.bus.wake.extend([0x0008, 0x0001]);
        assert_eq!(m.swi(number, args), args);
        assert_eq!(m.bus.get16(0x0300_7FF8), 0x0008);
        assert_eq!(m.bus.get16(0x0400_0202), 0);
        assert_eq!(m.bus.halts, [0, 0]);
    }
}

#[test]
fn irq_with_a_null_handler_acknowledges_and_restores() {
    let Some(mut m) = Machine::boot() else { return };
    m.bus.set16(0x0400_0200, 0x0009);
    m.bus.set16(0x0400_0202, 0x000D);
    m.bus.set16(0x0300_7FF8, 0x0100);
    for (value, register) in (0x7700..).zip(&mut m.cpu.state.r[..13]) {
        *register = value;
    }
    m.cpu.jump_to(&mut m.bus, ROM);
    let before = m.cpu.state;
    m.bus.set16(0x0400_0208, 1);
    m.run_steps(200);
    assert_eq!(m.pc(), ROM);
    assert_eq!(m.bus.get16(0x0400_0202), 0x0004, "only enabled requests");
    assert_eq!(m.bus.get16(0x0300_7FF8), 0x0100, "no BIOS flags");
    assert_eq!(m.cpu.state.r[..15], before.r[..15]);
    assert_eq!(m.cpu.state.cpsr, before.cpsr);
}

fn check_division(number: u8, numerator: i32, denominator: i32, expected: [u32; 3]) {
    let Some(mut m) = Machine::boot() else { return };
    let args = if number == 0x07 {
        [denominator as u32, numerator as u32, 0, 0]
    } else {
        [numerator as u32, denominator as u32, 0, 0]
    };
    let [quotient, remainder, opcode, magnitude] = m.swi(number, args);
    assert_eq!(
        [quotient, remainder, magnitude],
        expected,
        "{numerator} / {denominator}"
    );
    assert_eq!(opcode, 0xEF00_0000 | (u32::from(number) << 16));
}

#[test]
fn swi_06_07_divide() {
    let word = |v: i32| v as u32;
    let min = i32::MIN;
    for number in [0x06, 0x07] {
        check_division(number, -1234, 10, [word(-123), word(-4), 123]);
        check_division(number, 1234, -10, [word(-123), 4, 123]);
        check_division(number, -1234, -10, [123, word(-4), 123]);
        check_division(number, 7, 0, [1, 7, 1]);
        check_division(number, -7, 0, [word(-1), word(-7), 1]);
        check_division(number, 0, 0, [1, 0, 1]);
        check_division(number, min, -1, [word(min), 0, word(min)]);
        check_division(number, 3, 7, [0, 3, 0]);
        check_division(number, i32::MAX, 1, [word(i32::MAX), 0, word(i32::MAX)]);
    }
}

#[test]
fn swi_06_from_thumb_keeps_r2() {
    let Some(mut m) = Machine::boot() else { return };
    let got = m.swi_thumb(0x06, [100, 7, 0xAAAA_5555, 0]);
    assert_eq!(got, [14, 2, 0xAAAA_5555, 14]);
}

#[test]
fn swi_08_square_root() {
    let Some(mut m) = Machine::boot() else { return };
    let sweep = (0..32).flat_map(|bit| {
        let p = 1u32 << bit;
        [p - 1, p, p + 1, p.wrapping_mul(3)]
    });
    for n in [0, 15, 16, 0xFFFF_FFFF].into_iter().chain(sweep) {
        assert_eq!(m.swi(0x08, [n, 1, 2, 3]), [n.isqrt(), 1, 2, 3], "sqrt({n})");
    }
}

#[test]
fn swi_09_arctan() {
    let Some(mut m) = Machine::boot() else { return };
    assert_eq!(
        m.swi(0x09, [0x4000, 0, 0, 0]),
        [0x2000, 0xFFFF_C000, 0xEF09_0000, 0x8000]
    );
    assert_eq!(
        m.swi(0x09, [0x4001, 0, 0, 0]),
        [0x1FFF, 0xFFFF_BFFE, 0xEF09_0000, 0x7FFE]
    );
}

#[test]
fn swi_0a_arctan2() {
    let Some(mut m) = Machine::boot() else { return };
    let cases: [(i32, i32, u32); 8] = [
        (0, 0, 0),
        (1, 0, 0),
        (-1, 0, 0x8000),
        (0, 1, 0x4000),
        (0, -1, 0xC000),
        (1, 1, 0x2000),
        (-1, 1, 0x6000),
        (-1, -1, 0xA000),
    ];
    for (x, y, angle) in cases {
        let [got, r1, r2, r3] = m.swi(0x0A, [x as u32, y as u32, 0, 0]);
        assert_eq!(
            (got, r2, r3),
            (angle, 0xEF0A_0000, 0x170),
            "atan2({y}, {x})"
        );
        if x == 0 || y == 0 {
            assert_eq!(r1, y as u32, "r1 is kept on an axis");
        }
    }
}

#[test]
fn swi_0b_cpu_set() {
    let Some(mut m) = Machine::boot() else { return };
    m.bus.set16(0x0200_0100, 0x1234);
    let args = [0x0200_0100, 0x0200_0200, 0x0100_0003, 9];
    assert_eq!(m.swi(0x0B, args), args);
    assert_eq!(
        m.bus.bytes(0x0200_0200, 8),
        [0x34, 0x12, 0x34, 0x12, 0x34, 0x12, 0, 0]
    );
    assert!(
        m.bus
            .writes
            .iter()
            .filter(|w| w.0 >> 24 == 2)
            .all(|w| w.1 == Size::Half)
    );

    let words = [1u32, 2, 3, 4];
    m.bus.words(0x0200_0300, &words);
    m.swi(0x0B, [0x0200_0300, 0x0200_0400, (1 << 26) | 4, 0]);
    assert_eq!(m.bus.bytes(0x0200_0400, 16), m.bus.bytes(0x0200_0300, 16));
    assert_eq!(m.bus.get32(0x0200_0410), 0);

    for args in [
        [0x0200_0300, 0x0200_0500, 1 << 26, 0],
        [0x0000_0000, 0x0200_0500, (1 << 26) | 4, 0],
        [0x0000_3FF0, 0x0200_0500, 4, 0],
    ] {
        m.swi(0x0B, args);
        assert_eq!(m.bus.bytes(0x0200_0500, 16), [0; 16], "{args:08X?}");
    }
}

#[test]
fn swi_0c_cpu_fast_set() {
    let Some(mut m) = Machine::boot() else { return };
    let words: Vec<u32> = (1..=24).collect();
    m.bus.words(0x0200_0100, &words);
    let args = [0x0200_0100, 0x0200_0200, 9, 0];
    assert_eq!(m.swi(0x0C, args), args);
    assert_eq!(m.bus.bytes(0x0200_0200, 64), m.bus.bytes(0x0200_0100, 64));
    assert_eq!(m.bus.get32(0x0200_0240), 0, "nine words program sixteen");

    m.swi(0x0C, [0x0200_0100, 0x0200_0300, 0x0100_0008, 0]);
    for i in 0..8 {
        assert_eq!(m.bus.get32(0x0200_0300 + 4 * i), 1);
    }
    assert_eq!(m.bus.get32(0x0200_0320), 0);

    m.swi(0x0C, [0x0200_0100, 0x0200_0400, 0, 0]);
    m.swi(0x0C, [0x0000_0000, 0x0200_0400, 8, 0]);
    assert_eq!(m.bus.bytes(0x0200_0400, 32), [0; 32]);
}

#[test]
fn swi_0d_returns_the_word_sum_of_the_image() {
    let Some(mut m) = Machine::boot() else { return };
    let sum = m
        .bus
        .bios
        .chunks_exact(4)
        .map(|w| u32::from_le_bytes(w.try_into().expect("four bytes")))
        .fold(0u32, u32::wrapping_add);
    assert_eq!(m.swi(0x0D, [1, 2, 3, 4]), [sum, 2, 3, 4]);
}

#[test]
fn swi_0e_background_affine() {
    let Some(mut m) = Machine::boot() else { return };
    let record = 0x0200_0100;
    m.bus.set32(record, 3 << 8);
    m.bus.set32(record + 4, 4 << 8);
    for (offset, value) in [(8, 1), (10, 2), (12, 0x100), (14, 0x100), (16, 0)] {
        m.bus.set16(record + offset, value);
    }
    let args = [record, 0x0200_0200, 1, 5];
    assert_eq!(m.swi(0x0E, args), args);
    let matrix = [0x200, 0x204].map(|o| m.bus.get32(0x0200_0000 + o));
    assert_eq!(matrix, [0x0000_0100, 0x0100_0000]);
    assert_eq!(m.bus.get32(0x0200_0208), 0x200);
    assert_eq!(m.bus.get32(0x0200_020C), 0x200);
}

/// The four OBJ matrix terms for one record written by SWI 0F with `stride`.
fn obj_matrix(m: &mut Machine, sx: u16, sy: u16, angle: u16, stride: u32) -> [i16; 4] {
    m.bus.set16(0x0200_0100, sx);
    m.bus.set16(0x0200_0102, sy);
    m.bus.set16(0x0200_0104, angle);
    let args = [0x0200_0100, 0x0200_0200, 1, stride];
    assert_eq!(m.swi(0x0F, args), args);
    [0, 1, 2, 3].map(|i| m.bus.get16(0x0200_0200 + i * stride) as i16)
}

#[test]
fn swi_0f_object_affine_and_the_sine_table() {
    let Some(mut m) = Machine::boot() else { return };
    m.bus.ewram[0x200..0x220].fill(0xC3);
    assert_eq!(
        obj_matrix(&mut m, 0x100, 0x100, 0x4000, 8),
        [0, -256, 256, 0]
    );
    assert_eq!(m.bus.bytes(0x0200_0202, 6), [0xC3; 6]);
    for i in 0..256u16 {
        let turn = f64::from(i) / 256.0 * std::f64::consts::TAU;
        let sine = (turn.sin() * 16_384.0).trunc() as i16;
        let cosine = (turn.cos() * 16_384.0).trunc() as i16;
        // Unit Q14 scales give the table entries themselves.
        let got = obj_matrix(&mut m, 0x4000, 0x4000, (i << 8) | 0x7F, 2);
        assert_eq!(got, [cosine, -sine, sine, cosine], "angle {i}");
    }
}

/// Run an unpacking call over `stream` and return `len` output bytes.
fn unpack(m: &mut Machine, number: u8, stream: &[u8], len: usize) -> Vec<u8> {
    m.bus.ewram[0x1000..0x1100].fill(0);
    m.bus.ewram[0x2000..0x2100].fill(0);
    m.bus.load(0x0200_1000, stream);
    let args = [0x0200_1000, 0x0200_2000, 0, 0];
    m.bus.writes.clear();
    assert_eq!(m.swi(number, args), args);
    m.bus.bytes(0x0200_2000, len)
}

/// Sizes of the data writes into the output buffer.
fn output_writes(m: &Machine) -> Vec<Size> {
    m.bus
        .writes
        .iter()
        .filter(|w| (0x0200_2000..0x0200_2100).contains(&w.0))
        .map(|w| w.1)
        .collect()
}

#[test]
fn swi_10_bit_unpack() {
    let Some(mut m) = Machine::boot() else { return };
    m.bus.set8(0x0200_1000, 0x1B);
    m.bus.load(0x0200_1100, &[1, 0, 2, 8, 1, 0, 0, 0]);
    let args = [0x0200_1000, 0x0200_2000, 0x0200_1100, 0];
    assert_eq!(m.swi(0x10, args), args);
    assert_eq!(m.bus.bytes(0x0200_2000, 4), [4, 3, 2, 0]);
    assert_eq!(output_writes(&m), [Size::Word]);
    // The zero flag adds the offset to zero fields too.
    m.bus.set8(0x0200_1107, 0x80);
    m.swi(0x10, args);
    assert_eq!(m.bus.bytes(0x0200_2000, 4), [4, 3, 2, 1]);
}

#[test]
fn swi_11_12_lz77() {
    let Some(mut m) = Machine::boot() else { return };
    let wram = [0x10, 4, 0, 0, 0x40, 0x41, 0, 0];
    assert_eq!(unpack(&mut m, 0x11, &wram, 5), [0x41, 0x41, 0x41, 0x41, 0]);
    let vram = [0x10, 6, 0, 0, 0x20, 0x41, 0x42, 0x10, 0x01];
    assert_eq!(
        unpack(&mut m, 0x12, &vram, 6),
        [0x41, 0x42, 0x41, 0x42, 0x41, 0x42]
    );
    assert_eq!(output_writes(&m), [Size::Half; 3]);
}

#[test]
fn swi_13_huffman() {
    let Some(mut m) = Machine::boot() else { return };
    let stream = [0x28, 4, 0, 0, 0x01, 0xC0, 0x41, 0x42, 0, 0, 0, 0x50];
    assert_eq!(unpack(&mut m, 0x13, &stream, 4), [0x41, 0x42, 0x41, 0x42]);
    assert_eq!(output_writes(&m), [Size::Word]);
    // An even tree size byte puts the stream words on a halfword boundary.
    let even = [0x28, 4, 0, 0, 0x02, 0xC0, 0x41, 0x42, 0, 0, 0, 0, 0, 0x50];
    assert_eq!(unpack(&mut m, 0x13, &even, 4), [0x41, 0x42, 0x41, 0x42]);
    // Four-bit symbols 1, 2, 1, 2 pack low nibble first.
    let nibbles = [0x24, 2, 0, 0, 0x01, 0xC0, 0x01, 0x02, 0, 0, 0, 0x50];
    assert_eq!(unpack(&mut m, 0x13, &nibbles, 4), [0x21, 0x21, 0, 0]);
}

#[test]
fn swi_14_15_run_length() {
    let Some(mut m) = Machine::boot() else { return };
    let stream = [0x30, 6, 0, 0, 0x80, 0x41, 0x02, 0x42, 0x43, 0x44];
    let expected = [0x41, 0x41, 0x41, 0x42, 0x43, 0x44];
    assert_eq!(unpack(&mut m, 0x14, &stream, 6), expected);
    assert_eq!(output_writes(&m), [Size::Byte; 6]);
    assert_eq!(unpack(&mut m, 0x15, &stream, 6), expected);
    assert_eq!(output_writes(&m), [Size::Half; 3]);
}

#[test]
fn swi_16_17_18_difference_filters() {
    let Some(mut m) = Machine::boot() else { return };
    let bytes = [0x81, 4, 0, 0, 0xFF, 0x02, 0xFE, 0x04];
    let expected = [0xFF, 0x01, 0xFF, 0x03];
    assert_eq!(unpack(&mut m, 0x16, &bytes, 4), expected);
    assert_eq!(unpack(&mut m, 0x17, &bytes, 4), expected);
    assert_eq!(output_writes(&m), [Size::Half; 2]);
    let halves = [0x82, 6, 0, 0, 0xFF, 0xFF, 0x02, 0x00, 0xFE, 0xFF];
    assert_eq!(
        unpack(&mut m, 0x18, &halves, 6),
        [0xFF, 0xFF, 0x01, 0x00, 0xFF, 0xFF]
    );
}

#[test]
fn unpacking_an_invalid_or_empty_stream_writes_nothing() {
    let Some(mut m) = Machine::boot() else { return };
    for number in 0x11..=0x18u8 {
        unpack(&mut m, number, &[0xF0, 8, 0, 0, 1, 2, 3, 4], 0);
        assert!(
            output_writes(&m).is_empty(),
            "SWI {number:02X} invalid header"
        );
    }
    for (number, header) in [(0x11u8, 0x10u8), (0x13, 0x28), (0x14, 0x30), (0x16, 0x81)] {
        unpack(&mut m, number, &[header, 0, 0, 0, 1, 2, 3, 4], 0);
        assert!(output_writes(&m).is_empty(), "SWI {number:02X} empty");
    }
}

#[test]
fn swi_19_sound_bias_ramps_to_the_target() {
    let Some(mut m) = Machine::boot() else { return };
    m.bus.set16(0x0400_0088, 0xC200);
    m.swi(0x19, [0, 1, 2, 3]);
    assert_eq!(m.bus.get16(0x0400_0088), 0xC000);
    let args = [5, 1, 2, 3];
    assert_eq!(m.swi(0x19, args), args);
    assert_eq!(m.bus.get16(0x0400_0088), 0xC200);
}

#[test]
fn swi_1a_1b_sound_driver_setup() {
    let Some(mut m) = Machine::boot() else { return };
    let area = 0x0200_1000;
    m.bus.set16(area + 4, 0xFFFF);
    m.bus.set16(0x0400_00C6, 0);
    assert_eq!(m.swi(0x1A, [area, 1, 2, 3]), [area, 1, 2, 3]);
    assert_eq!(m.bus.get32(0x0300_7FF0), area);
    assert_eq!(m.bus.get32(area), 0x6873_6D53);
    assert_eq!(m.bus.get16(area + 4), 0);
    assert_eq!(m.bus.get16(0x0400_00C6), 0, "no DMA");
    m.swi(0x1B, [0x85, 0, 0, 0]);
    assert_eq!(m.bus.get8(area + 5), 5);
    m.swi(0x1B, [0x0003_0000, 0, 0, 0]);
    assert_eq!(m.bus.get8(area + 5), 5, "zero fields change nothing");
}

#[test]
fn silent_sound_services_change_nothing() {
    let Some(mut m) = Machine::boot() else { return };
    m.bus.set16(0x0400_00C6, 0x8000);
    let io = m.bus.io.clone();
    let args = [0, 0, 0, 0];
    // 28 is listed twice on purpose: its vector calls it twice.
    for number in [
        0x1C, 0x1D, 0x1E, 0x20, 0x21, 0x22, 0x23, 0x24, 0x28, 0x28, 0x29,
    ] {
        m.bus.writes.clear();
        assert_eq!(m.swi(number, args), args);
        assert!(
            m.bus
                .writes
                .iter()
                .all(|w| (0x0300_7E00..0x0300_8000).contains(&w.0)),
            "SWI {number:02X} only uses its stacks"
        );
    }
    assert_eq!(m.bus.io, io);
}

#[test]
fn swi_1f_midi_key_to_frequency() {
    let Some(mut m) = Machine::boot() else { return };
    let wave = 0x0200_1000;
    m.bus.set32(wave + 4, 0x0001_0000);
    for (key, hz) in [(156, 16_384), (168, 32_768), (180, 65_536)] {
        assert_eq!(m.swi(0x1F, [wave, key, 0, 9]), [hz, key, 0, 9], "key {key}");
    }
    for key in 150..=192u32 {
        for fine in [0u32, 1, 128, 255] {
            let steps = f64::from(key) - 180.0 + f64::from(fine) / 256.0;
            let exact = (65_536.0 * (steps / 12.0).exp2()).floor() as u32;
            let got = m.swi(0x1F, [wave, key, fine, 0])[0];
            // The fixed-point ratio truncates; one unit of slack (U-2675).
            assert!(
                got <= exact && exact - got <= 1,
                "{key}+{fine}: {got} {exact}"
            );
        }
    }
    m.bus.set32(wave + 4, 0xFFFF_FFFF);
    assert_eq!(
        m.swi(0x1F, [wave, 255, 255, 0])[0],
        0xFFFF_FFFF,
        "saturates"
    );
}

#[test]
fn swi_2a_jump_list_entries_return_to_their_caller() {
    let Some(mut m) = Machine::boot() else { return };
    let list = 0x0200_1000;
    m.bus.set32(list + 0x90, 0xCAFE_F00D);
    m.swi(0x2A, [list, 0, 0, 0]);
    assert_eq!(m.bus.get32(list + 0x90), 0xCAFE_F00D);
    for i in 0..36 {
        let entry = m.bus.get32(list + 4 * i);
        assert!(entry < 0x4000 && entry % 4 == 0, "entry {i}: {entry:#X}");
        m.cpu.state.r[..4].copy_from_slice(&[1, 2, 3, 4]);
        m.cpu.state.r[14] = ROM;
        m.cpu.jump_to(&mut m.bus, entry);
        m.run_to(ROM);
        assert_eq!(m.cpu.state.r[..4], [1, 2, 3, 4]);
    }
}

#[test]
fn swi_26_hard_reset_boots_again() {
    let Some(mut m) = Machine::boot() else { return };
    m.bus.set32(0x0200_0100, 0xCAFE_F00D);
    m.start_swi(0x26, [1, 2, 3, 4]);
    m.run_to(ROM);
    assert_eq!(m.cpu.state.cpsr, 0x1F);
    assert_eq!(m.cpu.state.r[13], 0x0300_7F00);
    assert_eq!(m.bus.get32(0x0200_0100), 0xCAFE_F00D);
}

#[test]
fn unsupported_swi_and_undefined_instruction_stop() {
    let Some(mut m) = Machine::boot() else { return };
    m.start_swi(0x2B, [0; 4]);
    m.run_to(0x20);
    m.run_steps(16);
    assert_eq!(m.pc(), 0x20);
    assert_eq!(m.cpu.state.cpsr & 0xC0, 0xC0);

    let Some(mut m) = Machine::boot() else { return };
    m.bus.set32(ARM_STUB, 0xE7F0_00F0); // permanently undefined
    m.cpu.jump_to(&mut m.bus, ARM_STUB);
    m.run_to(0x20);
    assert_eq!(m.cpu.state.cpsr & 0xDF, 0xDB);
}

// ------------------------------------------------------------------ cable boot

/// Parameter block, payload and header of the synthetic wire vector (note 16).
const PARAM: u32 = 0x0200_2000;
const PAYLOAD: u32 = 0x0200_1000;

fn set_params(bus: &mut Board, hh: u8, clients: [u8; 3], length: u32) {
    bus.set8(PARAM + 0x14, hh);
    bus.load(PARAM + 0x19, &clients);
    bus.set8(PARAM + 0x1C, 0x81);
    bus.set8(PARAM + 0x1E, 0x02);
    bus.set32(PARAM + 0x20, PAYLOAD);
    bus.set32(PARAM + 0x24, PAYLOAD + length);
}

#[test]
fn swi_25_rejects_bad_arguments_without_starting() {
    let Some(mut m) = Machine::boot() else { return };
    let cases: [(u32, u32, u8); 5] = [
        (3, 0x100, 0x02),
        (0, 0, 0x02),
        (0, 0x108, 0x02),
        (0, 0x100, 0x00),
        (2, 0x100, 0x06),
    ];
    for (mode, length, mask) in cases {
        set_params(&mut m.bus, 0x11, [2, 0xFF, 0xFF], length);
        m.bus.set8(PARAM + 0x1E, mask);
        assert_eq!(m.swi(0x25, [PARAM, mode, 7, 8]), [1, mode, 7, 8]);
    }
    assert_eq!(m.bus.starts, 0);
}

/// What the parent put on the wire in one scripted run.
struct Wire {
    result: u32,
    first_word: u32,
    crc: u16,
}

/// Run SWI 25 on the note 16 payload against a child scripted from the protocol table.
fn scripted_child(mode: u32, child_crc: u16) -> Option<Wire> {
    let mut m = Machine::boot()?;
    set_params(&mut m.bus, 0x11, [0x02, 0xFF, 0xFF], 0x100);
    m.start_swi(0x25, [PARAM, mode, 0, 0]);
    let data = if mode == 1 { 128 } else { 64 };
    let mut sent = Vec::new();
    let mut polls = 0;
    for _ in 0..LIMIT {
        if m.pc() == ARM_STUB + 4 {
            break;
        }
        m.step();
        if !m.bus.started {
            continue;
        }
        let multi = m.bus.multiplayer();
        assert_eq!(multi, mode == 1);
        let word = if multi {
            u32::from(m.bus.get16(0x0400_012A))
        } else {
            m.bus.get32(0x0400_0120)
        };
        let index = sent.len();
        sent.push(word);
        let reply: u16 = if index == 0 {
            assert_eq!(word, 0x000C, "length field");
            0x7303
        } else if index <= data {
            let step = if multi { 2 } else { 4 };
            (0x00C0 + step * (index - 1)) as u16
        } else {
            match (word, polls) {
                (0x0065, 0) => {
                    polls = 1;
                    0x0074
                }
                (0x0065, _) => {
                    polls = 2;
                    0x0075
                }
                (0x0066, _) => {
                    polls = 3;
                    0x0075
                }
                _ => {
                    assert_eq!(polls, 3, "CRC only after 0066");
                    child_crc
                }
            }
        };
        if multi {
            for (i, half) in (0..).zip([word as u16, reply, 0xFFFF, 0xFFFF]) {
                m.bus.set16(0x0400_0120 + 2 * i, half);
            }
        } else {
            m.bus.set32(0x0400_0120, u32::from(reply) << 16);
        }
        m.bus.finish_transfer();
    }
    assert_eq!(m.pc(), ARM_STUB + 4, "SWI 25 returns");
    let first_word = if mode == 1 {
        sent[1] | (sent[2] << 16)
    } else {
        sent[1]
    };
    Some(Wire {
        result: m.cpu.state.r[0],
        first_word,
        crc: *sent.last().expect("exchanges") as u16,
    })
}

#[test]
fn swi_25_wire_vector() {
    for (mode, first_word, crc) in [
        (0, 0x3A30_D49B, 0xAADD),
        (2, 0x3A30_D49B, 0xAADD),
        (1, 0x1D75_9FDB, 0x0763),
    ] {
        let Some(wire) = scripted_child(mode, crc) else {
            return;
        };
        assert_eq!(wire.result, 0, "mode {mode}");
        assert_eq!(wire.first_word, first_word, "mode {mode}");
        assert_eq!(wire.crc, crc, "mode {mode}");
        let bad = scripted_child(mode, crc ^ 1).expect("image");
        assert_eq!(bad.result, 1, "a wrong child CRC fails");
    }
}

/// One exchange with a waiting receiver, the test acting as the parent game.
fn game_exchange(child: &mut Machine, multi: bool, word: u16) -> u16 {
    for _ in 0..LIMIT {
        let armed = if multi {
            child.bus.sent
        } else {
            child.bus.started
        };
        if armed && child.bus.multiplayer() == multi {
            return deliver(child, multi, u32::from(word));
        }
        child.step();
    }
    panic!("the receiver never armed; pc {:#010X}", child.pc());
}

/// Complete the armed exchange with the parent's `word`; returns the child's reply.
fn deliver(child: &mut Machine, multi: bool, word: u32) -> u16 {
    let reply = child
        .bus
        .get16(if multi { 0x0400_012A } else { 0x0400_0122 });
    if multi {
        for (i, half) in (0..).zip([word as u16, reply, 0xFFFF, 0xFFFF]) {
            child.bus.set16(0x0400_0120 + 2 * i, half);
        }
        // Slot 1, child end of the cable.
        let control = (child.bus.get16(0x0400_0128) & !0x0030) | 0x0014;
        child.bus.set16(0x0400_0128, control);
    } else {
        child.bus.set32(0x0400_0120, word);
    }
    child.bus.finish_transfer();
    reply
}

/// Discovery and header of note 14, from the parent's side. Returns `hh` and the child's
/// client byte.
fn discover(child: &mut Machine, multi: bool, header: &[u16]) -> (u8, u8) {
    let mut probes = 0;
    while game_exchange(child, multi, 0x6200) != 0x7202 {
        probes += 1;
        assert!(probes < 32, "no 7202 reply");
    }
    for _ in 0..15 {
        assert_eq!(game_exchange(child, multi, 0x6200), 0x7202);
    }
    assert_eq!(game_exchange(child, multi, 0x6102), 0x7202);
    for (i, &half) in (0u16..).zip(header) {
        let reply = game_exchange(child, multi, half);
        assert_eq!(reply, ((0x60 - i) << 8) | 2, "header halfword {i}");
    }
    assert_eq!(game_exchange(child, multi, 0x6200), 0x0002);
    assert_eq!(game_exchange(child, multi, 0x6202), 0x7202);
    assert_eq!(game_exchange(child, multi, 0x6381), 0x7202);
    let client = game_exchange(child, multi, 0x6381);
    assert_eq!(client >> 8, 0x73);
    let hh = 0x11u8
        .wrapping_add(client as u8)
        .wrapping_add(0xFF)
        .wrapping_add(0xFF);
    assert_eq!(game_exchange(child, multi, 0x6400 | u16::from(hh)), client);
    (hh, client as u8)
}

/// Boot a second machine without a cartridge and upload to it. `corrupt` flips one bit of
/// that exchange on the wire.
fn loopback(mode: u32, corrupt: Option<usize>) -> Option<(u32, Machine, Vec<u8>)> {
    let multi = mode == 1;
    let mut parent = Machine::boot()?;
    let mut child = Machine::powered(image()?);
    let header: Vec<u16> = (0..0x60u16)
        .map(|i| 0x1100 ^ i.wrapping_mul(0x0203))
        .collect();
    let (hh, client) = discover(&mut child, multi, &header);
    for (i, &half) in (0..).zip(&header) {
        assert_eq!(child.bus.get16(0x0200_0000 + 2 * i), half);
    }
    let mut payload: Vec<u8> = (0..0x100u32).map(|i| (i * 7 + 3) as u8).collect();
    payload[..4].copy_from_slice(&SPIN.to_le_bytes());
    parent.bus.load(PAYLOAD, &payload);
    set_params(&mut parent.bus, hh, [client, 0xFF, 0xFF], 0x100);
    parent.start_swi(0x25, [PARAM, mode, 0, 0]);
    let mut exchanges = 0;
    for _ in 0..LIMIT {
        if parent.pc() == ARM_STUB + 4 {
            break;
        }
        parent.step();
        child.step();
        let armed = if multi {
            child.bus.sent
        } else {
            child.bus.started
        };
        if parent.bus.started && armed && child.bus.multiplayer() == multi {
            let mut word = if multi {
                u32::from(parent.bus.get16(0x0400_012A))
            } else {
                parent.bus.get32(0x0400_0120)
            };
            if corrupt == Some(exchanges) {
                word ^= 0x10;
            }
            exchanges += 1;
            let reply = deliver(&mut child, multi, word);
            if multi {
                for (i, half) in (0..).zip([word as u16, reply, 0xFFFF, 0xFFFF]) {
                    parent.bus.set16(0x0400_0120 + 2 * i, half);
                }
            } else {
                parent.bus.set32(0x0400_0120, u32::from(reply) << 16);
            }
            parent.bus.finish_transfer();
        }
    }
    assert_eq!(parent.pc(), ARM_STUB + 4, "SWI 25 returns");
    Some((parent.cpu.state.r[0], child, payload))
}

#[test]
fn swi_25_uploads_to_the_open_receiver() {
    for mode in [0, 1] {
        let Some((result, mut child, payload)) = loopback(mode, None) else {
            return;
        };
        assert_eq!(result, 0, "mode {mode}");
        child.run_to(MB_ENTRY);
        assert_eq!(child.cpu.state.cpsr, 0x1F);
        let mut expected = payload;
        expected[4] = if mode == 1 { 3 } else { 2 };
        expected[5] = 1;
        assert_eq!(child.bus.bytes(MB_ENTRY, 0x100), expected, "mode {mode}");
    }
}

#[test]
fn a_flipped_payload_bit_fails_and_does_not_launch() {
    for mode in [0, 1] {
        let Some((result, mut child, _)) = loopback(mode, Some(5)) else {
            return;
        };
        assert_eq!(result, 1, "mode {mode}");
        for _ in 0..200_000 {
            child.step();
            assert_ne!(child.pc(), MB_ENTRY);
        }
    }
}
