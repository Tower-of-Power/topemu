// SPDX-License-Identifier: MPL-2.0
use super::{Context, Target, instruction, listing};
use alloc::vec::Vec;

fn bytes(start: u32, data: &[u8]) -> impl Fn(u32) -> Option<u8> {
    move |at| {
        data.get(usize::try_from(at.checked_sub(start)?).ok()?)
            .copied()
    }
}

fn no_peek(at: u32) -> Option<u8> {
    panic!("unexpected pool peek at {at:#x}")
}

#[test]
fn word_scales_without_alignment_and_sign_extends_big_endian() {
    for pc in [0x1000, 0x1002] {
        let address = pc + 4 + 2 * 0xff;
        let row = listing(
            pc,
            1,
            Context::Ordinary,
            bytes(pc, &[0x93, 0xff]),
            bytes(address, &[0x80, 0x01]),
        )
        .next()
        .unwrap();
        assert_eq!(row.instruction, "mov.w @(510,pc),r3");
        assert_eq!(
            row.target,
            Some(Target::Word {
                address,
                value: Some(0xffff_8001)
            })
        );
    }
}

#[test]
fn long_and_mova_align_both_halfwords_but_only_long_peeks() {
    for pc in [0x1000, 0x1002] {
        let row = listing(
            pc,
            1,
            Context::Ordinary,
            bytes(pc, &[0xd2, 0x03]),
            bytes(0x1010, &[0x81, 0x23, 0x45, 0x67]),
        )
        .next()
        .unwrap();
        assert_eq!(row.instruction, "mov.l @(12,pc),r2");
        assert_eq!(
            row.target,
            Some(Target::Long {
                address: 0x1010,
                value: Some(0x8123_4567)
            })
        );
        let mova = listing(pc, 1, Context::Ordinary, bytes(pc, &[0xc7, 3]), no_peek)
            .next()
            .unwrap();
        assert_eq!(mova.instruction, "mova @(12,pc),r0");
        assert_eq!(mova.target, Some(Target::Address(0x1010)));
    }
}

#[test]
fn taken_branch_latches_destination_for_one_slot_only() {
    for opcode in [0xa0, 0xb0] {
        let code = [opcode, 7, 0xd1, 1, 0xc7, 1];
        let rows: Vec<_> = listing(
            0x100,
            3,
            Context::Ordinary,
            bytes(0x100, &code),
            bytes(0x118, &[1, 2, 3, 4]),
        )
        .collect();
        assert_eq!(rows[0].target, Some(Target::Branch(0x112)));
        assert_eq!(
            rows[1].target,
            Some(Target::Long {
                address: 0x118,
                value: Some(0x0102_0304)
            })
        );
        assert_eq!(rows[2].target, Some(Target::Address(0x10c)));
    }
}

#[test]
fn explicit_entry_distinguishes_ordinary_from_transferred_slot() {
    let code = bytes(0x100, &[0x41, 0x2b, 0x90, 2]);
    let ordinary = listing(0x102, 1, Context::Ordinary, &code, bytes(0x10a, &[0, 1]))
        .next()
        .unwrap();
    let slot = listing(
        0x102,
        1,
        Context::Transferred(0x300),
        code,
        bytes(0x306, &[0, 2]),
    )
    .next()
    .unwrap();
    assert_eq!(
        ordinary.target,
        Some(Target::Word {
            address: 0x10a,
            value: Some(1)
        })
    );
    assert_eq!(
        slot.target,
        Some(Target::Word {
            address: 0x306,
            value: Some(2)
        })
    );
}

#[test]
fn indirect_and_conditional_slots_do_not_guess_a_base() {
    for word in [
        0x412b_u16, 0x410b, 0x0123, 0x0103, 0x000b, 0x002b, 0x8d10, 0x8f10,
    ] {
        let [hi, lo] = word.to_be_bytes();
        let code = [hi, lo, 0xd0, 1, 0xc7, 1];
        let rows: Vec<_> = listing(0, 3, Context::Ordinary, bytes(0, &code), no_peek).collect();
        assert_eq!(rows[1].target, None);
        assert_eq!(rows[2].target, Some(Target::Address(12)));
    }
}

#[test]
fn refused_port_and_partial_literal_keep_address_without_value() {
    let rows: Vec<_> = listing(
        0x2000_400c,
        2,
        Context::Ordinary,
        bytes(0x2000_400c, &[0x90, 1, 0xd0, 1]),
        |at| match at {
            0x2000_4012 | 0x2000_4017 => None, // DREQ FIFO or last byte missing
            0x2000_4014..=0x2000_4016 => Some(0xff),
            _ => panic!("unexpected address {at:#x}"),
        },
    )
    .collect();
    assert_eq!(
        rows[0].target,
        Some(Target::Word {
            address: 0x2000_4012,
            value: None
        })
    );
    assert_eq!(
        rows[1].target,
        Some(Target::Long {
            address: 0x2000_4014,
            value: None
        })
    );
}

#[test]
fn direct_targets_wrap_and_plain_conditionals_have_no_slot() {
    assert_eq!(instruction(0, 0xaffd), "bra 0xfffffffe");
    let code = [0x89, 0xfd, 0xc7, 0, 0xff];
    let rows: Vec<_> = listing(0, 3, Context::Ordinary, bytes(0, &code), no_peek).collect();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].instruction, "bt 0xfffffffe");
    assert_eq!(rows[0].target, Some(Target::Branch(0xffff_fffe)));
    assert_eq!(rows[1].target, Some(Target::Address(4)));
}
