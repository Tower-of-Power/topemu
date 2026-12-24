// SPDX-License-Identifier: MPL-2.0
//! The operation code map as patterns, a second statement of what
//! [`decode`] computes. (Official \[2], the instruction formats and
//! addressing-mode tables.)
//!
//! In a pattern `s` is a size field that must not be `11`, `c` a condition
//! above 1, `m` the destination of a `MOVE`, and `e` the effective address
//! whose modes follow: `D` `Dn`, `A` `An`, `M` `(An)`, `+` and `-` the
//! stepping modes, `d` and `x` displacement and index, `W` and `L`
//! absolute, `p` and `P` program-counter relative, `I` immediate.

use crate::decode::{Mnemonic, decode, operand};

type Row = (Mnemonic, &'static str, &'static str);

const DATA_ALTERABLE: &str = "DM+-dxWL";

#[rustfmt::skip]
const MAP: &[Row] = &[
    (Mnemonic::Ori, "00000000sseeeeee", "DM+-dxWL"),
    (Mnemonic::Andi, "00000010sseeeeee", "DM+-dxWL"),
    (Mnemonic::Subi, "00000100sseeeeee", "DM+-dxWL"),
    (Mnemonic::Addi, "00000110sseeeeee", "DM+-dxWL"),
    (Mnemonic::Eori, "00001010sseeeeee", "DM+-dxWL"),
    (Mnemonic::Cmpi, "00001100sseeeeee", "DM+-dxWLpP"),
    (Mnemonic::OriToCcr, "0000000000111100", ""),
    (Mnemonic::OriToSr, "0000000001111100", ""),
    (Mnemonic::AndiToCcr, "0000001000111100", ""),
    (Mnemonic::AndiToSr, "0000001001111100", ""),
    (Mnemonic::EoriToCcr, "0000101000111100", ""),
    (Mnemonic::EoriToSr, "0000101001111100", ""),
    (Mnemonic::Btst, "0000...100eeeeee", "DM+-dxWLpPI"),
    (Mnemonic::Btst, "0000100000eeeeee", "DM+-dxWLpP"),
    (Mnemonic::Bchg, "0000...101eeeeee", "DM+-dxWL"),
    (Mnemonic::Bchg, "0000100001eeeeee", "DM+-dxWL"),
    (Mnemonic::Bclr, "0000...110eeeeee", "DM+-dxWL"),
    (Mnemonic::Bclr, "0000100010eeeeee", "DM+-dxWL"),
    (Mnemonic::Bset, "0000...111eeeeee", "DM+-dxWL"),
    (Mnemonic::Bset, "0000100011eeeeee", "DM+-dxWL"),
    (Mnemonic::Movep, "0000...1..001...", ""),
    (Mnemonic::Chk2Cmp2, "0000000011eeeeee", "MdxWLpP"),
    (Mnemonic::Chk2Cmp2, "0000001011eeeeee", "MdxWLpP"),
    (Mnemonic::Chk2Cmp2, "0000010011eeeeee", "MdxWLpP"),
    (Mnemonic::Callm, "0000011011eeeeee", "MdxWLpP"),
    (Mnemonic::Rtm, "000001101100....", ""),
    (Mnemonic::Cas, "0000101011eeeeee", "M+-dxWL"),
    (Mnemonic::Cas, "0000110011eeeeee", "M+-dxWL"),
    (Mnemonic::Cas, "0000111011eeeeee", "M+-dxWL"),
    (Mnemonic::Cas2, "0000110011111100", ""),
    (Mnemonic::Cas2, "0000111011111100", ""),
    (Mnemonic::Moves, "00001110sseeeeee", "M+-dxWL"),
    (Mnemonic::Move, "0001mmmmmmeeeeee", "DM+-dxWLpPI"),
    (Mnemonic::Move, "0010mmmmmmeeeeee", "DAM+-dxWLpPI"),
    (Mnemonic::Move, "0011mmmmmmeeeeee", "DAM+-dxWLpPI"),
    (Mnemonic::Movea, "0010...001eeeeee", "DAM+-dxWLpPI"),
    (Mnemonic::Movea, "0011...001eeeeee", "DAM+-dxWLpPI"),
    (Mnemonic::Negx, "01000000sseeeeee", "DM+-dxWL"),
    (Mnemonic::Clr, "01000010sseeeeee", "DM+-dxWL"),
    (Mnemonic::Neg, "01000100sseeeeee", "DM+-dxWL"),
    (Mnemonic::Not, "01000110sseeeeee", "DM+-dxWL"),
    (Mnemonic::MoveFromSr, "0100000011eeeeee", "DM+-dxWL"),
    (Mnemonic::MoveFromCcr, "0100001011eeeeee", "DM+-dxWL"),
    (Mnemonic::MoveToCcr, "0100010011eeeeee", "DM+-dxWLpPI"),
    (Mnemonic::MoveToSr, "0100011011eeeeee", "DM+-dxWLpPI"),
    (Mnemonic::Chk, "0100...110eeeeee", "DM+-dxWLpPI"),
    (Mnemonic::Chk, "0100...100eeeeee", "DM+-dxWLpPI"),
    (Mnemonic::Lea, "0100...111eeeeee", "MdxWLpP"),
    (Mnemonic::Nbcd, "0100100000eeeeee", "DM+-dxWL"),
    (Mnemonic::LinkLong, "0100100000001...", ""),
    (Mnemonic::Swap, "0100100001000...", ""),
    (Mnemonic::Bkpt, "0100100001001...", ""),
    (Mnemonic::Pea, "0100100001eeeeee", "MdxWLpP"),
    (Mnemonic::Ext, "010010001.000...", ""),
    (Mnemonic::Extb, "0100100111000...", ""),
    (Mnemonic::MovemToMemory, "010010001.eeeeee", "M-dxWL"),
    (Mnemonic::MovemToRegisters, "010011001.eeeeee", "M+dxWLpP"),
    (Mnemonic::Tst, "0100101000eeeeee", "DM+-dxWLpPI"),
    (Mnemonic::Tst, "0100101001eeeeee", "DAM+-dxWLpPI"),
    (Mnemonic::Tst, "0100101010eeeeee", "DAM+-dxWLpPI"),
    (Mnemonic::Tas, "0100101011eeeeee", "DM+-dxWL"),
    (Mnemonic::Illegal, "0100101011111100", ""),
    (Mnemonic::MulLong, "0100110000eeeeee", "DM+-dxWLpPI"),
    (Mnemonic::DivLong, "0100110001eeeeee", "DM+-dxWLpPI"),
    (Mnemonic::Trap, "010011100100....", ""),
    (Mnemonic::Link, "0100111001010...", ""),
    (Mnemonic::Unlk, "0100111001011...", ""),
    (Mnemonic::MoveUsp, "010011100110....", ""),
    (Mnemonic::Reset, "0100111001110000", ""),
    (Mnemonic::Nop, "0100111001110001", ""),
    (Mnemonic::Stop, "0100111001110010", ""),
    (Mnemonic::Rte, "0100111001110011", ""),
    (Mnemonic::Rtd, "0100111001110100", ""),
    (Mnemonic::Rts, "0100111001110101", ""),
    (Mnemonic::Trapv, "0100111001110110", ""),
    (Mnemonic::Rtr, "0100111001110111", ""),
    (Mnemonic::Movec, "010011100111101.", ""),
    (Mnemonic::Jsr, "0100111010eeeeee", "MdxWLpP"),
    (Mnemonic::Jmp, "0100111011eeeeee", "MdxWLpP"),
    (Mnemonic::Addq, "0101...000eeeeee", "DM+-dxWL"),
    (Mnemonic::Addq, "0101...001eeeeee", "DAM+-dxWL"),
    (Mnemonic::Addq, "0101...010eeeeee", "DAM+-dxWL"),
    (Mnemonic::Subq, "0101...100eeeeee", "DM+-dxWL"),
    (Mnemonic::Subq, "0101...101eeeeee", "DAM+-dxWL"),
    (Mnemonic::Subq, "0101...110eeeeee", "DAM+-dxWL"),
    (Mnemonic::Scc, "0101....11eeeeee", "DM+-dxWL"),
    (Mnemonic::Dbcc, "0101....11001...", ""),
    (Mnemonic::Trapcc, "0101....11111010", ""),
    (Mnemonic::Trapcc, "0101....11111011", ""),
    (Mnemonic::Trapcc, "0101....11111100", ""),
    (Mnemonic::Bra, "01100000........", ""),
    (Mnemonic::Bsr, "01100001........", ""),
    (Mnemonic::Bcc, "0110ccc.........", ""),
    (Mnemonic::Moveq, "0111...0........", ""),
    (Mnemonic::Or, "1000...0sseeeeee", "DM+-dxWLpPI"),
    (Mnemonic::Or, "1000...1sseeeeee", "M+-dxWL"),
    (Mnemonic::And, "1100...0sseeeeee", "DM+-dxWLpPI"),
    (Mnemonic::And, "1100...1sseeeeee", "M+-dxWL"),
    (Mnemonic::Divu, "1000...011eeeeee", "DM+-dxWLpPI"),
    (Mnemonic::Divs, "1000...111eeeeee", "DM+-dxWLpPI"),
    (Mnemonic::Mulu, "1100...011eeeeee", "DM+-dxWLpPI"),
    (Mnemonic::Muls, "1100...111eeeeee", "DM+-dxWLpPI"),
    (Mnemonic::Sbcd, "1000...10000....", ""),
    (Mnemonic::Abcd, "1100...10000....", ""),
    (Mnemonic::Pack, "1000...10100....", ""),
    (Mnemonic::Unpk, "1000...11000....", ""),
    (Mnemonic::Exg, "1100...101000...", ""),
    (Mnemonic::Exg, "1100...101001...", ""),
    (Mnemonic::Exg, "1100...110001...", ""),
    (Mnemonic::Sub, "1001...000eeeeee", "DM+-dxWLpPI"),
    (Mnemonic::Sub, "1001...001eeeeee", "DAM+-dxWLpPI"),
    (Mnemonic::Sub, "1001...010eeeeee", "DAM+-dxWLpPI"),
    (Mnemonic::Sub, "1001...1sseeeeee", "M+-dxWL"),
    (Mnemonic::Suba, "1001....11eeeeee", "DAM+-dxWLpPI"),
    (Mnemonic::Subx, "1001...1ss00....", ""),
    (Mnemonic::Add, "1101...000eeeeee", "DM+-dxWLpPI"),
    (Mnemonic::Add, "1101...001eeeeee", "DAM+-dxWLpPI"),
    (Mnemonic::Add, "1101...010eeeeee", "DAM+-dxWLpPI"),
    (Mnemonic::Add, "1101...1sseeeeee", "M+-dxWL"),
    (Mnemonic::Adda, "1101....11eeeeee", "DAM+-dxWLpPI"),
    (Mnemonic::Addx, "1101...1ss00....", ""),
    (Mnemonic::Cmp, "1011...000eeeeee", "DM+-dxWLpPI"),
    (Mnemonic::Cmp, "1011...001eeeeee", "DAM+-dxWLpPI"),
    (Mnemonic::Cmp, "1011...010eeeeee", "DAM+-dxWLpPI"),
    (Mnemonic::Cmpa, "1011....11eeeeee", "DAM+-dxWLpPI"),
    (Mnemonic::Cmpm, "1011...1ss001...", ""),
    (Mnemonic::Eor, "1011...1sseeeeee", "DM+-dxWL"),
    (Mnemonic::ShiftRegister, "1110....ss......", ""),
    (Mnemonic::ShiftMemory, "11100...11eeeeee", "M+-dxWL"),
    (Mnemonic::Bftst, "1110100011eeeeee", "DMdxWLpP"),
    (Mnemonic::Bfextu, "1110100111eeeeee", "DMdxWLpP"),
    (Mnemonic::Bfchg, "1110101011eeeeee", "DMdxWL"),
    (Mnemonic::Bfexts, "1110101111eeeeee", "DMdxWLpP"),
    (Mnemonic::Bfclr, "1110110011eeeeee", "DMdxWL"),
    (Mnemonic::Bfffo, "1110110111eeeeee", "DMdxWLpP"),
    (Mnemonic::Bfset, "1110111011eeeeee", "DMdxWL"),
    (Mnemonic::Bfins, "1110111111eeeeee", "DMdxWL"),
    (Mnemonic::LineA, "1010............", ""),
    (Mnemonic::LineF, "1111............", ""),
];

