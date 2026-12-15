// SPDX-License-Identifier: MPL-2.0
//! Irem M92, cartridge variant with NEC V33.
//!
//! # Used in
//! R-Type Leo 32X MD+FX V27, board ID 0.
//!
//! # Overview
//! The cartridge supplies the program and graphics. One guest request
//! advances 256 lines of eight 73-cycle slices. The sound interface sends
//! commands to the cartridge instead of running an arcade sound CPU.
//!
//! # Register / port map
//! ```text
//! 00000-BFFFF ROM   C0000-CFFFF mirror   FF800-FFFFF reset window
//! D0000-DFFFF video E0000-EFFFF RAM      F0000-F3FFF EEPROM
//! F8000-F9801 sprites, palette and display control
//! I/O 00-07 inputs/DIPs, 00 command, 08-09 response, 40/42 PIC
//! I/O 80-9F scroll registers and compare
//! ```
//!
//! # Behaviour and quirks
//! 1. Interleaved cartridge lanes form little-endian V33 words \[1].
//! 2. An instruction crossing a slice boundary borrows from the next
//!    slice. Cycle costs are approximate. IRQ lines use the PIC \[1][2].
//! 3. Each instance owns its program, RAM, display and sound queue.
//!
//! # Known unknowns
//! Bus wait states and sub-line display latching have not been measured.
//! The emulated EEPROM is volatile across cartridge changes.
//!
//! # References
//! 1. [Cartridge and board evidence](../../../docs/specs/m92-board.md),
//!    single-source unless indicated in the contract.
//! 2. [V33 instruction contract](../../../docs/specs/m92-v33.md).
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

mod cpu;
mod pic;
mod video;

use alloc::{boxed::Box, collections::VecDeque, string::String, vec};
use cpu::{Bus, Cpu};
use pic::Pic;
use video::Video;

const STAGED: usize = 0xb8_0000;
const SLICE: u32 = 73;

/// An independent live cartridge board, clocked only by the caller.
pub struct Board {
    cpu: Cpu,
    hardware: Hardware,
    debt: u32,
}

struct Hardware {
    program: Box<[u8]>,
    work: Box<[u8]>,
    eeprom: Box<[u8]>,
    video: Video,
    pic: Pic,
    ports: [u8; 6],
    sound: Sound,
}

#[derive(Default)]
struct Sound {
    commands: VecDeque<u8>,
    countdown: u8,
    next: u8,
    reply: u8,
    status: u8,
}

impl Sound {
    fn send(&mut self, command: u8) {
        self.commands.push_back(command);
        if command == 0x20 {
            self.countdown = 61;
            self.reply = self.next;
            self.next ^= 0x13;
        }
    }

    fn tick(&mut self, pic: &mut Pic) {
        if self.countdown != 0 {
            self.countdown -= 1;
            if self.countdown == 0 {
                self.status = self.reply;
                pic.set(3, true);
            }
        }
    }
}

fn program_byte(psram: &[u8], address: usize) -> u8 {
    let base = if address & 2 == 0 {
        0x10_0000
    } else {
        0x80_0000
    };
    psram[base + (address >> 2) * 2 + ((address & 1) ^ 1)]
}

impl Board {
    /// Decode the staged cartridge once at arm time.
    ///
    /// # Errors
    /// Rejects other board layouts or incomplete media.
    pub fn new(psram: &[u8], board: u8) -> Result<Self, String> {
        if board != 0 {
            return Err(alloc::format!(
                "The built-in M92 board does not support ID {board}."
            ));
        }
        if psram.len() != STAGED {
            return Err("Invalid M92 cartridge staging length.".into());
        }
        let program = (0..0xc_0000).map(|a| program_byte(psram, a)).collect();
        let mut pic = Pic::default();
        pic.set(3, true);
        Ok(Self {
            cpu: Cpu::new(),
            hardware: Hardware {
                program,
                work: vec![0; 65536].into_boxed_slice(),
                eeprom: vec![0; 8192].into_boxed_slice(),
                video: Video::new(psram),
                pic,
                ports: [0xff; 6],
                sound: Sound::default(),
            },
            debt: 0,
        })
    }

