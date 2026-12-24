// SPDX-License-Identifier: MPL-2.0
//! The core through `Cpu::run_instruction` and, in `parts`, `Cpu::step`, on a
//! RAM that ends transfers beyond its size with an error.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "register words are cut to size on purpose"
)]

mod debug;
mod integer;
mod manual;
mod parts;
mod state;
mod timing;
mod translation;

use top_ppc::reg::msr;
use top_ppc::{Access, Bus, BusFault, Cpu, Size, Step};

const CODE: u32 = 0x100;
const TOP: u32 = 0x8000_0000;
/// The first address that ends a transfer with an error.
const END: u32 = 0x2000;

struct Ram(Vec<u8>);

impl Bus for Ram {
    fn read(&mut self, address: u32, size: Size, _: Access) -> Result<u64, BusFault> {
        let at = address as usize;
        let bytes = self
            .0
            .get(at..at.wrapping_add(size.bytes() as usize))
            .ok_or(BusFault)?;
        Ok(bytes.iter().fold(0, |v, &b| v << 8 | u64::from(b)))
    }

    fn write(&mut self, address: u32, size: Size, value: u64) -> Result<(), BusFault> {
        let (at, len) = (address as usize, size.bytes() as usize);
        let bytes = self.0.get_mut(at..at.wrapping_add(len)).ok_or(BusFault)?;
        bytes.copy_from_slice(&value.to_be_bytes()[8 - len..]);
        Ok(())
    }
}

struct Machine {
    cpu: Cpu,
    ram: Ram,
}

impl Machine {
    fn new() -> Self {
        Self::sized(END as usize)
    }

    fn sized(size: usize) -> Self {
        let mut cpu = Cpu::new(0);
        cpu.reg.set_msr(msr::ME);
        cpu.reg.pc = CODE;
        Self {
            cpu,
            ram: Ram(vec![0; size]),
        }
    }

    fn with(registers: &[(usize, u32)]) -> Self {
        let mut m = Self::new();
        for &(number, value) in registers {
            m.cpu.reg.gpr[number] = value;
        }
        m
    }

    fn step(&mut self, word: u32) -> Step {
        let pc = self.cpu.reg.pc;
        self.ram
            .write(pc, Size::Word, u64::from(word))
            .expect("code is in RAM");
        self.cpu.run_instruction(&mut self.ram)
    }

    fn run(&mut self, word: u32) {
        let step = self.step(word);
        assert!(matches!(step, Step::Executed(_)), "{word:08x}: {step:?}");
    }

    fn gpr(&self, number: usize) -> u32 {
        self.cpu.reg.gpr[number]
    }

    fn word(&self, at: usize) -> u32 {
        u32::from_be_bytes(self.ram.0[at..at + 4].try_into().expect("four bytes"))
    }
}

/// Opcode 31 with three registers.
fn x(extended: u32, d: u32, a: u32, b: u32) -> u32 {
    31 << 26 | d << 21 | a << 16 | b << 11 | extended << 1
}

/// `rD,rA,immediate` and `rD,d(rA)`.
fn d(opcode: u32, d: u32, a: u32, immediate: u32) -> u32 {
    opcode << 26 | d << 21 | a << 16 | immediate & 0xFFFF
}