fn mode_letter(field: u16) -> Option<char> {
    let text = if field >> 3 == 7 { "WLpPI" } else { "DAM+-dx" };
    let index = if field >> 3 == 7 {
        field & 7
    } else {
        field >> 3
    };
    text.chars().nth(usize::from(index))
}

fn matches(&(_, pattern, modes): &Row, op: u16) -> bool {
    let mut size = 0;
    let mut condition = 0;
    for (place, symbol) in pattern.chars().enumerate() {
        let bit = (op >> (15 - place)) & 1;
        match symbol {
            '0' if bit != 0 => return false,
            '1' if bit == 0 => return false,
            's' => size = (size << 1) | bit,
            'c' => condition = (condition << 1) | bit,
            _ => {}
        }
    }
    let source = mode_letter(op & 0x3F);
    let destination = mode_letter(((op >> 3) & 0x38) | ((op >> 9) & 7));
    let allowed = |mode: Option<char>, set: &str| mode.is_some_and(|mode| set.contains(mode));
    size != 3
        && (!pattern.contains('c') || condition != 0)
        && (!pattern.contains('e') || allowed(source, modes))
        && (!pattern.contains('m') || allowed(destination, DATA_ALTERABLE))
}

#[test]
fn every_first_word_has_the_family_of_the_map() {
    let mut legal = 0;
    for op in 0..=u16::MAX {
        let mut rows = MAP.iter().filter(|row| matches(row, op));
        let expected = rows.next().map_or(Mnemonic::Undefined, |row| row.0);
        assert!(rows.next().is_none(), "two rows match {op:#06X}");
        assert_eq!(decode(op), expected, "{op:#06X}");
        legal += u32::from(expected != Mnemonic::Undefined);
    }
    assert_eq!(legal, 55612);
}

#[test]
fn the_map_and_the_decoder_agree_on_which_words_have_an_operand() {
    for op in 0..=u16::MAX {
        if let Some(row) = MAP.iter().find(|row| matches(row, op)) {
            assert_eq!(
                operand(row.0, op).is_some(),
                row.1.contains('e'),
                "{op:#06X}"
            );
        }
    }
}