    /// Keep the staged media and EEPROM contents on reset.
    pub fn reset(&mut self) {
        self.cpu = Cpu::new();
        self.debt = 0;
        let h = &mut self.hardware;
        h.work.fill(0);
        h.video.reset();
        h.pic = Pic::default();
        h.pic.set(3, true);
        h.sound = Sound::default();
        h.ports.fill(0xff);
    }

    /// Physical instruction address for tracing a private cartridge run.
    #[must_use]
    pub fn pc(&self) -> u32 {
        self.cpu.pc()
    }

    /// Update the input latches for the next field.
    pub fn inputs(&mut self, p1: u16, p2: u16, dip: u32) {
        let [lo, mid, hi, _] = dip.to_le_bytes();
        let switches = (p1 >> 10 & 1) | (p2 >> 9 & 2) | (p1 >> 9 & 4) | (p2 >> 8 & 8);
        self.hardware.ports = [
            pad(p1),
            pad(p2),
            !switches.to_le_bytes()[0] & 0x7f,
            !hi,
            !lo,
            !mid,
        ];
    }

    /// Advance one cartridge frame. Undrained commands belong to the previous frame.
    ///
    /// # Errors
    /// Returns the failing V33 address and reason on unsupported execution.
    pub fn frame(&mut self) -> Result<(), String> {
        let h = &mut self.hardware;
        h.sound.commands.clear();
        let mut drawn = 0;
        for line in 0_u16..256 {
            for slice in 0..8 {
                while self.debt < SLICE {
                    if let Some((irq, vector)) = h.pic.pending() {
                        if self.cpu.interrupt(h, vector) {
                            h.pic.accept(irq);
                            self.debt += 24; // Estimated interrupt entry cost.
                            continue;
                        }
                    }
                    self.debt += self.cpu.step(h)?.max(1);
                }
                self.debt -= SLICE;
                if slice != 7 {
                    h.sound.tick(&mut h.pic);
                }
            }
            if h.video.take_dma() {
                h.pic.set(1, true);
            }
            let compare = h.video.raster_line() == line;
            if compare || line == 248 {
                let end = usize::from(line.saturating_sub(7).min(240));
                while drawn < end {
                    h.video.render_line(drawn);
                    drawn += 1;
                }
            }
            if compare {
                h.pic.set(2, true);
            }
            if line == 248 {
                h.video.finish_frame();
            }
            h.pic.set(0, line == 248);
            h.sound.tick(&mut h.pic);
        }
        Ok(())
    }

    /// Next sound command in CPU issue order.
    pub fn sound_command(&mut self) -> Option<u8> {
        self.hardware.sound.commands.pop_front()
    }

    /// Visible pixels in row-major BGR555 format.
    #[must_use]
    pub fn picture(&self) -> &[u16] {
        self.hardware.video.picture()
    }

    /// Cartridge-side access is limited to the work RAM window.
    #[must_use]
    pub fn peek(&self, address: u32) -> u8 {
        self.hardware
            .work
            .get(address.wrapping_sub(0xe_0000) as usize)
            .copied()
            .unwrap_or(0)
    }
    pub fn poke(&mut self, address: u32, value: u8) {
        if let Some(byte) = self
            .hardware
            .work
            .get_mut(address.wrapping_sub(0xe_0000) as usize)
        {
            *byte = value;
        }
    }
}

fn pad(bits: u16) -> u8 {
    let b = bits.to_le_bytes()[0];
    let mut keys = (b & 15) | ((b & 0x10) << 3) | ((b & 0x20) << 1);
    for pair in [3, 12] {
        if keys & pair == pair {
            keys &= !pair;
        }
    }
    !keys
}

