// SPDX-License-Identifier: MPL-2.0
use super::*;
use crate::bus::{Purpose, Reply};
use crate::regs::ADDRESS_MASK;

/// Code bytes at a base address, and the addresses that were read.
struct Code {
    base: u32,
    bytes: [u8; 16],
    reads: [u32; 10],
    count: usize,
}

impl Code {
    fn new(base: u32, code: &[u8]) -> Self {
        let mut bytes = [0x90; 16];
        bytes[..code.len()].copy_from_slice(code);
        Self {
            base,
            bytes,
            reads: [0; 10],
            count: 0,
        }
    }

    fn byte(&self, address: u32) -> u8 {
        let index = address.wrapping_sub(self.base) as usize;
        self.bytes.get(index).copied().unwrap_or(0xcc)
    }
}

impl Bus for Code {
    fn read(&mut self, address: u32, word: bool, purpose: Purpose, _: u32) -> Reply {
        assert!(word && address & 1 == 0 && purpose == Purpose::Fetch);
        self.reads[self.count] = address;
        self.count += 1;
        Reply {
            value: u16::from_le_bytes([self.byte(address), self.byte(address + 1)]),
            wait: 5,
        }
    }

    fn write(&mut self, _: u32, _: u16, _: bool, _: Purpose, _: u32) -> u32 {
        unreachable!()
    }

    fn port_in(&mut self, _: u32, _: bool, _: u32) -> Reply {
        unreachable!()
    }

    fn port_out(&mut self, _: u32, _: u16, _: bool, _: u32) -> u32 {
        unreachable!()
    }

    fn hold_allowed(&mut self, _: bool, _: u32) {
        unreachable!()
    }

    fn interrupt_acknowledge(&mut self, _: bool, _: u32) -> Reply {
        unreachable!()
    }
}

fn at(selector: u16, eip: u32) -> Registers {
    let mut r = Registers::reset();
    r.load_real(Seg::Cs, selector);
    r.eip = eip;
    r
}

fn run(r: &Registers, bus: &mut Code) -> Result<Instruction, Fault> {
    fetch(&mut r.clone(), &mut Tlb::new(), &mut Port::new(bus))
}

#[test]
fn the_first_instruction_comes_from_the_top_of_memory() {
    let mut bus = Code::new(0xffff_fff0 & ADDRESS_MASK, &[0xea, 0, 0, 0, 0xf0]);
    let i = run(&Registers::reset(), &mut bus).unwrap();
    assert_eq!((i.opcode, i.immediate, i.second), (0xea, 0, 0xf000));
    assert_eq!(bus.reads[..bus.count], [0xff_fff0, 0xff_fff2, 0xff_fff4]);
}

#[test]
fn an_odd_start_reads_the_word_around_it() {
    // MOV AX,1234h
    let mut bus = Code::new(0x1_0001, &[0xb8, 0x34, 0x12]);
    let r = at(0x1000, 1);
    let mut port = Port::new(&mut bus);
    let i = fetch(&mut r.clone(), &mut Tlb::new(), &mut port).unwrap();
    assert_eq!((i.immediate, i.length), (0x1234, 3));
    assert_eq!((port.clock(), port.waits()), (0, 0));
    assert_eq!(bus.reads[..bus.count], [0x1_0000, 0x1_0002]);
}

#[test]
fn the_code_size_is_the_d_bit() {
    let mut r = at(0, 0);
    r.seg[Seg::Cs as usize].big = true;
    let i = run(&r, &mut Code::new(0, &[0xb8, 1, 2, 3, 4])).unwrap();
    assert_eq!((i.immediate, i.length), (0x0403_0201, 5));
}

#[test]
fn an_instruction_may_end_at_the_limit_but_not_cross_it() {
    let r = at(0, 0xfffd);
    let code = [0xb8, 0x34, 0x12];
    assert_eq!(run(&r, &mut Code::new(0xfffd, &code)).unwrap().length, 3);
    let r = at(0, 0xfffe);
    assert_eq!(
        run(&r, &mut Code::new(0xfffe, &code)),
        Err(Fault::new(Exception::GeneralProtection))
    );
}

#[test]
fn bad_encodings_raise_their_exception() {
    let r = at(0, 0);
    assert_eq!(
        run(&r, &mut Code::new(0, &[0x0f, 0x0b])),
        Err(Fault::new(Exception::InvalidOpcode))
    );
    assert_eq!(
        run(&r, &mut Code::new(0, &[0x66; 16])),
        Err(Fault::new(Exception::GeneralProtection))
    );
}

#[test]
fn physical_addresses_wrap_after_24_bits() {
    // MOV AX,1234h at the last byte of the physical space.
    let mut r = at(0, 0);
    r.seg[Seg::Cs as usize].base = 0x00ff_ffff;
    let mut bus = Code::new(0x00ff_ffff, &[0xb8]);
    let i = run(&r, &mut bus).unwrap();
    assert_eq!((i.opcode, i.length), (0xb8, 3));
    assert_eq!(bus.reads[..bus.count], [0x00ff_fffe, 0]);
}

#[test]
fn a_byte_outside_the_limit_faults_even_when_its_word_was_read() {
    // The limit ends inside the word at 0.
    let mut r = at(0, 0);
    r.seg[Seg::Cs as usize].limit = 0;
    let mut bus = Code::new(0, &[0xb0, 0x12]);
    assert_eq!(
        run(&r, &mut bus),
        Err(Fault::new(Exception::GeneralProtection))
    );
    assert_eq!(bus.count, 1);
}

#[test]
fn the_offset_does_not_wrap_in_a_flat_segment() {
    let mut r = at(0, u32::MAX);
    r.seg[Seg::Cs as usize].limit = u32::MAX;
    r.seg[Seg::Cs as usize].big = true;
    let nop = run(&r, &mut Code::new(0x00ff_ffff, &[0x90])).unwrap();
    assert_eq!(nop.length, 1);
    assert_eq!(
        run(&r, &mut Code::new(0x00ff_ffff, &[0xb8])),
        Err(Fault::new(Exception::GeneralProtection))
    );
}
