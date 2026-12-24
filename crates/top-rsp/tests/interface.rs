// SPDX-License-Identifier: MPL-2.0
//! Decode tables and interface registers.

use top_rsp::{Interrupt, LoadStore, Op, Registers, Sp, VectorOp, decode, offset, sp};

#[test]
fn decode_rows() {
    assert_eq!(decode(0), Op::Sll);
    assert_eq!(decode(13), Op::Break);
    // No multiply, divide or 64-bit operation exists on this core.
    for funct in [24, 26, 45, 56] {
        assert_eq!(decode(funct), Op::Rsvd);
    }
    assert_eq!(decode(39 << 26), Op::Lwu);
    assert_eq!(decode(16 << 26 | 4 << 21), Op::Mtc0);
    assert_eq!(decode(18 << 26 | 2 << 21), Op::Cfc2);
    assert_eq!(decode(18 << 26 | 1 << 25), Op::Vector(VectorOp::Vmulf));
    assert_eq!(
        decode(18 << 26 | 1 << 25 | 0x3f),
        Op::Vector(VectorOp::Vnull)
    );
    assert_eq!(decode(50 << 26 | 4 << 11), Op::Load(LoadStore::Quad));
    assert_eq!(decode(58 << 26 | 10 << 11), Op::Store(LoadStore::Wrap));
    assert_eq!(decode(50 << 26 | 12 << 11), Op::Rsvd);
    assert_eq!((offset(0x3f), offset(0x40), offset(0x7f)), (63, -64, -1));
}

#[test]
fn status_command_pairs() {
    let mut sp = Sp::default();
    assert_eq!(sp.status, sp::status::HALT);
    let both = sp::command::CLEAR_HALT | sp::command::SET_HALT;
    assert_eq!(sp.write_status(both), Interrupt::Unchanged);
    assert_eq!(sp.status, sp::status::HALT);
    sp.write_status(sp::command::CLEAR_HALT | sp::command::SET_SIGNAL0 << 14);
    assert_eq!(sp.status, sp::status::SIGNAL0 << 7);
    assert_eq!(
        sp.write_status(sp::command::SET_INTERRUPT),
        Interrupt::Raise
    );
    assert_eq!(
        sp.write_status(sp::command::CLEAR_INTERRUPT),
        Interrupt::Clear
    );
}

#[test]
fn only_break_sets_the_broke_bit() {
    let mut sp = Sp::default();
    sp.write_status(sp::command::SET_HALT | sp::command::SET_INTERRUPT_ON_BREAK);
    assert_eq!(sp.status & sp::status::BROKE, 0);
    assert!(sp.on_break());
    assert_eq!(
        sp.status,
        sp::status::HALT | sp::status::BROKE | sp::status::INTERRUPT_ON_BREAK
    );
}

#[test]
fn semaphore_and_transfer_fields() {
    let mut sp = Sp::default();
    assert!(!sp.read_semaphore());
    assert!(sp.read_semaphore());
    sp.dma_length = 0x1230_4007;
    assert_eq!((sp.dma_row_bytes(), sp.dma_rows()), (8, 5));
    assert_eq!(sp.dma_skip(), 0x123);
}

#[test]
fn register_zero_stays_zero() {
    let mut registers = Registers::default();
    registers.set(0, 5);
    registers.set(31, 7);
    assert_eq!((registers.get(0), registers.get(31)), (0, 7));
}