impl Bus for Hardware {
    fn read(&mut self, addr: u32) -> u8 {
        let a = addr as usize;
        match addr {
            0..=0xb_ffff => self.program[a],
            0xc_0000..=0xc_ffff => self.program[a & 0xffff],
            0xe_0000..=0xe_ffff => self.work[a & 0xffff],
            0xf_0000..=0xf_3fff if a & 1 == 0 => self.eeprom[(a & 0x3fff) / 2],
            0xf_0000..=0xf_3fff => 0xff,
            0xf_f800..=0xf_ffff => self.program[a & 0x7_ffff],
            0xd_0000..=0xd_ffff | 0xf_8000..=0xf_9801 => self.video.read(addr),
            _ => 0,
        }
    }
    fn write(&mut self, addr: u32, value: u8) {
        let a = addr as usize;
        match addr {
            0xe_0000..=0xe_ffff => self.work[a & 0xffff] = value,
            0xf_0000..=0xf_3fff if a & 1 == 0 => self.eeprom[(a & 0x3fff) / 2] = value,
            0xd_0000..=0xd_ffff | 0xf_8000..=0xf_9801 => {
                self.video.write(addr, value);
                if addr == 0xf_9008 {
                    self.pic.set(1, false);
                }
            }
            _ => {}
        }
    }
    fn input(&mut self, port: u16) -> u8 {
        match port {
            2 => (self.ports[2] & 0x7f) | (u8::from(!self.video.dma_pending()) << 7),
            0..=5 => self.ports[usize::from(port)],
            6 | 7 => 0xff,
            8 | 9 => {
                self.pic.set(3, false);
                if port == 8 { self.sound.status } else { 0 }
            }
            0x40 | 0x42 => self.pic.read(port == 0x42),
            _ => 0,
        }
    }
    fn output(&mut self, port: u16, value: u8) {
        match port {
            0 => self.sound.send(value),
            0x40 => self.pic.command(value),
            0x42 => self.pic.data(value),
            0x80..=0x9f => {
                self.video.output(port, value);
                if port == 0x9f {
                    self.pic.set(2, false);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guest_program_and_io() {
        let mut staged = vec![0; STAGED];
        // At reset, jump to 0000:0000. These bytes straddle both lanes.
        staged[0x13_fff8..0x13_fffa].copy_from_slice(&[0, 0xea]);
        let program = [
            0xb8, 0x00, 0xe0, // mov ax,e000
            0x8e, 0xd8, // mov ds,ax
            0xe4, 0x00, // in al,0
            0xa2, 0x34, 0x12, // mov [1234],al
            0xb0, 0x20, 0xe6, 0, // out 0,20
            0xf4,
        ];
        for (i, b) in program.into_iter().enumerate() {
            let bank = if i % 4 < 2 { 0x10_0000 } else { 0x80_0000 };
            staged[bank + i / 4 * 2 + 1 - i % 2] = b;
        }
        let mut b = Board::new(&staged, 0).unwrap();
        assert_eq!(b.pc(), 0xf_fff0);
        b.inputs(0x0411, 0x0800, 0x0012_3456);
        b.frame().unwrap();
        assert_eq!(b.peek(0xe_1234), 0x7e);
        assert_eq!(b.sound_command(), Some(0x20));
        assert_eq!(b.sound_command(), None);
        assert_eq!(b.hardware.input(2), 0xf6);
        assert_eq!(b.hardware.input(3), 0xed);
        assert_eq!(b.hardware.input(4), 0xa9);
        assert_eq!(b.hardware.input(5), 0xcb);
        b.hardware.write(0xf_0012, 12);
        b.hardware.write(0xf_0013, 34);
        b.poke(0xe_1234, 11);
        assert_eq!(b.hardware.read(0xe_1234), 11);
        b.reset();
        assert_eq!(b.peek(0xe_1234), 0);
        assert_eq!(b.hardware.read(0xf_0012), 12);
        assert_eq!(b.hardware.read(0xf_0013), 255);
        assert_eq!(b.picture().len(), 320 * 240);
    }

    #[test]
    fn pending_sound_replaced_and_delayed() {
        let mut p = Pic::default();
        let mut s = Sound::default();
        s.send(32);
        s.tick(&mut p);
        s.send(32);
        for _ in 0..60 {
            s.tick(&mut p);
        }
        assert_eq!(p.pending(), None);
        s.tick(&mut p);
        assert_eq!(p.pending(), Some((3, 3)));
        assert_eq!(s.status, 0x13);
        assert_eq!(s.commands.len(), 2);
    }

    #[test]
    fn opposites_and_unsupported_media() {
        assert_eq!(pad(15), 0xff);
        assert_eq!(pad(0x26), 0xb9);
        assert!(Board::new(&[], 0).is_err());
        assert!(Board::new(&vec![0; STAGED], 6).is_err());
    }
}
